//! Domain models for Nexa Desk — Open-Source Self-Hosted Customer Support Desk
//! (LibreDesk-inspired native GPUI desktop edition).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    LiveChat,
    Email,
    WhatsApp,
    Api,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LiveChat => "live_chat",
            Self::Email => "email",
            Self::WhatsApp => "whatsapp",
            Self::Api => "api",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "email" | "mail" => Self::Email,
            "whatsapp" | "wa" => Self::WhatsApp,
            "api" | "webhook" => Self::Api,
            _ => Self::LiveChat,
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::LiveChat => "💬 LiveChat",
            Self::Email => "✉️ Email",
            Self::WhatsApp => "📱 WhatsApp",
            Self::Api => "🔌 API",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationStatus {
    Open,
    Pending,
    Snoozed,
    Resolved,
}

impl ConversationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Pending => "pending",
            Self::Snoozed => "snoozed",
            Self::Resolved => "resolved",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "pending" => Self::Pending,
            "snoozed" => Self::Snoozed,
            "resolved" | "closed" => Self::Resolved,
            _ => Self::Open,
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Open => "🟢 Open",
            Self::Pending => "🟡 Pending",
            Self::Snoozed => "😴 Snoozed",
            Self::Resolved => "✅ Resolved",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Low,
    Medium,
    High,
    Urgent,
}

impl Priority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "urgent" | "p0" => Self::Urgent,
            "high" | "p1" => Self::High,
            "low" | "p3" => Self::Low,
            _ => Self::Medium,
        }
    }

    /// First Response Time (FRT) SLA target in minutes.
    pub fn first_response_target_mins(self) -> i64 {
        match self {
            Self::Urgent => 15,
            Self::High => 30,
            Self::Medium => 120,
            Self::Low => 480,
        }
    }

    /// Resolution SLA target in minutes.
    pub fn resolution_target_mins(self) -> i64 {
        match self {
            Self::Urgent => 120,
            Self::High => 240,
            Self::Medium => 1440,
            Self::Low => 2880,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Online,
    Away,
    Offline,
}

impl AgentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Away => "away",
            Self::Offline => "offline",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "online" => Self::Online,
            "away" => Self::Away,
            _ => Self::Offline,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Customer,
    AgentPublic,
    PrivateNote,
    AiAssistant,
    SystemEvent,
}

impl MessageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Customer => "customer",
            Self::AgentPublic => "agent_public",
            Self::PrivateNote => "private_note",
            Self::AiAssistant => "ai_assistant",
            Self::SystemEvent => "system_event",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "agent_public" | "agent" => Self::AgentPublic,
            "private_note" | "note" => Self::PrivateNote,
            "ai_assistant" | "ai" => Self::AiAssistant,
            "system_event" | "system" => Self::SystemEvent,
            _ => Self::Customer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlaState {
    OnTrack,
    AtRisk,
    Breached,
    Met,
}

impl SlaState {
    pub fn badge(self) -> &'static str {
        match self {
            Self::OnTrack => "🟢 ON TRACK",
            Self::AtRisk => "🟠 AT RISK",
            Self::Breached => "🔴 BREACHED",
            Self::Met => "✅ MET",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Team {
    pub id: i64,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub role: String,
    pub team_id: Option<i64>,
    pub status: AgentStatus,
    pub max_capacity: i64,
    pub active_conversations: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub conversation_id: i64,
    pub kind: MessageKind,
    pub author_name: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversation {
    pub id: i64,
    pub subject: String,
    pub channel: ChannelKind,
    pub status: ConversationStatus,
    pub priority: Priority,
    pub contact_id: i64,
    pub contact_name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub team_id: Option<i64>,
    pub team_name: Option<String>,
    pub assignee_id: Option<i64>,
    pub assignee_name: Option<String>,
    pub tags: Vec<String>,
    pub custom_attributes: BTreeMap<String, String>,
    pub snoozed_until: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub first_response_at: Option<i64>,
    pub resolved_at: Option<i64>,
    pub sla_clock_start: i64,
    pub sla_state: SlaState,
    pub sla_remaining_mins: i64,
    pub csat_score: Option<i64>,
    pub csat_comment: Option<String>,
    pub last_message_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacroRule {
    pub id: i64,
    pub name: String,
    pub reply_template: String,
    pub add_tags: Vec<String>,
    pub set_status: Option<ConversationStatus>,
    pub assign_team_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KbArticle {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub category: String,
    pub locale: String,
    pub body: String,
    pub published: bool,
    pub views: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookConfig {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub secret: String,
    pub events: Vec<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookDelivery {
    pub id: i64,
    pub delivery_id: String,
    pub webhook_id: i64,
    pub event_type: String,
    pub status_code: i64,
    pub attempts: i64,
    pub outcome: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityLogEntry {
    pub id: i64,
    pub conversation_id: Option<i64>,
    pub actor: String,
    pub action: String,
    pub detail: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentLoadSummary {
    pub agent_id: i64,
    pub name: String,
    pub status: AgentStatus,
    pub active_count: i64,
    pub max_capacity: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeskAnalytics {
    pub total_conversations: i64,
    pub open_count: i64,
    pub pending_count: i64,
    pub snoozed_count: i64,
    pub resolved_count: i64,
    pub sla_breached_count: i64,
    pub sla_at_risk_count: i64,
    pub sla_compliance_pct: f64,
    pub avg_first_response_mins: f64,
    pub csat_avg: f64,
    pub csat_count: i64,
    pub kb_article_count: i64,
    pub webhook_deliveries: i64,
    pub agent_loads: Vec<AgentLoadSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxFilter {
    All,
    Open,
    Pending,
    Snoozed,
    Resolved,
    SlaAlert,
}

impl InboxFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "📥 All",
            Self::Open => "🟢 Open",
            Self::Pending => "🟡 Pending",
            Self::Snoozed => "😴 Snoozed",
            Self::Resolved => "✅ Resolved",
            Self::SlaAlert => "🔴 SLA Alert",
        }
    }
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Evaluate live SLA state and remaining minutes (negative when breached).
pub fn evaluate_sla(
    priority: Priority,
    status: ConversationStatus,
    sla_clock_start: i64,
    first_response_at: Option<i64>,
    resolved_at: Option<i64>,
    now: i64,
) -> (SlaState, i64) {
    let frt_target = priority.first_response_target_mins();
    let res_target = priority.resolution_target_mins();

    if status == ConversationStatus::Resolved {
        let end = resolved_at.unwrap_or(now);
        let elapsed = (end - sla_clock_start) / 60;
        let frt_ok = first_response_at
            .map(|frt| (frt - sla_clock_start) / 60 <= frt_target)
            .unwrap_or(elapsed <= frt_target);
        if frt_ok && elapsed <= res_target {
            return (SlaState::Met, res_target - elapsed);
        }
        return (SlaState::Breached, res_target - elapsed);
    }

    if status == ConversationStatus::Snoozed {
        let elapsed = (now - sla_clock_start) / 60;
        return (SlaState::OnTrack, (res_target - elapsed).max(0));
    }

    let elapsed_mins = ((now - sla_clock_start) / 60).max(0);
    let (target, remaining) = if first_response_at.is_none() {
        (frt_target, frt_target - elapsed_mins)
    } else {
        (res_target, res_target - elapsed_mins)
    };

    if remaining < 0 {
        (SlaState::Breached, remaining)
    } else if remaining * 4 <= target {
        (SlaState::AtRisk, remaining)
    } else {
        (SlaState::OnTrack, remaining)
    }
}
