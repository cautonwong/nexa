use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RbacError {
    #[error("user `{0}` already exists")]
    UserExists(String),
    #[error("user `{0}` not found")]
    UserNotFound(String),
    #[error("role `{0}` not found")]
    RoleNotFound(String),
    #[error("user `{0}` is disabled")]
    UserDisabled(String),
    #[error("user `{0}` is locked until {1}")]
    AccountLocked(String, u64),
    #[error("invalid credentials for `{0}`")]
    InvalidCredentials(String),
    #[error("session token invalid or expired")]
    InvalidSession,
    #[error("permission `{permission}` denied for user `{username}`")]
    PermissionDenied { username: String, permission: String },
    #[error("persistence error: {0}")]
    Persistence(String),
}

fn generate_session_entropy(seq: u64) -> [u8; 32] {
    #[cfg(unix)]
    {
        use std::io::Read;
        let mut buf = [0u8; 32];
        if let Ok(mut f) = fs::File::open("/dev/urandom")
            && f.read_exact(&mut buf).is_ok()
        {
            return buf;
        }
    }
    let mut h = Sha256::new();
    h.update(b"nexa-session-fallback:");
    h.update(seq.to_le_bytes());
    h.update((&seq as *const u64 as usize).to_le_bytes());
    if let Ok(dur) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        h.update(dur.as_nanos().to_le_bytes());
    }
    h.update(std::time::Instant::now().elapsed().as_nanos().to_le_bytes());
    h.finalize().into()
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5Cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

/// Computes a single 32-byte PBKDF2-HMAC-SHA256 derived key (RFC 2898 / RFC 6070).
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let iters = iterations.max(1);
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &salt_block);
    let mut out = u;
    for _ in 1..iters {
        u = hmac_sha256(password, &u);
        for j in 0..32 {
            out[j] ^= u[j];
        }
    }
    out
}

fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn constant_time_eq_str(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasswordDigest {
    pub algorithm: String,
    pub iterations: u32,
    pub salt_hex: String,
    pub hash_hex: String,
}

impl PasswordDigest {
    pub fn hash_password(password: &str, salt: &[u8], iterations: u32) -> Self {
        let dk = pbkdf2_hmac_sha256(password.as_bytes(), salt, iterations);
        Self {
            algorithm: "PBKDF2-HMAC-SHA256".into(),
            iterations,
            salt_hex: to_hex(salt),
            hash_hex: to_hex(&dk),
        }
    }

    pub fn verify(&self, candidate: &str) -> bool {
        if self.algorithm != "PBKDF2-HMAC-SHA256" || self.salt_hex.len() % 2 != 0 {
            return false;
        }
        let mut salt = Vec::with_capacity(self.salt_hex.len() / 2);
        for chunk in self.salt_hex.as_bytes().chunks_exact(2) {
            let Ok(s) = std::str::from_utf8(chunk) else { return false; };
            let Ok(b) = u8::from_str_radix(s, 16) else { return false; };
            salt.push(b);
        }
        let dk = pbkdf2_hmac_sha256(candidate.as_bytes(), &salt, self.iterations);
        constant_time_eq_str(&to_hex(&dk), &self.hash_hex)
    }
}

/// Role definition supporting wildcard allow rules (`"meter:*"`, `"*:read"`) and explicit deny overrides.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Role {
    pub id: String,
    pub description: String,
    pub allow: BTreeSet<String>,
    pub deny: BTreeSet<String>,
}

/// Enterprise user account with salted PBKDF2 hash, role bindings, and brute-force lockout counters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserAccount {
    pub username: String,
    pub display_name: String,
    pub password: PasswordDigest,
    pub roles: BTreeSet<String>,
    pub denied_overrides: BTreeSet<String>,
    pub disabled: bool,
    pub failed_attempts: u32,
    pub locked_until_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionToken {
    pub token: String,
    pub username: String,
    pub issued_at_ms: u64,
    pub expires_at_ms: u64,
}

