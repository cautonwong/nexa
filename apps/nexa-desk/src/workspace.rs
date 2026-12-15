//! GPUI `LiveShellData` workspace state & interactive action controller for Nexa Desk.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use nexa_sdk::core::InspectorCardData;
use nexa_sdk::gpui_host::{
    IconRegistry, LiveActionSpec, LiveChartPoint, LiveDataRow, LiveShellData, SelectionTarget,
    StatusBarJobCapsule, build_contextual_inspector,
};
use serde_json::json;

use crate::copilot::{
    AiConfig, CopilotOutput, curated_fallback_models, draft_reply,
    fetch_available_models, load_api_key, save_api_key, summarize_conversation,
};
use crate::models::{
    ConversationStatus, InboxFilter, MessageKind, SlaState,
};
use crate::store::DeskStore;

pub struct DeskWorkspace {
    pub db_path: PathBuf,
    pub vault_path: PathBuf,
    pub store: DeskStore,
    pub ai_config: AiConfig,
    pub api_key: Option<String>,
    pub keyring_backend: String,
    pub active_filter: InboxFilter,
    pub search_query: String,
    pub selected_conv_id: Option<i64>,
    pub selected_macro_idx: usize,
    pub last_copilot: Option<CopilotOutput>,
    pub widget_url: String,
    pub icon_registry: IconRegistry,
    pub status_note: String,
    pub pending_webhooks: Vec<(&'static str, serde_json::Value)>,
}

impl DeskWorkspace {
    pub fn open(
        db_path: PathBuf,
        vault_path: PathBuf,
        ai_config: AiConfig,
        widget_url: String,
    ) -> Result<Self> {
        let store = DeskStore::open(&db_path)?;
        let (api_key, keyring_backend) = load_api_key(&vault_path);
        let first_id = store
            .list_conversations(InboxFilter::All, "")?
            .first()
            .map(|c| c.id);

        Ok(Self {
            db_path,
            vault_path,
            store,
            ai_config,
            api_key,
            keyring_backend,
            active_filter: InboxFilter::All,
            search_query: String::new(),
            selected_conv_id: first_id,
            selected_macro_idx: 0,
            last_copilot: None,
            widget_url,
            icon_registry: IconRegistry::with_builtin_icons(),
            status_note: "Nexa Desk ready — Shared Inbox + Embedded Live Chat + SLA + Copilot".into(),
            pending_webhooks: Vec::new(),
        })
    }

    pub fn take_pending_webhooks(&mut self) -> Vec<(&'static str, serde_json::Value)> {
        std::mem::take(&mut self.pending_webhooks)
    }

    pub fn set_api_key(&mut self, key: &str) -> Result<String> {
        let backend = save_api_key(&self.vault_path, key)?;
        self.api_key = Some(key.trim().to_string());
        self.keyring_backend = backend.clone();
        self.ai_config.enabled = true;
        Ok(format!("API key stored via {backend}"))
    }

    pub fn refresh_models(&mut self) -> String {
        match fetch_available_models(&self.ai_config, self.api_key.as_deref()) {
            Ok(models) => {
                if !models.iter().any(|m| m == &self.ai_config.model) {
                    if let Some(first) = models.first() {
                        self.ai_config.model = first.clone();
                    }
                }
                let n = models.len();
                self.ai_config.available_models = models;
                self.status_note = format!(
                    "Loaded {n} models from {} ({})",
                    self.ai_config.provider.display_name(),
                    self.ai_config.model
                );
                self.status_note.clone()
            }
            Err(e) => {
                self.ai_config.available_models = curated_fallback_models(self.ai_config.provider);
                self.status_note = format!("Using curated fallback models ({e})");
                self.status_note.clone()
            }
        }
    }

    pub fn cycle_model(&mut self) -> String {
        if self.ai_config.available_models.is_empty() {
            self.ai_config.available_models = curated_fallback_models(self.ai_config.provider);
        }
        let pos = self
            .ai_config
            .available_models
            .iter()
            .position(|m| m == &self.ai_config.model)
            .unwrap_or(0);
        let next = (pos + 1) % self.ai_config.available_models.len();
        if let Some(m) = self.ai_config.available_models.get(next).cloned() {
            self.ai_config.model = m;
        }
        self.status_note = format!("Switched Copilot model to {}", self.ai_config.model);
        self.status_note.clone()
    }

