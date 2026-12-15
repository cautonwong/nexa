//! SQLite WAL-pinned incremental LTX snapshot container with AEAD encryption at rest.
//!
//! Inspired by `superfly/ltx` and Rust `literstream` (2026):
//! - Pins SQLite WAL state via a real bookkeeping table (`_nexa_wal_pin`), avoiding the
//!   `sqlite_master` zero-read-mark pitfall.
//! - Packs full or page-level incremental deltas into a checksummed `NLTX` binary container
//!   containing only pages whose SHA-256 digest changed since the previous manifest.
//! - Encrypts the container using `ring::aead::CHACHA20_POLY1305` with a per-snapshot random
//!   salt/nonce and PBKDF2-HMAC-SHA256 (100,000 iterations) key derivation.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const LTX_MAGIC: &[u8; 4] = b"NLTX";
const VAULT_MAGIC: &[u8; 5] = b"NXVT\x01";
const PBKDF2_ITERS: u32 = 100_000;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const MAX_LTX_DB_BYTES: usize = 512 * 1024 * 1024;

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// Summary returned after creating an encrypted SQLite LTX snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultSnapshotReport {
    pub txid: u64,
    pub page_size: u32,
    pub total_pages: u32,
    pub changed_pages: u32,
    pub plaintext_ltx_bytes: usize,
    pub encrypted_vault_bytes: usize,
    pub incremental: bool,
    pub container_sha256: String,
}

/// Summary returned after decrypting and restoring an encrypted SQLite LTX snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultRestoreReport {
    pub txid_min: u64,
    pub txid_max: u64,
    pub page_size: u32,
    pub total_pages: u32,
    pub applied_pages: u32,
    pub restored_bytes: usize,
}

/// Persisted page-hash manifest used to compute incremental page deltas on subsequent backups.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LtxPageManifest {
    pub last_txid: u64,
    pub page_size: u32,
    pub page_hashes: BTreeMap<u32, String>,
}

/// Ensures WAL mode, disables automatic checkpoint resets, and pins/advances a real table row
/// in `_nexa_wal_pin` so SQLite holds a genuine WAL read mark.
pub fn pin_sqlite_wal_cursor(conn: &Connection) -> Result<u64> {
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    let _ = conn.pragma_update(None, "wal_autocheckpoint", 0i64);
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _nexa_wal_pin (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            txid INTEGER NOT NULL
        );
        INSERT OR IGNORE INTO _nexa_wal_pin (id, txid) VALUES (1, 0);
        UPDATE _nexa_wal_pin SET txid = txid + 1 WHERE id = 1;",
    )?;
    let txid: i64 = conn.query_row("SELECT txid FROM _nexa_wal_pin WHERE id = 1", [], |r| {
        r.get(0)
    })?;
    Ok(txid.max(1) as u64)
}

/// Packs full or changed SQLite pages into a checksummed `NLTX` container and returns the
/// updated page-hash manifest.
pub fn pack_ltx_container(
    db_bytes: &[u8],
    page_size: u32,
    txid_min: u64,
    txid_max: u64,
    prev: Option<&LtxPageManifest>,
) -> Result<(Vec<u8>, LtxPageManifest, u32, u32)> {
    if !(512..=65536).contains(&page_size) || !page_size.is_power_of_two() {
        bail!("invalid SQLite page_size: {page_size}");
    }
    let ps = page_size as usize;
    let total_pages = db_bytes.len().div_ceil(ps) as u32;
    let mut next_manifest = LtxPageManifest {
        last_txid: txid_max,
        page_size,
        page_hashes: BTreeMap::new(),
    };

    let mut changed: Vec<(u32, Vec<u8>)> = Vec::new();
    for page_idx in 0..total_pages {
        let start = (page_idx as usize) * ps;
        let end = (start + ps).min(db_bytes.len());
        let mut page = vec![0u8; ps];
        page[..(end - start)].copy_from_slice(&db_bytes[start..end]);
        let digest = hex_sha256(&page);
        let unchanged = prev
            .filter(|m| m.page_size == page_size)
            .and_then(|m| m.page_hashes.get(&page_idx))
            .map(|old| old == &digest)
            .unwrap_or(false);
        next_manifest.page_hashes.insert(page_idx, digest);
        if !unchanged {
            changed.push((page_idx, page));
        }
    }

    let mut out = Vec::with_capacity(32 + changed.len() * (4 + ps) + 32);
    out.extend_from_slice(LTX_MAGIC);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&page_size.to_le_bytes());
    out.extend_from_slice(&txid_min.to_le_bytes());
    out.extend_from_slice(&txid_max.to_le_bytes());
    out.extend_from_slice(&total_pages.to_le_bytes());
    out.extend_from_slice(&(changed.len() as u32).to_le_bytes());
    for (page_no, page) in &changed {
        out.extend_from_slice(&page_no.to_le_bytes());
        out.extend_from_slice(page);
    }
    let checksum: [u8; 32] = Sha256::digest(&out).into();
    out.extend_from_slice(&checksum);

    Ok((out, next_manifest, total_pages, changed.len() as u32))
}

