//! Single-file SQLite persistence & workflow engine for Nexa Desk.
//!
//! Covers Shared Inbox, Auto-Assignment (skipping Offline/Away agents),
//! SLA evaluation, Macros, Help Center Knowledge Base, CSAT, Webhooks, and Audit Logs.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

fn generate_visitor_token() -> String {
    let mut bytes = [0u8; 32];
    #[cfg(unix)]
    let filled = fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes))
        .is_ok();
    #[cfg(not(unix))]
    let filled = false;
    if !filled {
        let mut h = Sha256::new();
        h.update(b"nexa-desk-visitor-v1:");
        h.update(std::process::id().to_le_bytes());
        h.update(now_unix().to_le_bytes());
        for i in 0..4u64 {
            let mut hasher = RandomState::new().build_hasher();
            hasher.write_u64(i);
            h.update(hasher.finish().to_le_bytes());
        }
        bytes.copy_from_slice(&h.finalize());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

use crate::models::{
    ActivityLogEntry, Agent, AgentLoadSummary, AgentStatus, ChannelKind, Conversation,
    ConversationStatus, DeskAnalytics, InboxFilter, KbArticle, MacroRule, Message, MessageKind,
    Priority, SlaState, Team, WebhookConfig, WebhookDelivery, evaluate_sla, now_unix,
};

pub struct DeskStore {
    conn: Connection,
}

impl DeskStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).ok();
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open Nexa Desk SQLite at {}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;
        let store = Self { conn };
        store.init_schema()?;
        store.seed_if_empty()?;
        Ok(store)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let store = Self { conn };
        store.init_schema()?;
        store.seed_if_empty()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS teams (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                description TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS agents (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                email TEXT NOT NULL UNIQUE,
                role TEXT NOT NULL DEFAULT 'agent',
                team_id INTEGER REFERENCES teams(id),
                status TEXT NOT NULL DEFAULT 'online',
                max_capacity INTEGER NOT NULL DEFAULT 8
            );
            CREATE TABLE IF NOT EXISTS contacts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                email TEXT NOT NULL DEFAULT '',
                phone TEXT NOT NULL DEFAULT '',
                custom_attributes TEXT NOT NULL DEFAULT '{}'
            );
            CREATE TABLE IF NOT EXISTS conversations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                subject TEXT NOT NULL,
                channel TEXT NOT NULL DEFAULT 'live_chat',
                status TEXT NOT NULL DEFAULT 'open',
                priority TEXT NOT NULL DEFAULT 'medium',
                contact_id INTEGER NOT NULL REFERENCES contacts(id),
                team_id INTEGER REFERENCES teams(id),
                assignee_id INTEGER REFERENCES agents(id),
                tags TEXT NOT NULL DEFAULT '[]',
                custom_attributes TEXT NOT NULL DEFAULT '{}',
                snoozed_until INTEGER,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                first_response_at INTEGER,
                resolved_at INTEGER,
                sla_clock_start INTEGER NOT NULL,
                csat_score INTEGER,
                csat_comment TEXT,
                visitor_token TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                kind TEXT NOT NULL,
                author_name TEXT NOT NULL,
                body TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS macros (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                reply_template TEXT NOT NULL,
                add_tags TEXT NOT NULL DEFAULT '[]',
                set_status TEXT,
                assign_team_id INTEGER REFERENCES teams(id)
            );
            CREATE TABLE IF NOT EXISTS kb_articles (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                slug TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                category TEXT NOT NULL,
                locale TEXT NOT NULL DEFAULT 'zh-CN',
                body TEXT NOT NULL,
                published INTEGER NOT NULL DEFAULT 1,
                views INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS webhooks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                url TEXT NOT NULL,
                secret TEXT NOT NULL DEFAULT '',
                events TEXT NOT NULL DEFAULT '[]',
                enabled INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE IF NOT EXISTS webhook_deliveries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                delivery_id TEXT NOT NULL,
                webhook_id INTEGER NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE,
                event_type TEXT NOT NULL,
                status_code INTEGER NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 1,
                outcome TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS activity_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                conversation_id INTEGER,
                actor TEXT NOT NULL,
                action TEXT NOT NULL,
                detail TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );",
        )?;
        // Schema migration for existing DBs without visitor_token
        let has_col = self
            .conn
            .prepare("PRAGMA table_info(conversations)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .any(|c| c.is_ok_and(|name| name == "visitor_token"));
        if !has_col {
            self.conn.execute(
                "ALTER TABLE conversations ADD COLUMN visitor_token TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        let missing: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM conversations WHERE visitor_token = ''")?
            .query_map([], |r| r.get::<_, i64>(0))?
            .filter_map(std::result::Result::ok)
            .collect();
        for id in missing {
            self.conn.execute(
                "UPDATE conversations SET visitor_token = ?1 WHERE id = ?2",
                params![generate_visitor_token(), id],
            )?;
        }
        Ok(())
    }

    pub fn get_visitor_token(&self, conv_id: i64) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT visitor_token FROM conversations WHERE id = ?1",
                params![conv_id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn verify_visitor_token(&self, conv_id: i64, provided: &str) -> Result<bool> {
        let Some(stored) = self.get_visitor_token(conv_id)? else {
            return Ok(false);
        };
        if stored.is_empty() || provided.len() != stored.len() {
            return Ok(false);
        }
        let mut diff = 0u8;
        for (a, b) in stored.bytes().zip(provided.bytes()) {
            diff |= a ^ b;
        }
        Ok(diff == 0)
    }

    fn seed_if_empty(&self) -> Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM teams", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(());
        }

        let now = now_unix();
        // Teams
        self.conn.execute(
            "INSERT INTO teams (name, description) VALUES (?1, ?2)",
            params!["Core Support", "Frontline customer support & live chat"],
        )?;
        self.conn.execute(
            "INSERT INTO teams (name, description) VALUES (?1, ?2)",
            params!["Firmware & Hardware", "Embedded & DLMS/meter engineering escalations"],
        )?;
        self.conn.execute(
            "INSERT INTO teams (name, description) VALUES (?1, ?2)",
            params!["Billing & Enterprise", "Invoices, SSO, SLA & enterprise licensing"],
        )?;

        // Agents (mix of online, away, offline to exercise LibreDesk auto-assign rules)
        self.conn.execute(
            "INSERT INTO agents (name, email, role, team_id, status, max_capacity) VALUES (?1,?2,?3,?4,?5,?6)",
            params!["Lin Wei", "lin.wei@nexadesk.local", "admin", 1, "online", 6],
        )?;
        self.conn.execute(
            "INSERT INTO agents (name, email, role, team_id, status, max_capacity) VALUES (?1,?2,?3,?4,?5,?6)",
            params!["Sora Takahashi", "sora@nexadesk.local", "agent", 1, "online", 6],
        )?;
        self.conn.execute(
            "INSERT INTO agents (name, email, role, team_id, status, max_capacity) VALUES (?1,?2,?3,?4,?5,?6)",
            params!["Kenji Sato", "kenji@nexadesk.local", "agent", 2, "away", 5],
        )?;
        self.conn.execute(
            "INSERT INTO agents (name, email, role, team_id, status, max_capacity) VALUES (?1,?2,?3,?4,?5,?6)",
            params!["Alex Rivera", "alex@nexadesk.local", "agent", 3, "offline", 5],
        )?;

        // Contacts
        self.conn.execute(
            "INSERT INTO contacts (name, email, phone, custom_attributes) VALUES (?1,?2,?3,?4)",
            params![
                "Zhang Min",
                "zhang.min@gridpower.cn",
                "+86-138-0013-8000",
                r#"{"plan":"Enterprise","region":"CN-East","seats":"120"}"#
            ],
        )?;
        self.conn.execute(
            "INSERT INTO contacts (name, email, phone, custom_attributes) VALUES (?1,?2,?3,?4)",
            params![
                "Elena Vance",
                "elena@northstar.io",
                "+1-415-555-0192",
                r#"{"plan":"Pro","region":"US-West","sso":"OIDC"}"#
            ],
        )?;
        self.conn.execute(
            "INSERT INTO contacts (name, email, phone, custom_attributes) VALUES (?1,?2,?3,?4)",
            params![
                "Haruto Mori",
                "mori@kanto-energy.jp",
                "+81-90-4412-8831",
                r#"{"plan":"Enterprise","region":"JP-Tokyo","device":"HFP-3.0"}"#
            ],
        )?;
        self.conn.execute(
            "INSERT INTO contacts (name, email, phone, custom_attributes) VALUES (?1,?2,?3,?4)",
            params![
                "Priya Nair",
                "priya@veridian.dev",
                "+44-7700-900412",
                r#"{"plan":"Starter","region":"EU-West"}"#
            ],
        )?;

        // Seed 4 realistic omnichannel conversations
        // #1: Urgent LiveChat, SLA AT RISK (created 12m ago, FRT target 15m, no first response yet)
        self.conn.execute(
            "INSERT INTO conversations (subject, channel, status, priority, contact_id, team_id, assignee_id, tags, custom_attributes, created_at, updated_at, first_response_at, resolved_at, sla_clock_start)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![
                "Live Chat: OIDC SSO login redirect loop after v2.10 upgrade",
                "live_chat",
                "open",
                "urgent",
                2,
                1,
                1,
                r#"["sso","oidc","urgent"]"#,
                r#"{"browser":"Edge 131","os":"Windows 11"}"#,
                now - 12 * 60,
                now - 2 * 60,
                Option::<i64>::None,
                Option::<i64>::None,
                now - 12 * 60
            ],
        )?;
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![
                1,
                "customer",
                "Elena Vance",
                "Hi! After upgrading our self-hosted instance, Microsoft OIDC sign-in keeps looping back to /login with email_verified=false.",
                now - 12 * 60
            ],
        )?;
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![
                1,
                "private_note",
                "Lin Wei",
                "Internal note: Check KB article 'OIDC Email Verification' — Entra ID tokens sometimes omit email_verified claim.",
                now - 5 * 60
            ],
        )?;

        // #2: High Email, SLA BREACHED (created 45m ago, FRT target 30m, unassigned)
        self.conn.execute(
            "INSERT INTO conversations (subject, channel, status, priority, contact_id, team_id, assignee_id, tags, custom_attributes, created_at, updated_at, first_response_at, resolved_at, sla_clock_start)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![
                "Webhook delivery retries missing X-Delivery-Id header on 502",
                "email",
                "open",
                "high",
                1,
                1,
                Option::<i64>::None,
                r#"["webhook","api","enterprise"]"#,
                r#"{"ticket_ref":"GP-8821"}"#,
                now - 45 * 60,
                now - 45 * 60,
                Option::<i64>::None,
                Option::<i64>::None,
                now - 45 * 60
            ],
        )?;
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![
                2,
                "customer",
                "Zhang Min",
                "Our ERP consumer received duplicate webhook callbacks during a brief 502 outage. How do we deduplicate retried deliveries?",
                now - 45 * 60
            ],
        )?;

        // #3: Medium WhatsApp, Pending (replied in 8m, ON TRACK)
        self.conn.execute(
            "INSERT INTO conversations (subject, channel, status, priority, contact_id, team_id, assignee_id, tags, custom_attributes, created_at, updated_at, first_response_at, resolved_at, sla_clock_start)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![
                "WhatsApp: HFP-3.0 firmware OTA checksum verification failed",
                "whatsapp",
                "pending",
                "medium",
                3,
                2,
                2,
                r#"["firmware","ota","whatsapp"]"#,
                r#"{"serial":"JP-HFP-00419"}"#,
                now - 90 * 60,
                now - 35 * 60,
                Some(now - 82 * 60),
                Option::<i64>::None,
                now - 90 * 60
            ],
        )?;
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![
                3,
                "customer",
                "Haruto Mori",
                "Hello, device JP-HFP-00419 reports SHA-256 mismatch on OTA block 14. Can you confirm the signed manifest?",
                now - 90 * 60
            ],
        )?;
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![
                3,
                "agent_public",
                "Sora Takahashi",
                "Hi Haruto! Please confirm whether your gateway is running TLS 1.2 or HTTP proxy chunking. I attached the SHA-256 checklist from our KB.",
                now - 82 * 60
            ],
        )?;

        // #4: Low LiveChat, Resolved + CSAT 5/5
        self.conn.execute(
            "INSERT INTO conversations (subject, channel, status, priority, contact_id, team_id, assignee_id, tags, custom_attributes, created_at, updated_at, first_response_at, resolved_at, sla_clock_start, csat_score, csat_comment)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                "How to embed the Live Chat widget on a dark-mode docs site?",
                "live_chat",
                "resolved",
                "low",
                4,
                1,
                2,
                r#"["widget","help-center"]"#,
                r#"{"site":"docs.veridian.dev"}"#,
                now - 240 * 60,
                now - 180 * 60,
                Some(now - 234 * 60),
                Some(now - 180 * 60),
                now - 240 * 60,
                Some(5),
                Some("Super fast and clear answer!")
            ],
        )?;
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![
                4,
                "customer",
                "Priya Nair",
                "Can I load the Live Chat widget without a white flash on our dark-mode site?",
                now - 240 * 60
            ],
        )?;
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![
                4,
                "agent_public",
                "Sora Takahashi",
                "Yes! Pass data-theme=\"dark\" on the widget script tag or open /widget?theme=dark directly. It respects system dark mode with zero white flash.",
                now - 234 * 60
            ],
        )?;

        // Macros / Canned Responses
        self.conn.execute(
            "INSERT INTO macros (name, reply_template, add_tags, set_status, assign_team_id) VALUES (?1,?2,?3,?4,?5)",
            params![
                "OIDC Email Verification Fix",
                "Hi {{contact.name}}, for Microsoft/Entra OIDC login loops, set `oidc.require_email_verified = false` in config and re-test login. Reference ticket #{{conversation.id}}.",
                r#"["oidc","macro-applied"]"#,
                Some("pending"),
                Some(1)
            ],
        )?;
        self.conn.execute(
            "INSERT INTO macros (name, reply_template, add_tags, set_status, assign_team_id) VALUES (?1,?2,?3,?4,?5)",
            params![
                "Webhook Idempotency Guide",
                "Hi {{contact.name}}, every webhook delivery includes a stable `X-NexaDesk-Delivery-Id` header across retries (up to 3 attempts). Please deduplicate on that ID on your receiver side.",
                r#"["webhook","resolved-by-macro"]"#,
                Some("resolved"),
                Some(1)
            ],
        )?;
        self.conn.execute(
            "INSERT INTO macros (name, reply_template, add_tags, set_status, assign_team_id) VALUES (?1,?2,?3,?4,?5)",
            params![
                "Escalate to Firmware Team",
                "Hi {{contact.name}}, I have escalated ticket #{{conversation.id}} to our Firmware & Hardware engineering team with full logs attached.",
                r#"["escalated","firmware"]"#,
                Some("pending"),
                Some(2)
            ],
        )?;

        // Help Center Knowledge Base Articles
        let kb_seed = [
            (
                "oidc-email-verification",
                "Configuring OIDC SSO & Email Verification",
                "Authentication",
                "en",
                "When integrating Microsoft Entra ID, Okta, or Google OIDC, some identity providers omit the `email_verified` claim. Set `require_email_verified = false` for trusted enterprise tenants to prevent login redirect loops.",
            ),
            (
                "webhook-retries-delivery-id",
                "Webhook Retries & X-NexaDesk-Delivery-Id Deduplication",
                "Integrations",
                "en",
                "Nexa Desk sends outgoing JSON webhooks for conversation.created, message.created, conversation.resolved, sla.breached, and csat.submitted. Failed deliveries retry up to 3 times carrying the identical `X-NexaDesk-Delivery-Id` header so consumers can safely deduplicate.",
            ),
            (
                "live-chat-widget-embed",
                "Embedding the Dark-Mode Live Chat Widget",
                "Channels",
                "en",
                "Open `/widget` or embed `<iframe src=\"http://127.0.0.1:8787/widget\">` on your site. Supports dark/light mode, real-time messaging, inline Help Center search, and 1-5 star CSAT collection.",
            ),
            (
                "sla-and-auto-assignment",
                "SLA Targets, AI Handoff Clock & Capacity Auto-Assignment",
                "Workflows",
                "en",
                "SLA targets default to Urgent (15m FRT / 2h Res), High (30m / 4h), Medium (2h / 24h), Low (8h / 48h). Auto-assignment distributes new tickets to the lowest-load Online agent below max_capacity, automatically skipping Offline and Away agents. When an AI assistant hands off to a human, the next-response SLA clock starts fresh.",
            ),
            (
                "ota-checksum-troubleshooting",
                "Troubleshooting HFP-3.0 Firmware OTA SHA-256 Mismatches",
                "Firmware",
                "zh-CN",
                "如果设备上报 OTA SHA-256 校验失败，请检查网关代理是否修改了分块传输编码、核对签名清单版本，并在必要时使用宏升级至 Firmware & Hardware 团队。",
            ),
        ];
        for (slug, title, cat, locale, body) in kb_seed {
            self.conn.execute(
                "INSERT INTO kb_articles (slug, title, category, locale, body, published, views) VALUES (?1,?2,?3,?4,?5,1,42)",
                params![slug, title, cat, locale, body],
            )?;
        }

        // Default Webhook (disabled until user points it to a live receiver)
        self.conn.execute(
            "INSERT INTO webhooks (name, url, secret, events, enabled) VALUES (?1,?2,?3,?4,?5)",
            params![
                "Local Audit Receiver",
                "http://127.0.0.1:9999/webhook",
                "whsec_nexa_local_demo",
                r#"["conversation.created","message.created","conversation.resolved","csat.submitted"]"#,
                0
            ],
        )?;

        self.log_activity(
            Some(1),
            "System",
            "seed.initialized",
            "Initialized Nexa Desk SQLite database with omnichannel inbox, KB, SLA & macros",
        )?;
        Ok(())
    }

    pub fn log_activity(
        &self,
        conversation_id: Option<i64>,
        actor: &str,
        action: &str,
        detail: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO activity_logs (conversation_id, actor, action, detail, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![conversation_id, actor, action, detail, now_unix()],
        )?;
        Ok(())
    }

    pub fn list_teams(&self) -> Result<Vec<Team>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, description FROM teams ORDER BY id ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(Team {
                id: r.get(0)?,
                name: r.get(1)?,
                description: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_agents(&self) -> Result<Vec<Agent>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.name, a.email, a.role, a.team_id, a.status, a.max_capacity,
                    (SELECT COUNT(*) FROM conversations c WHERE c.assignee_id = a.id AND c.status IN ('open','pending'))
             FROM agents a ORDER BY a.id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let status_s: String = r.get(5)?;
            Ok(Agent {
                id: r.get(0)?,
                name: r.get(1)?,
                email: r.get(2)?,
                role: r.get(3)?,
                team_id: r.get(4)?,
                status: AgentStatus::from_str_lossy(&status_s),
                max_capacity: r.get(6)?,
                active_conversations: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Capacity-aware auto-assignment: picks the lowest-load ONLINE agent under `max_capacity`,
    /// strictly skipping Offline and Away agents (LibreDesk #755 / #705).
    pub fn auto_assign_conversation(&self, conv_id: i64, preferred_team_id: Option<i64>) -> Result<Option<Agent>> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let res = self.auto_assign_inner(conv_id, preferred_team_id);
        match res {
            Ok(v) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    fn auto_assign_inner(&self, conv_id: i64, preferred_team_id: Option<i64>) -> Result<Option<Agent>> {
        let agents = self.list_agents()?;
        let mut eligible: Vec<Agent> = agents
            .into_iter()
            .filter(|a| a.status == AgentStatus::Online && a.active_conversations < a.max_capacity)
            .collect();

        if let Some(tid) = preferred_team_id {
            let team_matches: Vec<Agent> = eligible
                .iter()
                .filter(|a| a.team_id == Some(tid))
                .cloned()
                .collect();
            if !team_matches.is_empty() {
                eligible = team_matches;
            }
        }

        eligible.sort_by_key(|a| (a.active_conversations, a.id));
        if let Some(chosen) = eligible.into_iter().next() {
            self.conn.execute(
                "UPDATE conversations SET assignee_id = ?1, team_id = COALESCE(team_id, ?2), updated_at = ?3 WHERE id = ?4",
                params![chosen.id, chosen.team_id, now_unix(), conv_id],
            )?;
            self.log_activity(
                Some(conv_id),
                "AutoAssign",
                "conversation.assigned",
                &format!(
                    "Assigned to {} (load {}/{})",
                    chosen.name,
                    chosen.active_conversations + 1,
                    chosen.max_capacity
                ),
            )?;
            Ok(Some(chosen))
        } else {
            self.log_activity(
                Some(conv_id),
                "AutoAssign",
                "conversation.unassigned",
                "No Online agent with remaining capacity available",
            )?;
            Ok(None)
        }
    }

    pub fn upsert_contact(&self, name: &str, email: &str, phone: &str) -> Result<i64> {
        if !email.trim().is_empty() {
            if let Some(existing) = self
                .conn
                .query_row(
                    "SELECT id FROM contacts WHERE lower(email) = lower(?1) LIMIT 1",
                    params![email.trim()],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            {
                return Ok(existing);
            }
        }
        self.conn.execute(
            "INSERT INTO contacts (name, email, phone, custom_attributes) VALUES (?1, ?2, ?3, '{}')",
            params![name.trim(), email.trim(), phone.trim()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Create a new conversation (e.g., from Live Chat widget, Email, WhatsApp, or API),
    /// persist initial message, and run capacity-aware Auto-Assignment.
    pub fn create_conversation(
        &self,
        subject: &str,
        channel: ChannelKind,
        priority: Priority,
        contact_name: &str,
        contact_email: &str,
        contact_phone: &str,
        initial_body: &str,
        tags: &[String],
    ) -> Result<Conversation> {
        let now = now_unix();
        let visitor_token = generate_visitor_token();
        let tx = self.conn.unchecked_transaction()?;
        let contact_id = self.upsert_contact(contact_name, contact_email, contact_phone)?;
        let tags_json = serde_json::to_string(tags).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO conversations (subject, channel, status, priority, contact_id, team_id, tags, created_at, updated_at, sla_clock_start, visitor_token)
             VALUES (?1,?2,'open',?3,?4,1,?5,?6,?6,?6,?7)",
            params![
                subject.trim(),
                channel.as_str(),
                priority.as_str(),
                contact_id,
                tags_json,
                now,
                visitor_token
            ],
        )?;
        let conv_id = self.conn.last_insert_rowid();
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,'customer',?2,?3,?4)",
            params![conv_id, contact_name.trim(), initial_body.trim(), now],
        )?;
        self.log_activity(
            Some(conv_id),
            contact_name.trim(),
            "conversation.created",
            &format!("Channel={} Priority={}", channel.as_str(), priority.as_str()),
        )?;
        let _ = self.auto_assign_inner(conv_id, Some(1))?;
        tx.commit()?;
        self.get_conversation(conv_id)?
            .ok_or_else(|| anyhow::anyhow!("created conversation {conv_id} not found"))
    }

    pub fn add_message(
        &self,
        conv_id: i64,
        kind: MessageKind,
        author_name: &str,
        body: &str,
    ) -> Result<Message> {
        let now = now_unix();
        self.conn.execute(
            "INSERT INTO messages (conversation_id, kind, author_name, body, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![conv_id, kind.as_str(), author_name, body, now],
        )?;
        let msg_id = self.conn.last_insert_rowid();

        match kind {
            MessageKind::AgentPublic => {
                self.conn.execute(
                    "UPDATE conversations
                     SET updated_at = ?1,
                         first_response_at = COALESCE(first_response_at, ?1)
                     WHERE id = ?2",
                    params![now, conv_id],
                )?;
            }
            MessageKind::Customer => {
                // Reopen snoozed/pending conversations when customer replies
                self.conn.execute(
                    "UPDATE conversations
                     SET updated_at = ?1,
                         status = CASE WHEN status IN ('snoozed','pending') THEN 'open' ELSE status END,
                         snoozed_until = NULL
                     WHERE id = ?2",
                    params![now, conv_id],
                )?;
            }
            MessageKind::AiAssistant => {
                self.conn.execute(
                    "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
                    params![now, conv_id],
                )?;
            }
            MessageKind::PrivateNote | MessageKind::SystemEvent => {
                self.conn.execute(
                    "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
                    params![now, conv_id],
                )?;
            }
        }

        self.log_activity(
            Some(conv_id),
            author_name,
            "message.created",
            &format!("kind={}", kind.as_str()),
        )?;

        Ok(Message {
            id: msg_id,
            conversation_id: conv_id,
            kind,
            author_name: author_name.into(),
            body: body.into(),
            created_at: now,
        })
    }

    /// When an AI assistant hands off to a human agent, reset the next-response SLA clock (LibreDesk #763).
    pub fn handoff_from_ai_to_human(&self, conv_id: i64) -> Result<Option<Agent>> {
        let now = now_unix();
        self.conn.execute(
            "UPDATE conversations SET sla_clock_start = ?1, first_response_at = NULL, status = 'open', updated_at = ?1 WHERE id = ?2",
            params![now, conv_id],
        )?;
        self.add_message(
            conv_id,
            MessageKind::SystemEvent,
            "AI Assistant",
            "Handed off to human support — SLA first-response clock started.",
        )?;
        self.auto_assign_conversation(conv_id, Some(1))
    }

    pub fn set_status(&self, conv_id: i64, status: ConversationStatus, actor: &str) -> Result<()> {
        let now = now_unix();
        let resolved_at = if status == ConversationStatus::Resolved {
            Some(now)
        } else {
            None
        };
        let snoozed_until = if status == ConversationStatus::Snoozed {
            Some(now + 4 * 3600)
        } else {
            None
        };
        self.conn.execute(
            "UPDATE conversations
             SET status = ?1,
                 updated_at = ?2,
                 resolved_at = ?3,
                 snoozed_until = ?4
             WHERE id = ?5",
            params![status.as_str(), now, resolved_at, snoozed_until, conv_id],
        )?;
        self.log_activity(
            Some(conv_id),
            actor,
            "conversation.status_changed",
            &format!("status={}", status.as_str()),
        )?;
        Ok(())
    }

    pub fn add_tags(&self, conv_id: i64, new_tags: &[String]) -> Result<Vec<String>> {
        let raw: String = self
            .conn
            .query_row(
                "SELECT tags FROM conversations WHERE id = ?1",
                params![conv_id],
                |r| r.get(0),
            )
            .unwrap_or_else(|_| "[]".into());
        let mut tags: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
        for t in new_tags {
            let clean = t.trim().to_string();
            if !clean.is_empty() && !tags.iter().any(|x| x.eq_ignore_ascii_case(&clean)) {
                tags.push(clean);
            }
        }
        let encoded = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "UPDATE conversations SET tags = ?1, updated_at = ?2 WHERE id = ?3",
            params![encoded, now_unix(), conv_id],
        )?;
        Ok(tags)
    }

    pub fn record_csat(&self, conv_id: i64, score: i64, comment: &str) -> Result<bool> {
        let clamped = score.clamp(1, 5);
        let updated = self.conn.execute(
            "UPDATE conversations SET csat_score = ?1, csat_comment = ?2, updated_at = ?3 WHERE id = ?4",
            params![clamped, comment.trim(), now_unix(), conv_id],
        )?;
        if updated == 0 {
            return Ok(false);
        }
        self.log_activity(
            Some(conv_id),
            "Customer",
            "csat.submitted",
            &format!("rating={clamped}/5"),
        )?;
        Ok(true)
    }

    pub fn list_macros(&self) -> Result<Vec<MacroRule>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, reply_template, add_tags, set_status, assign_team_id FROM macros ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let tags_s: String = r.get(3)?;
            let status_s: Option<String> = r.get(4)?;
            Ok(MacroRule {
                id: r.get(0)?,
                name: r.get(1)?,
                reply_template: r.get(2)?,
                add_tags: serde_json::from_str(&tags_s).unwrap_or_default(),
                set_status: status_s.as_deref().map(ConversationStatus::from_str_lossy),
                assign_team_id: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Execute a macro atomically: interpolate reply, add tags, update status & team.
    pub fn apply_macro(&self, conv_id: i64, macro_id: i64, actor: &str) -> Result<String> {
        let tx = self.conn.unchecked_transaction()?;
        let conv = self
            .get_conversation(conv_id)?
            .ok_or_else(|| anyhow::anyhow!("conversation #{conv_id} not found"))?;
        let macros = self.list_macros()?;
        let rule = macros
            .into_iter()
            .find(|m| m.id == macro_id)
            .ok_or_else(|| anyhow::anyhow!("macro #{macro_id} not found"))?;

        let rendered = rule
            .reply_template
            .replace("{{contact.name}}", &conv.contact_name)
            .replace("{{conversation.id}}", &conv.id.to_string());

        if !rendered.trim().is_empty() {
            self.add_message(conv_id, MessageKind::AgentPublic, actor, &rendered)?;
        }
        if !rule.add_tags.is_empty() {
            self.add_tags(conv_id, &rule.add_tags)?;
        }
        if let Some(team_id) = rule.assign_team_id {
            self.conn.execute(
                "UPDATE conversations SET team_id = ?1, updated_at = ?2 WHERE id = ?3",
                params![team_id, now_unix(), conv_id],
            )?;
        }
        if let Some(status) = rule.set_status {
            self.set_status(conv_id, status, actor)?;
        }
        self.log_activity(
            Some(conv_id),
            actor,
            "macro.applied",
            &format!("Applied macro '{}'", rule.name),
        )?;
        tx.commit()?;
        Ok(rule.name)
    }

    pub fn list_messages(&self, conv_id: i64) -> Result<Vec<Message>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, conversation_id, kind, author_name, body, created_at
             FROM messages WHERE conversation_id = ?1 ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![conv_id], |r| {
            let kind_s: String = r.get(2)?;
            Ok(Message {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                kind: MessageKind::from_str_lossy(&kind_s),
                author_name: r.get(3)?,
                body: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_conversation(&self, conv_id: i64) -> Result<Option<Conversation>> {
        let now = now_unix();
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.subject, c.channel, c.status, c.priority,
                    c.contact_id, ct.name, ct.email, ct.phone,
                    c.team_id, t.name, c.assignee_id, a.name,
                    c.tags, c.custom_attributes, c.snoozed_until,
                    c.created_at, c.updated_at, c.first_response_at, c.resolved_at,
                    c.sla_clock_start, c.csat_score, c.csat_comment,
                    COALESCE((SELECT m.body FROM messages m WHERE m.conversation_id = c.id ORDER BY m.created_at DESC, m.id DESC LIMIT 1), '')
             FROM conversations c
             JOIN contacts ct ON ct.id = c.contact_id
             LEFT JOIN teams t ON t.id = c.team_id
             LEFT JOIN agents a ON a.id = c.assignee_id
             WHERE c.id = ?1
             LIMIT 1",
        )?;
        stmt.query_row(params![conv_id], |r| {
            let channel_s: String = r.get(2)?;
            let status_s: String = r.get(3)?;
            let priority_s: String = r.get(4)?;
            let tags_s: String = r.get(13)?;
            let attrs_s: String = r.get(14)?;
            let first_response_at: Option<i64> = r.get(18)?;
            let resolved_at: Option<i64> = r.get(19)?;
            let sla_clock_start: i64 = r.get(20)?;
            let status = ConversationStatus::from_str_lossy(&status_s);
            let priority = Priority::from_str_lossy(&priority_s);
            let (sla_state, sla_remaining_mins) = evaluate_sla(
                priority, status, sla_clock_start, first_response_at, resolved_at, now,
            );
            Ok(Conversation {
                id: r.get(0)?,
                subject: r.get(1)?,
                channel: ChannelKind::from_str_lossy(&channel_s),
                status,
                priority,
                contact_id: r.get(5)?,
                contact_name: r.get(6)?,
                contact_email: r.get(7)?,
                contact_phone: r.get(8)?,
                team_id: r.get(9)?,
                team_name: r.get(10)?,
                assignee_id: r.get(11)?,
                assignee_name: r.get(12)?,
                tags: serde_json::from_str(&tags_s).unwrap_or_default(),
                custom_attributes: serde_json::from_str::<BTreeMap<String, String>>(&attrs_s).unwrap_or_default(),
                snoozed_until: r.get(15)?,
                created_at: r.get(16)?,
                updated_at: r.get(17)?,
                first_response_at,
                resolved_at,
                sla_clock_start,
                sla_state,
                sla_remaining_mins,
                csat_score: r.get(21)?,
                csat_comment: r.get(22)?,
                last_message_preview: r.get(23)?,
            })
        })
        .optional()
        .map_err(Into::into)
    }

    #[cfg(test)]
    pub fn enable_test_webhook(&self, url: &str, secret: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE webhooks SET url = ?1, secret = ?2, enabled = 1 WHERE id = 1",
            params![url, secret],
        )?;
        Ok(())
    }

    pub fn list_conversations(&self, filter: InboxFilter, query: &str) -> Result<Vec<Conversation>> {
        let now = now_unix();
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.subject, c.channel, c.status, c.priority,
                    c.contact_id, ct.name, ct.email, ct.phone,
                    c.team_id, t.name, c.assignee_id, a.name,
                    c.tags, c.custom_attributes, c.snoozed_until,
                    c.created_at, c.updated_at, c.first_response_at, c.resolved_at,
                    c.sla_clock_start, c.csat_score, c.csat_comment,
                    COALESCE((SELECT m.body FROM messages m WHERE m.conversation_id = c.id ORDER BY m.created_at DESC, m.id DESC LIMIT 1), '')
             FROM conversations c
             JOIN contacts ct ON ct.id = c.contact_id
             LEFT JOIN teams t ON t.id = c.team_id
             LEFT JOIN agents a ON a.id = c.assignee_id
             ORDER BY c.updated_at DESC, c.id DESC",
        )?;

        let rows = stmt.query_map([], |r| {
            let channel_s: String = r.get(2)?;
            let status_s: String = r.get(3)?;
            let priority_s: String = r.get(4)?;
            let tags_s: String = r.get(13)?;
            let attrs_s: String = r.get(14)?;
            let first_response_at: Option<i64> = r.get(18)?;
            let resolved_at: Option<i64> = r.get(19)?;
            let sla_clock_start: i64 = r.get(20)?;

            let status = ConversationStatus::from_str_lossy(&status_s);
            let priority = Priority::from_str_lossy(&priority_s);
            let (sla_state, sla_remaining_mins) = evaluate_sla(
                priority,
                status,
                sla_clock_start,
                first_response_at,
                resolved_at,
                now,
            );

            Ok(Conversation {
                id: r.get(0)?,
                subject: r.get(1)?,
                channel: ChannelKind::from_str_lossy(&channel_s),
                status,
                priority,
                contact_id: r.get(5)?,
                contact_name: r.get(6)?,
                contact_email: r.get(7)?,
                contact_phone: r.get(8)?,
                team_id: r.get(9)?,
                team_name: r.get(10)?,
                assignee_id: r.get(11)?,
                assignee_name: r.get(12)?,
                tags: serde_json::from_str(&tags_s).unwrap_or_default(),
                custom_attributes: serde_json::from_str::<BTreeMap<String, String>>(&attrs_s)
                    .unwrap_or_default(),
                snoozed_until: r.get(15)?,
                created_at: r.get(16)?,
                updated_at: r.get(17)?,
                first_response_at,
                resolved_at,
                sla_clock_start,
                sla_state,
                sla_remaining_mins,
                csat_score: r.get(21)?,
                csat_comment: r.get(22)?,
                last_message_preview: r.get(23)?,
            })
        })?;

        let q = query.trim().to_ascii_lowercase();
        let mut out = Vec::new();
        for row in rows {
            let conv = row?;
            let passes_filter = match filter {
                InboxFilter::All => true,
                InboxFilter::Open => conv.status == ConversationStatus::Open,
                InboxFilter::Pending => conv.status == ConversationStatus::Pending,
                InboxFilter::Snoozed => conv.status == ConversationStatus::Snoozed,
                InboxFilter::Resolved => conv.status == ConversationStatus::Resolved,
                InboxFilter::SlaAlert => {
                    matches!(conv.sla_state, SlaState::Breached | SlaState::AtRisk)
                }
            };
            if !passes_filter {
                continue;
            }
            if !q.is_empty() {
                let hay = format!(
                    "{} {} {} {} {} {}",
                    conv.subject,
                    conv.contact_name,
                    conv.contact_email,
                    conv.contact_phone,
                    conv.tags.join(" "),
                    conv.last_message_preview
                )
                .to_ascii_lowercase();
                if !hay.contains(&q) {
                    continue;
                }
            }
            out.push(conv);
        }
        Ok(out)
    }

    pub fn list_kb_articles(&self) -> Result<Vec<KbArticle>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, title, category, locale, body, published, views FROM kb_articles ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let pub_int: i64 = r.get(6)?;
            Ok(KbArticle {
                id: r.get(0)?,
                slug: r.get(1)?,
                title: r.get(2)?,
                category: r.get(3)?,
                locale: r.get(4)?,
                body: r.get(5)?,
                published: pub_int != 0,
                views: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Token-scored Help Center Knowledge Base search (used by /help, /api/v1/kb/search, and AI RAG).
    pub fn search_kb(&self, query: &str, limit: usize) -> Result<Vec<(KbArticle, usize)>> {
        let articles = self.list_kb_articles()?;
        let terms: Vec<String> = query
            .to_ascii_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
            .filter(|t| t.len() >= 2)
            .map(str::to_string)
            .collect();

        if terms.is_empty() {
            return Ok(articles
                .into_iter()
                .filter(|a| a.published)
                .take(limit)
                .map(|a| (a, 1))
                .collect());
        }

        let mut scored: Vec<(KbArticle, usize)> = articles
            .into_iter()
            .filter(|a| a.published)
            .filter_map(|a| {
                let title_l = a.title.to_ascii_lowercase();
                let cat_l = a.category.to_ascii_lowercase();
                let body_l = a.body.to_ascii_lowercase();
                let mut score = 0usize;
                for t in &terms {
                    if title_l.contains(t) {
                        score += 5;
                    }
                    if cat_l.contains(t) {
                        score += 3;
                    }
                    if body_l.contains(t) {
                        score += 2;
                    }
                }
                if score > 0 { Some((a, score)) } else { None }
            })
            .collect();

        scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));
        scored.truncate(limit);
        Ok(scored)
    }

    pub fn list_webhooks(&self) -> Result<Vec<WebhookConfig>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, url, secret, events, enabled FROM webhooks ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let events_s: String = r.get(4)?;
            let enabled_i: i64 = r.get(5)?;
            Ok(WebhookConfig {
                id: r.get(0)?,
                name: r.get(1)?,
                url: r.get(2)?,
                secret: r.get(3)?,
                events: serde_json::from_str(&events_s).unwrap_or_default(),
                enabled: enabled_i != 0,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn record_webhook_delivery(
        &self,
        delivery_id: &str,
        webhook_id: i64,
        event_type: &str,
        status_code: i64,
        attempts: i64,
        outcome: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO webhook_deliveries (delivery_id, webhook_id, event_type, status_code, attempts, outcome, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                delivery_id,
                webhook_id,
                event_type,
                status_code,
                attempts,
                outcome,
                now_unix()
            ],
        )?;
        Ok(())
    }

    pub fn list_webhook_deliveries(&self, limit: usize) -> Result<Vec<WebhookDelivery>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, delivery_id, webhook_id, event_type, status_code, attempts, outcome, created_at
             FROM webhook_deliveries ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(WebhookDelivery {
                id: r.get(0)?,
                delivery_id: r.get(1)?,
                webhook_id: r.get(2)?,
                event_type: r.get(3)?,
                status_code: r.get(4)?,
                attempts: r.get(5)?,
                outcome: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_activity_logs(&self, limit: usize) -> Result<Vec<ActivityLogEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, conversation_id, actor, action, detail, created_at
             FROM activity_logs ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(ActivityLogEntry {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                actor: r.get(2)?,
                action: r.get(3)?,
                detail: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn compute_analytics(&self) -> Result<DeskAnalytics> {
        let convs = self.list_conversations(InboxFilter::All, "")?;
        let agents = self.list_agents()?;
        let kb_count = self.list_kb_articles()?.len() as i64;
        let deliveries: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM webhook_deliveries", [], |r| r.get(0))
            .unwrap_or(0);

        let mut open_count = 0;
        let mut pending_count = 0;
        let mut snoozed_count = 0;
        let mut resolved_count = 0;
        let mut sla_breached_count = 0;
        let mut sla_at_risk_count = 0;
        let mut frt_sum = 0.0f64;
        let mut frt_n = 0usize;
        let mut csat_sum = 0.0f64;
        let mut csat_count = 0i64;

        for c in &convs {
            match c.status {
                ConversationStatus::Open => open_count += 1,
                ConversationStatus::Pending => pending_count += 1,
                ConversationStatus::Snoozed => snoozed_count += 1,
                ConversationStatus::Resolved => resolved_count += 1,
            }
            match c.sla_state {
                SlaState::Breached => sla_breached_count += 1,
                SlaState::AtRisk => sla_at_risk_count += 1,
                _ => {}
            }
            if let Some(frt) = c.first_response_at {
                frt_sum += ((frt - c.sla_clock_start).max(0) as f64) / 60.0;
                frt_n += 1;
            }
            if let Some(score) = c.csat_score {
                csat_sum += score as f64;
                csat_count += 1;
            }
        }

        let total = convs.len() as i64;
        let sla_compliance_pct = if total > 0 {
            (((total - sla_breached_count) as f64) / (total as f64)) * 100.0
        } else {
            100.0
        };
        let avg_first_response_mins = if frt_n > 0 {
            frt_sum / (frt_n as f64)
        } else {
            0.0
        };
        let csat_avg = if csat_count > 0 {
            csat_sum / (csat_count as f64)
        } else {
            0.0
        };

        let agent_loads = agents
            .into_iter()
            .map(|a| AgentLoadSummary {
                agent_id: a.id,
                name: a.name,
                status: a.status,
                active_count: a.active_conversations,
                max_capacity: a.max_capacity,
            })
            .collect();

        Ok(DeskAnalytics {
            total_conversations: total,
            open_count,
            pending_count,
            snoozed_count,
            resolved_count,
            sla_breached_count,
            sla_at_risk_count,
            sla_compliance_pct,
            avg_first_response_mins,
            csat_avg,
            csat_count,
            kb_article_count: kb_count,
            webhook_deliveries: deliveries,
            agent_loads,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_assign_skips_away_and_offline_agents() {
        let store = DeskStore::open_in_memory().expect("in-memory store");
        let conv = store
            .create_conversation(
                "Need invoice PDF",
                ChannelKind::LiveChat,
                Priority::Medium,
                "Test User",
                "test@example.com",
                "",
                "Please send my March invoice.",
                &["billing".into()],
            )
            .expect("create conversation");

        let assigned = conv.assignee_name.as_deref().unwrap_or("");
        assert!(
            assigned == "Lin Wei" || assigned == "Sora Takahashi",
            "expected online agent, got {assigned}"
        );
        assert_ne!(assigned, "Kenji Sato");
        assert_ne!(assigned, "Alex Rivera");
    }

    #[test]
    fn macro_execution_updates_reply_tags_and_status() {
        let store = DeskStore::open_in_memory().expect("in-memory store");
        let applied = store
            .apply_macro(2, 2, "Lin Wei")
            .expect("apply webhook macro");
        assert_eq!(applied, "Webhook Idempotency Guide");
        let conv = store.get_conversation(2).expect("get conv").expect("exists");
        assert_eq!(conv.status, ConversationStatus::Resolved);
        assert!(conv.tags.iter().any(|t| t == "resolved-by-macro"));
        let msgs = store.list_messages(2).expect("messages");
        assert!(msgs.last().is_some_and(|m| m.body.contains("X-NexaDesk-Delivery-Id")));
    }

    #[test]
    fn kb_search_and_csat_analytics_work() {
        let store = DeskStore::open_in_memory().expect("in-memory store");
        let hits = store.search_kb("oidc login email_verified", 3).expect("kb search");
        assert!(!hits.is_empty());
        assert_eq!(hits[0].0.slug, "oidc-email-verification");

        store.record_csat(1, 5, "Solved quickly").expect("csat");
        let stats = store.compute_analytics().expect("analytics");
        assert_eq!(stats.csat_count, 2);
        assert!((stats.csat_avg - 5.0).abs() < 0.01);
    }

    #[test]
    fn ai_handoff_restarts_sla_clock() {
        let store = DeskStore::open_in_memory().expect("in-memory store");
        let assigned = store.handoff_from_ai_to_human(2).expect("handoff");
        assert!(assigned.is_some());
        let conv = store.get_conversation(2).expect("get").expect("exists");
        assert_eq!(conv.sla_state, SlaState::OnTrack);
    }
}