    pub fn active_conversation_id(&mut self) -> Result<i64> {
        if let Some(id) = self.selected_conv_id {
            if self.store.get_conversation(id)?.is_some() {
                return Ok(id);
            }
        }
        let convs = self.store.list_conversations(self.active_filter, &self.search_query)?;
        if let Some(first) = convs.first() {
            self.selected_conv_id = Some(first.id);
            return Ok(first.id);
        }
        let all = self.store.list_conversations(InboxFilter::All, "")?;
        let fallback = all
            .first()
            .map(|c| c.id)
            .ok_or_else(|| anyhow!("no conversations in inbox"))?;
        self.selected_conv_id = Some(fallback);
        Ok(fallback)
    }

    pub fn select_next_conversation(&mut self) -> Result<String> {
        let convs = self.store.list_conversations(self.active_filter, &self.search_query)?;
        if convs.is_empty() {
            return Ok("Inbox empty under current filter".into());
        }
        let cur_idx = self
            .selected_conv_id
            .and_then(|id| convs.iter().position(|c| c.id == id))
            .unwrap_or(0);
        let next = &convs[(cur_idx + 1) % convs.len()];
        self.selected_conv_id = Some(next.id);
        self.last_copilot = None;
        self.status_note = format!("Selected Ticket #{}: {}", next.id, next.subject);
        Ok(self.status_note.clone())
    }

    pub fn send_reply(&mut self, text: &str, private_note: bool) -> Result<String> {
        let cid = self.active_conversation_id()?;
        let body = if text.trim().is_empty() {
            self.last_copilot
                .as_ref()
                .map(|c| c.text.clone())
                .unwrap_or_else(|| "Thanks for reaching out — we are looking into this right now.".into())
        } else {
            text.trim().to_string()
        };
        let kind = if private_note {
            MessageKind::PrivateNote
        } else {
            MessageKind::AgentPublic
        };
        let msg = self.store.add_message(cid, kind, "Lin Wei", &body)?;
        if !private_note {
            self.pending_webhooks.push((
                "message.created",
                json!({"conversation_id": cid, "message": msg}),
            ));
        }
        self.status_note = if private_note {
            format!("🔒 Added private internal note to Ticket #{cid}")
        } else {
            format!("💬 Sent public reply to Ticket #{cid}")
        };
        Ok(self.status_note.clone())
    }

    pub fn run_copilot_draft(&mut self) -> Result<String> {
        let cid = self.active_conversation_id()?;
        let conv = self
            .store
            .get_conversation(cid)?
            .ok_or_else(|| anyhow!("ticket #{cid} not found"))?;
        let msgs = self.store.list_messages(cid)?;
        let kb_query = format!("{} {}", conv.subject, conv.last_message_preview);
        let kb_hits = self.store.search_kb(&kb_query, 3)?;
        let out = draft_reply(
            &self.ai_config,
            self.api_key.as_deref(),
            &conv,
            &msgs,
            &kb_hits,
        );
        self.status_note = format!(
            "🤖 Copilot draft ready for #{cid} ({} tok, {} KB refs)",
            out.tokens_used,
            out.kb_sources.len()
        );
        self.last_copilot = Some(out);
        Ok(self.status_note.clone())
    }

    pub fn run_copilot_summary(&mut self) -> Result<String> {
        let cid = self.active_conversation_id()?;
        let conv = self
            .store
            .get_conversation(cid)?
            .ok_or_else(|| anyhow!("ticket #{cid} not found"))?;
        let msgs = self.store.list_messages(cid)?;
        let kb_hits = self.store.search_kb(&conv.subject, 2)?;
        let out = summarize_conversation(
            &self.ai_config,
            self.api_key.as_deref(),
            &conv,
            &msgs,
            &kb_hits,
        );
        self.status_note = format!(
            "📝 Copilot summary ready for #{cid} ({} tok)",
            out.tokens_used
        );
        self.last_copilot = Some(out);
        Ok(self.status_note.clone())
    }

    pub fn apply_next_macro(&mut self) -> Result<String> {
        let cid = self.active_conversation_id()?;
        let macros = self.store.list_macros()?;
        if macros.is_empty() {
            return Ok("No macros configured".into());
        }
        let rule = &macros[self.selected_macro_idx % macros.len()];
        self.selected_macro_idx = (self.selected_macro_idx + 1) % macros.len();
        let name = self.store.apply_macro(cid, rule.id, "Lin Wei")?;
        self.pending_webhooks.push((
            "macro.applied",
            json!({"conversation_id": cid, "macro": name}),
        ));
        self.status_note = format!("⚡ Applied macro '{name}' to Ticket #{cid}");
        Ok(self.status_note.clone())
    }