/// Checks whether a permission pattern (`"*"`, `"meter:*"`, `"*:read"`, or exact `"meter:write"`) matches `required`.
pub fn permission_matches(pattern: &str, required: &str) -> bool {
    if pattern == "*" || pattern == required {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix(":*") {
        if let Some((ns, _)) = required.split_once(':') {
            return ns == prefix;
        }
    }
    if let Some(suffix) = pattern.strip_prefix("*:") {
        if let Some((_, action)) = required.split_once(':') {
            return action == suffix;
        }
    }
    false
}

/// Complete RBAC User, Role, Permission & Session manager with Deny-overrides-Allow evaluation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RbacManager {
    pub roles: BTreeMap<String, Role>,
    pub users: BTreeMap<String, UserAccount>,
    pub max_failed_attempts: u32,
    pub lockout_duration_ms: u64,
    pub pbkdf2_iterations: u32,
    #[serde(skip)]
    sessions: BTreeMap<String, SessionToken>,
}

impl Default for RbacManager {
    fn default() -> Self {
        Self::with_builtin_roles()
    }
}

impl RbacManager {
    /// Initializes an `RbacManager` pre-loaded with enterprise presets: `admin`, `operator`, `auditor`, `viewer`.
    pub fn with_builtin_roles() -> Self {
        let mut mgr = Self {
            roles: BTreeMap::new(),
            users: BTreeMap::new(),
            max_failed_attempts: 5,
            lockout_duration_ms: 300_000, // 5 min lockout
            pbkdf2_iterations: 20_000,
            sessions: BTreeMap::new(),
        };
        mgr.define_role("admin", "Full system & RBAC administrator", ["*"], []);
        mgr.define_role(
            "operator",
            "Field engineer: device polling, binary inspection, SQLite read/backup",
            ["meter:*", "binary:*", "db:read", "db:backup", "agent:submit"],
            ["rbac:*", "audit:delete"],
        );
        mgr.define_role(
            "auditor",
            "Security auditor: read-only access + SHA-256 audit verification & export",
            ["*:read", "audit:verify", "export:*"],
            ["*:write", "*:delete"],
        );
        mgr.define_role("viewer", "Read-only observer", ["*:read"], []);
        mgr
    }