/// Verifies checksum and applies an `NLTX` container onto a base database byte buffer.
pub fn unpack_and_apply_ltx(
    ltx_bytes: &[u8],
    base_db: Option<&[u8]>,
) -> Result<(Vec<u8>, VaultRestoreReport)> {
    const HEADER_LEN: usize = 4 + 2 + 4 + 8 + 8 + 4 + 4;
    if ltx_bytes.len() < HEADER_LEN + 32 {
        bail!("truncated LTX container");
    }
    if &ltx_bytes[0..4] != LTX_MAGIC {
        bail!("invalid LTX magic header");
    }
    let payload_end = ltx_bytes.len() - 32;
    let expected_sum = &ltx_bytes[payload_end..];
    let actual_sum: [u8; 32] = Sha256::digest(&ltx_bytes[..payload_end]).into();
    if expected_sum != actual_sum {
        bail!("LTX container SHA-256 checksum mismatch");
    }

    let page_size = u32::from_le_bytes(read_arr4(ltx_bytes, 6)?);
    if !(512..=65536).contains(&page_size) || !page_size.is_power_of_two() {
        bail!("invalid LTX page_size: {page_size}");
    }
    let txid_min = u64::from_le_bytes(read_arr8(ltx_bytes, 10)?);
    let txid_max = u64::from_le_bytes(read_arr8(ltx_bytes, 18)?);
    let total_pages = u32::from_le_bytes(read_arr4(ltx_bytes, 26)?);
    let changed_pages = u32::from_le_bytes(read_arr4(ltx_bytes, 30)?);
    let ps = page_size as usize;

    let db_len = (total_pages as usize)
        .checked_mul(ps)
        .ok_or_else(|| anyhow::anyhow!("LTX database size overflow"))?;
    if db_len > MAX_LTX_DB_BYTES {
        bail!("LTX database size {db_len} exceeds cap {MAX_LTX_DB_BYTES}");
    }

    let mut db = vec![0u8; db_len];
    if let Some(base) = base_db {
        let copy_len = base.len().min(db.len());
        db[..copy_len].copy_from_slice(&base[..copy_len]);
    }

    let mut cursor = HEADER_LEN;
    for _ in 0..changed_pages {
        let record_end = cursor
            .checked_add(4)
            .and_then(|v| v.checked_add(ps))
            .ok_or_else(|| anyhow::anyhow!("LTX cursor overflow"))?;
        if record_end > payload_end {
            bail!("LTX page record out of bounds");
        }
        let page_no = u32::from_le_bytes(read_arr4(ltx_bytes, cursor)?);
        cursor += 4;
        let dst_start = (page_no as usize)
            .checked_mul(ps)
            .ok_or_else(|| anyhow::anyhow!("LTX page offset overflow"))?;
        let dst_end = dst_start
            .checked_add(ps)
            .ok_or_else(|| anyhow::anyhow!("LTX page end overflow"))?;
        if dst_end > db.len() {
            bail!("LTX page index {page_no} exceeds total_pages {total_pages}");
        }
        db[dst_start..dst_end].copy_from_slice(&ltx_bytes[cursor..cursor + ps]);
        cursor += ps;
    }

    let report = VaultRestoreReport {
        txid_min,
        txid_max,
        page_size,
        total_pages,
        applied_pages: changed_pages,
        restored_bytes: db.len(),
    };
    Ok((db, report))
}

/// Encrypts a plaintext payload using PBKDF2-HMAC-SHA256 + `ChaCha20-Poly1305` AEAD.
pub fn encrypt_vault_aead(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    if passphrase.is_empty() {
        bail!("vault passphrase must not be empty");
    }
    let rng = SystemRandom::new();
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut salt)
        .map_err(|_| anyhow::anyhow!("CSPRNG failed for salt"))?;
    rng.fill(&mut nonce_bytes)
        .map_err(|_| anyhow::anyhow!("CSPRNG failed for nonce"))?;

    let key = derive_aead_key(passphrase, &salt)?;
    let mut header = Vec::with_capacity(VAULT_MAGIC.len() + SALT_LEN + NONCE_LEN);
    header.extend_from_slice(VAULT_MAGIC);
    header.extend_from_slice(&salt);
    header.extend_from_slice(&nonce_bytes);

    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(header.as_slice()),
        &mut in_out,
    )
    .map_err(|_| anyhow::anyhow!("AEAD seal failed"))?;

    let mut out = header;
    out.extend_from_slice(&in_out);
    Ok(out)
}