    pub fn auto_assign_active(&mut self) -> Result<String> {
        let cid = self.active_conversation_id()?;
        let assigned = self.store.auto_assign_conversation(cid, Some(1))?;
        self.status_note = match assigned {
            Some(a) => format!("🎯 Auto-assigned #{cid} to {} ({}/{})", a.name, a.active_conversations + 1, a.max_capacity),
            None => format!("⚠️ No Online agent with free capacity for #{cid}"),
        };
        Ok(self.status_note.clone())
    }

    pub fn update_active_status(&mut self, status: ConversationStatus) -> Result<String> {
        let cid = self.active_conversation_id()?;
        self.store.set_status(cid, status, "Lin Wei")?;
        if status == ConversationStatus::Resolved {
            self.pending_webhooks.push((
                "conversation.resolved",
                json!({"conversation_id": cid}),
            ));
        }
        self.status_note = format!("Ticket #{cid} marked {}", status.badge());
        Ok(self.status_note.clone())
    }

    pub fn record_demo_csat(&mut self, score: i64) -> Result<String> {
        let cid = self.active_conversation_id()?;
        let _ = self
            .store
            .record_csat(cid, score, "Rated via Nexa Desk")?;
        self.pending_webhooks.push((
            "csat.submitted",
            json!({"conversation_id": cid, "score": score}),
        ));
        self.status_note = format!("⭐ Recorded CSAT {score}/5 for Ticket #{cid}");
        Ok(self.status_note.clone())
    }

    pub fn build_live_shell_data(&mut self) -> LiveShellData {
        let convs = self
            .store
            .list_conversations(self.active_filter, &self.search_query)
            .unwrap_or_default();
        let stats = self.store.compute_analytics().ok();
        let active_id = self
            .selected_conv_id
            .filter(|id| convs.iter().any(|c| c.id == *id))
            .or_else(|| convs.first().map(|c| c.id));
        self.selected_conv_id = active_id;

        let selected_row = active_id.and_then(|id| convs.iter().position(|c| c.id == id));

        let rows: Vec<LiveDataRow> = convs
            .iter()
            .map(|c| {
                let assignee = c.assignee_name.as_deref().unwrap_or("Unassigned");
                let tags = if c.tags.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", c.tags.join(", "))
                };
                LiveDataRow {
                    key: format!("#{} {}", c.id, c.channel.badge()),
                    label: c.subject.clone(),
                    value: format!(
                        "{} · {} ({}m) · {} · @{}{}",
                        c.status.badge(),
                        c.sla_state.badge(),
                        c.sla_remaining_mins,
                        c.contact_name,
                        assignee,
                        tags
                    ),
                    tag: Some(c.sla_state.badge().to_string()),
                    highlight: matches!(c.sla_state, SlaState::Breached | SlaState::AtRisk),
                }
            })
            .collect();