    pub fn define_role<'a>(
        &mut self,
        id: impl Into<String>,
        description: impl Into<String>,
        allow: impl IntoIterator<Item = &'a str>,
        deny: impl IntoIterator<Item = &'a str>,
    ) {
        let id = id.into();
        self.roles.insert(
            id.clone(),
            Role {
                id,
                description: description.into(),
                allow: allow.into_iter().map(String::from).collect(),
                deny: deny.into_iter().map(String::from).collect(),
            },
        );
    }

    pub fn create_user(
        &mut self,
        username: impl Into<String>,
        display_name: impl Into<String>,
        password: &str,
        salt: &[u8],
        roles: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<(), RbacError> {
        let uname = username.into();
        if self.users.contains_key(&uname) {
            return Err(RbacError::UserExists(uname));
        }
        let mut role_set = BTreeSet::new();
        for r in roles {
            let rid = r.into();
            if !self.roles.contains_key(&rid) {
                return Err(RbacError::RoleNotFound(rid));
            }
            role_set.insert(rid);
        }
        let account = UserAccount {
            username: uname.clone(),
            display_name: display_name.into(),
            password: PasswordDigest::hash_password(password, salt, self.pbkdf2_iterations),
            roles: role_set,
            denied_overrides: BTreeSet::new(),
            disabled: false,
            failed_attempts: 0,
            locked_until_ms: 0,
        };
        self.users.insert(uname, account);
        Ok(())
    }

    pub fn set_user_disabled(&mut self, username: &str, disabled: bool) -> Result<(), RbacError> {
        let u = self
            .users
            .get_mut(username)
            .ok_or_else(|| RbacError::UserNotFound(username.into()))?;
        u.disabled = disabled;
        Ok(())
    }

    pub fn add_user_deny_override(&mut self, username: &str, permission: impl Into<String>) -> Result<(), RbacError> {
        let u = self
            .users
            .get_mut(username)
            .ok_or_else(|| RbacError::UserNotFound(username.into()))?;
        u.denied_overrides.insert(permission.into());
        Ok(())
    }

    /// Authenticates a user with brute-force lockout protection and issues a time-bounded `SessionToken`.
    pub fn authenticate(
        &mut self,
        username: &str,
        password: &str,
        now_ms: u64,
        ttl_ms: u64,
    ) -> Result<SessionToken, RbacError> {
        let max_fail = self.max_failed_attempts;
        let lock_dur = self.lockout_duration_ms;
        let u = self
            .users
            .get_mut(username)
            .ok_or_else(|| RbacError::UserNotFound(username.into()))?;
        if u.disabled {
            return Err(RbacError::UserDisabled(username.into()));
        }
        if u.locked_until_ms > now_ms {
            return Err(RbacError::AccountLocked(username.into(), u.locked_until_ms));
        }
        if !u.password.verify(password) {
            u.failed_attempts += 1;
            if u.failed_attempts >= max_fail {
                u.locked_until_ms = now_ms.saturating_add(lock_dur);
                u.failed_attempts = 0;
            }
            return Err(RbacError::InvalidCredentials(username.into()));
        }
        u.failed_attempts = 0;
        u.locked_until_ms = 0;

        static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
        let entropy = generate_session_entropy(seq);
        let mut h = Sha256::new();
        h.update(b"nexa-session-v2:");
        h.update(username.as_bytes());
        h.update(now_ms.to_le_bytes());
        h.update(seq.to_le_bytes());
        h.update(entropy);
        let tok_hex = to_hex(&h.finalize());
        let session = SessionToken {
            token: tok_hex.clone(),
            username: username.to_string(),
            issued_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(ttl_ms),
        };
        // Evict expired sessions to prevent unbounded memory growth
        self.sessions.retain(|_, s| s.expires_at_ms > now_ms);
        self.sessions.insert(tok_hex, session.clone());
        Ok(session)
    }

    pub fn validate_session(&self, token: &str, now_ms: u64) -> Result<&SessionToken, RbacError> {
        let sess = self.sessions.get(token).ok_or(RbacError::InvalidSession)?;
        if now_ms >= sess.expires_at_ms {
            return Err(RbacError::InvalidSession);
        }
        let u = self
            .users
            .get(&sess.username)
            .ok_or(RbacError::InvalidSession)?;
        if u.disabled {
            return Err(RbacError::UserDisabled(sess.username.clone()));
        }
        Ok(sess)
    }

    /// Evaluates authorization using strict **Deny-overrides-Allow** across all assigned roles and user overrides.
    pub fn authorize(&self, username: &str, required_permission: &str) -> Result<(), RbacError> {
        let u = self
            .users
            .get(username)
            .ok_or_else(|| RbacError::UserNotFound(username.into()))?;
        if u.disabled {
            return Err(RbacError::UserDisabled(username.into()));
        }
        if u.denied_overrides
            .iter()
            .any(|p| permission_matches(p, required_permission))
        {
            return Err(RbacError::PermissionDenied {
                username: username.into(),
                permission: required_permission.into(),
            });
        }

        let mut allowed = false;
        for role_id in &u.roles {
            if let Some(role) = self.roles.get(role_id) {
                if role.deny.iter().any(|p| permission_matches(p, required_permission)) {
                    return Err(RbacError::PermissionDenied {
                        username: username.into(),
                        permission: required_permission.into(),
                    });
                }
                if role.allow.iter().any(|p| permission_matches(p, required_permission)) {
                    allowed = true;
                }
            }
        }
        if allowed {
            Ok(())
        } else {
            Err(RbacError::PermissionDenied {
                username: username.into(),
                permission: required_permission.into(),
            })
        }
    }

    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), RbacError> {
        let p = path.as_ref();
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| RbacError::Persistence(e.to_string()))?;
        }
        let tmp = p.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| RbacError::Persistence(e.to_string()))?;
        fs::write(&tmp, body).map_err(|e| RbacError::Persistence(e.to_string()))?;
        fs::rename(&tmp, p).map_err(|e| RbacError::Persistence(e.to_string()))?;
        Ok(())
    }

    pub fn load_json(path: impl AsRef<Path>) -> Result<Self, RbacError> {
        let raw = fs::read_to_string(path.as_ref())
            .map_err(|e| RbacError::Persistence(e.to_string()))?;
        serde_json::from_str(&raw).map_err(|e| RbacError::Persistence(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rbac_enforces_pbkdf2_lockout_deny_override_sessions_and_persistence() {
        let mut rbac = RbacManager::with_builtin_roles();
        rbac.pbkdf2_iterations = 1000; // fast deterministic iterations in unit test
        rbac.max_failed_attempts = 2;

        rbac.create_user("alice", "Alice (Field Eng)", "S3cur3!Pass", b"salt-alice-01", ["operator"])
            .unwrap();
        rbac.create_user("bob", "Bob (Auditor)", "Aud1t!Pass", b"salt-bob-02", ["auditor"])
            .unwrap();

        // Role permission checks
        assert!(rbac.authorize("alice", "meter:write").is_ok());
        assert!(rbac.authorize("alice", "db:backup").is_ok());
        assert!(rbac.authorize("alice", "rbac:manage").is_err());
        assert!(rbac.authorize("bob", "audit:verify").is_ok());
        assert!(rbac.authorize("bob", "meter:write").is_err());

        // Explicit user deny override beats role allow
        rbac.add_user_deny_override("alice", "meter:write").unwrap();
        assert!(rbac.authorize("alice", "meter:write").is_err());
        assert!(rbac.authorize("alice", "meter:read").is_ok());

        // Brute-force lockout after 2 failed attempts
        assert!(matches!(
            rbac.authenticate("bob", "wrong1", 1000, 60_000),
            Err(RbacError::InvalidCredentials(_))
        ));
        assert!(matches!(
            rbac.authenticate("bob", "wrong2", 2000, 60_000),
            Err(RbacError::InvalidCredentials(_))
        ));
        assert!(matches!(
            rbac.authenticate("bob", "Aud1t!Pass", 3000, 60_000),
            Err(RbacError::AccountLocked(_, _))
        ));

        // After lockout expires, valid login issues session token that enforces TTL
        let sess = rbac.authenticate("bob", "Aud1t!Pass", 400_000, 60_000).unwrap();
        assert!(rbac.validate_session(&sess.token, 410_000).is_ok());
        assert!(matches!(
            rbac.validate_session(&sess.token, 470_000),
            Err(RbacError::InvalidSession)
        ));

        // Atomic persistence stores salted PBKDF2 hash (never plaintext password)
        let path = std::env::temp_dir().join("nexa-rbac-test.json");
        let _ = fs::remove_file(&path);
        rbac.save_json(&path).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("S3cur3!Pass"));
        let loaded = RbacManager::load_json(&path).unwrap();
        assert!(loaded.users["alice"].password.verify("S3cur3!Pass"));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn session_tokens_are_unique_at_same_timestamp_and_prune_expired() {
        let mut rbac = RbacManager::with_builtin_roles();
        rbac.pbkdf2_iterations = 100;
        rbac.create_user("alice", "Alice", "s3cr3t!", b"salt-1", ["admin"]).unwrap();
        let s1 = rbac.authenticate("alice", "s3cr3t!", 10_000, 500).unwrap();
        let s2 = rbac.authenticate("alice", "s3cr3t!", 10_000, 500).unwrap();
        assert_ne!(s1.token, s2.token, "tokens issued in same ms must not collide");
        let _s3 = rbac.authenticate("alice", "s3cr3t!", 20_000, 500).unwrap();
        assert_eq!(rbac.sessions.len(), 1, "expired sessions must be pruned");
    }
}