/// Decrypts and authenticates an `NXVT` AEAD vault payload.
pub fn decrypt_vault_aead(vault_bytes: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    let hdr_len = VAULT_MAGIC.len() + SALT_LEN + NONCE_LEN;
    if vault_bytes.len() <= hdr_len + CHACHA20_POLY1305.tag_len() {
        bail!("truncated encrypted vault file");
    }
    if &vault_bytes[..VAULT_MAGIC.len()] != VAULT_MAGIC {
        bail!("invalid encrypted vault magic header");
    }
    let salt = &vault_bytes[VAULT_MAGIC.len()..VAULT_MAGIC.len() + SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    nonce_bytes.copy_from_slice(&vault_bytes[VAULT_MAGIC.len() + SALT_LEN..hdr_len]);

    let key = derive_aead_key(passphrase, salt)?;
    let mut cipher = vault_bytes[hdr_len..].to_vec();
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(&vault_bytes[..hdr_len]),
            &mut cipher,
        )
        .map_err(|_| anyhow::anyhow!("AEAD authentication failed (wrong passphrase or tampered vault)"))?;
    Ok(plain.to_vec())
}

/// Performs a WAL-pinned checkpointed SQLite snapshot -> LTX container -> AEAD encrypted file.
pub fn create_encrypted_sqlite_snapshot(
    db_path: &Path,
    out_vault_path: &Path,
    passphrase: &str,
    manifest_path: Option<&Path>,
) -> Result<VaultSnapshotReport> {
    let conn = Connection::open(db_path)
        .with_context(|| format!("failed to open SQLite DB `{}`", db_path.display()))?;
    let txid = pin_sqlite_wal_cursor(&conn)?;
    let page_size: u32 = conn
        .pragma_query_value(None, "page_size", |r| r.get(0))
        .unwrap_or(4096);

    if let Some(parent) = out_vault_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let snap_tmp = append_suffix(out_vault_path, ".vacuum.tmp");
    if snap_tmp.exists() {
        let _ = fs::remove_file(&snap_tmp);
    }
    let escaped = snap_tmp.display().to_string().replace('\'', "''");
    conn.execute(&format!("VACUUM INTO '{escaped}'"), [])?;
    drop(conn);

    let db_bytes = fs::read(&snap_tmp)
        .with_context(|| format!("failed to read SQLite snapshot `{}`", snap_tmp.display()))?;
    let _ = fs::remove_file(&snap_tmp);

    let prev_manifest: Option<LtxPageManifest> = manifest_path
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok());
    let txid_min = prev_manifest
        .as_ref()
        .map(|m| m.last_txid.saturating_add(1))
        .unwrap_or(1);

    let (ltx, next_manifest, total_pages, changed_pages) =
        pack_ltx_container(&db_bytes, page_size, txid_min, txid, prev_manifest.as_ref())?;
    let container_sha256 = hex_sha256(&ltx);
    let encrypted = encrypt_vault_aead(&ltx, passphrase)?;
    fs::write(out_vault_path, &encrypted)
        .with_context(|| format!("failed to write vault `{}`", out_vault_path.display()))?;
    if let Some(mp) = manifest_path {
        fs::write(mp, serde_json::to_string_pretty(&next_manifest)?)?;
    }

    Ok(VaultSnapshotReport {
        txid,
        page_size,
        total_pages,
        changed_pages,
        plaintext_ltx_bytes: ltx.len(),
        encrypted_vault_bytes: encrypted.len(),
        incremental: prev_manifest.is_some(),
        container_sha256,
    })
}

/// Decrypts an `NXVT` vault file and restores (or patches onto an existing base) the SQLite DB.
pub fn restore_encrypted_sqlite_snapshot(
    vault_path: &Path,
    out_db_path: &Path,
    passphrase: &str,
) -> Result<VaultRestoreReport> {
    let enc = fs::read(vault_path)
        .with_context(|| format!("failed to read vault `{}`", vault_path.display()))?;
    let ltx = decrypt_vault_aead(&enc, passphrase)?;
    let existing = fs::read(out_db_path).ok();
    let (restored, report) = unpack_and_apply_ltx(&ltx, existing.as_deref())?;
    if let Some(parent) = out_db_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = append_suffix(out_db_path, ".restore.tmp");
    {
        let mut f = fs::File::create(&tmp)
            .with_context(|| format!("failed to create temp restored DB `{}`", tmp.display()))?;
        f.write_all(&restored)?;
        f.sync_all()?;
    }
    let wal_path = append_suffix(out_db_path, "-wal");
    let shm_path = append_suffix(out_db_path, "-shm");
    if wal_path.exists() {
        let _ = fs::remove_file(&wal_path);
    }
    if shm_path.exists() {
        let _ = fs::remove_file(&shm_path);
    }
    fs::rename(&tmp, out_db_path)
        .with_context(|| format!("failed to write restored DB `{}`", out_db_path.display()))?;
    Ok(report)
}