        let mut cards = Vec::new();
        if let Some(cid) = active_id {
            if let Ok(Some(conv)) = self.store.get_conversation(cid) {
                let msgs = self.store.list_messages(cid).unwrap_or_default();
                let mut thread_entries: Vec<(String, String)> = msgs
                    .iter()
                    .rev()
                    .take(6)
                    .rev()
                    .map(|m| {
                        let prefix = match m.kind {
                            MessageKind::Customer => "👤",
                            MessageKind::AgentPublic => "🎧",
                            MessageKind::PrivateNote => "🔒 NOTE",
                            MessageKind::AiAssistant => "🤖 AI",
                            MessageKind::SystemEvent => "⚙️ SYS",
                        };
                        (
                            format!("{prefix} {}", m.author_name),
                            m.body.chars().take(180).collect(),
                        )
                    })
                    .collect();
                if let Some(ref cop) = self.last_copilot {
                    thread_entries.push((
                        format!(
                            "✨ Copilot ({} · {})",
                            cop.mode,
                            if cop.ai_used { "AI" } else { "Local KB" }
                        ),
                        cop.text.chars().take(260).collect(),
                    ));
                }
                cards.push(InspectorCardData {
                    id: format!("ticket-thread-{}", conv.id),
                    title: format!("💬 TICKET #{} THREAD & COPILOT", conv.id),
                    badge: conv.status.badge().into(),
                    priority: 180,
                    rows: thread_entries,
                });

                let mut profile_entries = vec![
                    ("Contact".into(), format!("{} <{}>", conv.contact_name, conv.contact_email)),
                    ("Phone".into(), if conv.contact_phone.is_empty() { "-".into() } else { conv.contact_phone.clone() }),
                    ("Channel / Priority".into(), format!("{} · {:?}", conv.channel.badge(), conv.priority)),
                    ("SLA Status".into(), format!("{} ({} mins remaining)", conv.sla_state.badge(), conv.sla_remaining_mins)),
                    ("Team / Assignee".into(), format!("{} / {}", conv.team_name.as_deref().unwrap_or("-"), conv.assignee_name.as_deref().unwrap_or("Unassigned"))),
                    ("Tags".into(), if conv.tags.is_empty() { "-".into() } else { conv.tags.join(", ") }),
                ];
                if let Some(score) = conv.csat_score {
                    profile_entries.push((
                        "CSAT".into(),
                        format!(
                            "⭐ {score}/5 ({})",
                            conv.csat_comment.as_deref().unwrap_or("")
                        ),
                    ));
                }
                for (k, v) in &conv.custom_attributes {
                    profile_entries.push((format!("Attr.{k}"), v.clone()));
                }
                cards.push(InspectorCardData {
                    id: format!("ticket-profile-{}", conv.id),
                    title: "👤 CONTACT, SLA & ATTRIBUTES".into(),
                    badge: conv.sla_state.badge().into(),
                    priority: 150,
                    rows: profile_entries,
                });
            }
        }

        let kb_hits = self
            .store
            .search_kb(&self.search_query, 3)
            .unwrap_or_default();
        cards.push(InspectorCardData {
            id: "help-center-kb".into(),
            title: "📚 HELP CENTER KB & MACROS".into(),
            badge: "RAG READY".into(),
            priority: 120,
            rows: kb_hits
                .into_iter()
                .map(|(a, _)| (format!("[{}] {}", a.category, a.title), a.body.chars().take(120).collect()))
                .collect(),
        });

        let mut chart_points = Vec::new();
        let (sla_pct, csat_avg, open_n, breached_n) = if let Some(ref s) = stats {
            for load in &s.agent_loads {
                chart_points.push(LiveChartPoint {
                    label: format!("{} ({})", load.name, load.status.as_str()),
                    value: load.active_count as f64,
                });
            }
            (
                s.sla_compliance_pct,
                s.csat_avg,
                s.open_count,
                s.sla_breached_count,
            )
        } else {
            (100.0, 0.0, 0, 0)
        };

        let logs = self.store.list_activity_logs(10).unwrap_or_default();
        let bottom_log_lines: Vec<String> = logs
            .into_iter()
            .map(|l| {
                let tid = l
                    .conversation_id
                    .map(|id| format!("#{id}"))
                    .unwrap_or_else(|| "global".into());
                format!("[{tid}] {} · {} — {}", l.actor, l.action, l.detail)
            })
            .collect();

        let contextual = build_contextual_inspector(&SelectionTarget::McpTool {
            server_id: "nexa-desk".into(),
            tool_name: active_id
                .map(|id| format!("ticket/#{id}"))
                .unwrap_or_else(|| "inbox".into()),
            policy: self.status_note.clone(),
            cost_microusd: 0,
        });

        let ai_badge = if self.ai_config.enabled {
            format!("🤖 {} · {}", self.ai_config.provider.display_name(), self.ai_config.model)
        } else {
            "⚡ Copilot: Local KB (0-tok)".into()
        };

        LiveShellData {
            header_subtitle: format!(
                "🎧 Nexa Desk · {} Open · {} SLA Breached · CSAT {:.1}★ · Widget {}",
                open_n, breached_n, csat_avg, self.widget_url
            ),
            status_badge: format!("SLA {:.0}% · {ai_badge}", sla_pct),
            tab_titles: vec![
                "📥 Shared Inbox".into(),
                "💬 Live Chat Widget".into(),
                "📚 Help Center KB".into(),
                "📊 CSAT & SLA".into(),
                "🔗 Webhooks & Audit".into(),
            ],
            actions: vec![
                LiveActionSpec {
                    id: "filter_all".into(),
                    label: "📥 全部".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "filter_open".into(),
                    label: "🟢 Open".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "filter_sla".into(),
                    label: "🔴 SLA告警".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "next_ticket".into(),
                    label: "⬇️ 切换工单".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "reply_public".into(),
                    label: "💬 发送回复".into(),
                    primary: true,
                },
                LiveActionSpec {
                    id: "reply_note".into(),
                    label: "🔒 内部备注".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "copilot_draft".into(),
                    label: "🤖 AI起草回复".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "copilot_summary".into(),
                    label: "📝 AI总结工单".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "apply_macro".into(),
                    label: "⚡ 执行宏".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "auto_assign".into(),
                    label: "🎯 自动分配".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "snooze_ticket".into(),
                    label: "😴 Snooze".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "resolve_ticket".into(),
                    label: "✅ 解决工单".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "record_csat".into(),
                    label: "⭐ 记录CSAT 5★".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "open_widget".into(),
                    label: "🌐 打开LiveChat".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "fetch_models".into(),
                    label: "🔄 拉取模型".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "cycle_model".into(),
                    label: format!("🔽 {}", self.ai_config.model),
                    primary: false,
                },
                LiveActionSpec {
                    id: "toggle_ai".into(),
                    label: if self.ai_config.enabled {
                        "🤖 AI: ON".into()
                    } else {
                        "⚡ AI: LOCAL".into()
                    },
                    primary: false,
                },
            ],
            filter_query: self.search_query.clone(),
            chart_title: Some("📊 Agent Capacity & Workload (Auto-Assign skips Away/Offline)".into()),
            chart_badge: Some(format!("CSAT {:.1}★ · SLA {:.0}%", csat_avg, sla_pct)),
            waveform_summary: Some(format!(
                "🎧 {} [{}] · DB: {} · Widget: {}/widget",
                self.status_note,
                self.active_filter.label(),
                self.db_path.display(),
                self.widget_url
            )),
            oscilloscope: None,
            hex_disasm_link: None,
            mail_suite: None,
            chart_points,
            rows,
            selected_row,
            contextual_inspector: Some(contextual),
            active_job: Some(StatusBarJobCapsule {
                job_id: "sla-monitor".into(),
                label: format!("⏱️ SLA Compliance {:.0}% · CSAT {:.1}★", sla_pct, csat_avg),
                progress_ratio: (sla_pct / 100.0).clamp(0.0, 1.0),
                eta_ms: None,
                cancellable: false,
            }),
            undo_action_id: None,
            connection_target: self.widget_url.clone(),
            auto_poll_action_id: None,
            pending_approval_prompt: None,
            inspector_cards: cards,
            bottom_log_lines,
        }
    }
}

fn per_user_data_dir(app_name: &str) -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library/Application Support"))
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(not(any(unix, target_os = "windows")))]
    let base = std::env::temp_dir();

    let dir = base.join(app_name);
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    dir
}

pub fn default_state_paths() -> (PathBuf, PathBuf) {
    let dir = per_user_data_dir("nexa-desk");
    (dir.join("nexa_desk.sqlite"), dir.join("ai_keyring.vault"))
}

pub fn normalize_db_path(custom: Option<&Path>) -> PathBuf {
    match custom {
        Some(p) => p.to_path_buf(),
        None => default_state_paths().0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_reply_works_with_non_matching_filter_text() {
        let dir = std::env::temp_dir();
        let db = dir.join(format!("nexa_desk_reply_flt_{}.sqlite", std::process::id()));
        let vault = dir.join(format!("nexa_desk_reply_flt_{}.vault", std::process::id()));
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(&vault);
        let mut ws = DeskWorkspace::open(
            db.clone(),
            vault.clone(),
            AiConfig::default(),
            "http://127.0.0.1:8787".into(),
        )
        .unwrap();
        ws.selected_conv_id = Some(1);
        ws.search_query = "QA public reply from GUI".into();
        let msg = ws.send_reply("QA public reply from GUI", false).unwrap();
        assert!(msg.contains("Ticket #1"), "unexpected: {msg}");
        let note = ws.send_reply("Internal QA note", true).unwrap();
        assert!(note.contains("Ticket #1"), "unexpected: {note}");
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(&vault);
    }
}