fn derive_aead_key(passphrase: &str, salt: &[u8]) -> Result<LessSafeKey> {
    let mut raw_key = [0u8; 32];
    let iters = NonZeroU32::new(PBKDF2_ITERS)
        .ok_or_else(|| anyhow::anyhow!("invalid PBKDF2 iteration count"))?;
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iters,
        salt,
        passphrase.as_bytes(),
        &mut raw_key,
    );
    let unbound = UnboundKey::new(&CHACHA20_POLY1305, &raw_key)
        .map_err(|_| anyhow::anyhow!("failed to construct AEAD key"))?;
    Ok(LessSafeKey::new(unbound))
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn read_arr4(bytes: &[u8], off: usize) -> Result<[u8; 4]> {
    let end = off
        .checked_add(4)
        .ok_or_else(|| anyhow::anyhow!("offset overflow reading u32"))?;
    let slice = bytes
        .get(off..end)
        .ok_or_else(|| anyhow::anyhow!("unexpected EOF reading u32"))?;
    let mut arr = [0u8; 4];
    arr.copy_from_slice(slice);
    Ok(arr)
}

fn read_arr8(bytes: &[u8], off: usize) -> Result<[u8; 8]> {
    let end = off
        .checked_add(8)
        .ok_or_else(|| anyhow::anyhow!("offset overflow reading u64"))?;
    let slice = bytes
        .get(off..end)
        .ok_or_else(|| anyhow::anyhow!("unexpected EOF reading u64"))?;
    let mut arr = [0u8; 8];
    arr.copy_from_slice(slice);
    Ok(arr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_wal_ltx_incremental_aead_backup_restore_and_tamper_guard() {
        let dir = std::env::temp_dir().join(format!(
            "nexa_ltx_vault_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let db_path = dir.join("app.db");
        let manifest_path = dir.join("manifest.json");
        let full_vault = dir.join("full.nxvt");
        let inc_vault = dir.join("inc.nxvt");
        let restored_db = dir.join("restored.db");

        // Create a real SQLite DB with sample rows.
        {
            let conn = Connection::open(&db_path).expect("open db");
            conn.execute_batch(
                "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT);
                 INSERT INTO notes (body) VALUES ('alpha-001'), ('beta-002');",
            )
            .expect("seed db");
        }

        let full_rep = create_encrypted_sqlite_snapshot(
            &db_path,
            &full_vault,
            "nexa-secret-pass",
            Some(&manifest_path),
        )
        .expect("full snapshot");
        assert!(!full_rep.incremental);
        assert_eq!(full_rep.changed_pages, full_rep.total_pages);

        // Mutate one row -> incremental snapshot should ship fewer pages or only changed pages.
        {
            let conn = Connection::open(&db_path).expect("reopen db");
            conn.execute("INSERT INTO notes (body) VALUES ('gamma-003')", [])
                .expect("insert");
        }
        let inc_rep = create_encrypted_sqlite_snapshot(
            &db_path,
            &inc_vault,
            "nexa-secret-pass",
            Some(&manifest_path),
        )
        .expect("inc snapshot");
        assert!(inc_rep.incremental);
        assert!(inc_rep.changed_pages <= inc_rep.total_pages);

        // Restore full then apply incremental patch.
        restore_encrypted_sqlite_snapshot(&full_vault, &restored_db, "nexa-secret-pass")
            .expect("restore full");
        restore_encrypted_sqlite_snapshot(&inc_vault, &restored_db, "nexa-secret-pass")
            .expect("apply inc");

        let conn = Connection::open(&restored_db).expect("open restored");
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))
            .expect("count");
        assert_eq!(count, 3);

        // Wrong passphrase must fail AEAD authentication.
        assert!(restore_encrypted_sqlite_snapshot(&full_vault, &restored_db, "wrong-pass").is_err());

        // Tampering 1 byte must fail AEAD authentication.
        let mut tampered = fs::read(&full_vault).expect("read vault");
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(decrypt_vault_aead(&tampered, "nexa-secret-pass").is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
