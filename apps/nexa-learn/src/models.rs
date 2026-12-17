//! Core domain models for Nexa Learn — full clean-room Apache-2.0 replication
//! of LearnHarness (4-stage pedagogical loop, side-chats, persistent knowledge
//! graph, built-in plugins, multi-provider & CLI bridge settings, STT, themes).

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearningPhase {
    Measure,
    Plan,
    Teach,
    Practice,
    Mastered,
}

impl LearningPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Measure => "measure",
            Self::Plan => "plan",
            Self::Teach => "teach",
            Self::Practice => "practice",
            Self::Mastered => "mastered",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Measure => "诊断摸底",
            Self::Plan => "路径规划",
            Self::Teach => "互动精讲",
            Self::Practice => "迁移演练",
            Self::Mastered => "已掌握",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "measure" => Self::Measure,
            "plan" => Self::Plan,
            "teach" => Self::Teach,
            "practice" => Self::Practice,
            "mastered" => Self::Mastered,
            _ => Self::Measure,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Measure => Self::Plan,
            Self::Plan => Self::Teach,
            Self::Teach => Self::Practice,
            Self::Practice | Self::Mastered => Self::Mastered,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    Teaching,
    Practice,
}

impl SessionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Teaching => "teaching",
            Self::Practice => "practice",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Teaching => "教学",
            Self::Practice => "练习",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "practice" => Self::Practice,
            _ => Self::Teaching,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    Active,
    Repairing,
    Verified,
}

impl StepStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Repairing => "repairing",
            Self::Verified => "verified",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Pending => "待学习",
            Self::Active => "进行中",
            Self::Repairing => "概念修复中",
            Self::Verified => "已验证",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "active" => Self::Active,
            "repairing" => Self::Repairing,
            "verified" => Self::Verified,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LearningSession {
    pub id: i64,
    pub title: String,
    pub goal: String,
    pub kind: SessionKind,
    pub phase: LearningPhase,
    pub mastery_pct: u8,
    pub total_tokens: usize,
    pub estimated_cost_usd: f64,
    pub dismissed: bool,
    pub step_count: usize,
    pub verified_steps: usize,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LessonStep {
    pub id: i64,
    pub session_id: i64,
    pub ord: i64,
    pub phase: LearningPhase,
    pub title: String,
    pub prediction_prompt: String,
    pub explanation: String,
    pub check_question: String,
    pub status: StepStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LearningTurn {
    pub id: i64,
    pub session_id: i64,
    pub step_id: Option<i64>,
    pub learner_input: String,
    pub thinking_out_loud: String,
    pub confidence: u8,
    pub ai_feedback: String,
    pub repaired_misconception: bool,
    pub attached_paths: Vec<String>,
    pub tokens_used: usize,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SideQuestion {
    pub id: i64,
    pub session_id: i64,
    pub step_id: Option<i64>,
    pub question: String,
    pub answer: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposition {
    pub id: i64,
    pub claim: String,
    pub domain: String,
    pub confidence: u8,
    pub source_session_id: Option<i64>,
    pub pos_x: Option<f64>,
    pub pos_y: Option<f64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReasoningEdge {
    pub id: i64,
    pub from_id: i64,
    pub to_id: i64,
    pub relation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeGraph {
    pub nodes: Vec<Proposition>,
    pub edges: Vec<ReasoningEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LearnAnalytics {
    pub total_sessions: usize,
    pub teaching_sessions: usize,
    pub practice_sessions: usize,
    pub total_propositions: usize,
    pub total_edges: usize,
    pub total_side_questions: usize,
    pub total_flashcards: usize,
    pub due_flashcards: usize,
    pub total_coding_problems: usize,
    pub solved_coding_problems: usize,
    pub total_drawings: usize,
    pub avg_mastery_pct: u8,
    pub total_tokens: usize,
    pub estimated_cost_usd: f64,
    pub compaction_events: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    LocalZeroToken,
    AnthropicClaude,
    OpenAiCompat,
    GoogleGemini,
    OllamaLocal,
    ClaudeCodeCli,
}

impl AiProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LocalZeroToken => "local_zero_token",
            Self::AnthropicClaude => "anthropic_claude",
            Self::OpenAiCompat => "open_ai_compat",
            Self::GoogleGemini => "google_gemini",
            Self::OllamaLocal => "ollama_local",
            Self::ClaudeCodeCli => "claude_code_cli",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "anthropic_claude" => Self::AnthropicClaude,
            "open_ai_compat" => Self::OpenAiCompat,
            "google_gemini" => Self::GoogleGemini,
            "ollama_local" => Self::OllamaLocal,
            "claude_code_cli" => Self::ClaudeCodeCli,
            _ => Self::LocalZeroToken,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::LocalZeroToken => "本地 0-Token 引擎",
            Self::AnthropicClaude => "Anthropic Claude",
            Self::OpenAiCompat => "OpenAI / 自定义兼容接口",
            Self::GoogleGemini => "Google Gemini API",
            Self::OllamaLocal => "Ollama 本地模型",
            Self::ClaudeCodeCli => "Claude Code CLI 桥接",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfig {
    pub enabled: bool,
    pub provider: AiProviderKind,
    pub base_url: String,
    pub model: String,
    pub cli_binary: String,
    pub custom_headers_json: String,
    pub available_models: Vec<String>,
    pub max_output_tokens: usize,
    pub compaction_threshold_tokens: usize,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: AiProviderKind::LocalZeroToken,
            base_url: "https://api.anthropic.com/v1".into(),
            model: "claude-sonnet-4-20250514".into(),
            cli_binary: "claude".into(),
            custom_headers_json: "{}".into(),
            available_models: curated_models_for(AiProviderKind::AnthropicClaude),
            max_output_tokens: 768,
            compaction_threshold_tokens: 24_000,
        }
    }
}

pub fn curated_models_for(provider: AiProviderKind) -> Vec<String> {
    match provider {
        AiProviderKind::LocalZeroToken => vec!["local-deterministic-v1".into()],
        AiProviderKind::AnthropicClaude => vec![
            "claude-sonnet-4-20250514".into(),
            "claude-3-7-sonnet-20250219".into(),
            "claude-3-5-haiku-20241022".into(),
        ],
        AiProviderKind::OpenAiCompat => vec![
            "gpt-4.1-mini".into(),
            "gpt-4o-mini".into(),
            "deepseek-reasoner".into(),
            "qwen-plus".into(),
        ],
        AiProviderKind::GoogleGemini => vec![
            "gemini-2.5-pro".into(),
            "gemini-2.5-flash".into(),
        ],
        AiProviderKind::OllamaLocal => vec![
            "qwen2.5:7b".into(),
            "deepseek-r1:8b".into(),
            "llama3.2:latest".into(),
        ],
        AiProviderKind::ClaudeCodeCli => vec![
            "claude-code-default".into(),
            "sonnet".into(),
            "opus".into(),
        ],
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderProfile {
    pub id: String,
    pub name: String,
    pub provider: AiProviderKind,
    pub base_url: String,
    pub model: String,
    pub cli_binary: String,
    pub custom_headers_json: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptOverride {
    pub role_key: String,
    pub title: String,
    pub content: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SttConfig {
    pub engine: String,
    pub endpoint_url: String,
    pub model: String,
    pub language: String,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            engine: "web_speech".into(),
            endpoint_url: "http://127.0.0.1:8178/v1/audio/transcriptions".into(),
            model: "whisper-1".into(),
            language: "zh-CN".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeConfig {
    pub active_theme: String,
    pub accent_hex: String,
    pub font_scale: f32,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            active_theme: "obsidian_dark".into(),
            accent_hex: "#38bdf8".into(),
            font_scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphRenderSettings {
    pub layout: String,
    pub show_edge_labels: bool,
    pub show_confidence_rings: bool,
    pub cluster_by_domain: bool,
}

impl Default for GraphRenderSettings {
    fn default() -> Self {
        Self {
            layout: "layered".into(),
            show_edge_labels: true,
            show_confidence_rings: true,
            cluster_by_domain: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub builtin: bool,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Flashcard {
    pub id: i64,
    pub session_id: Option<i64>,
    pub proposition_id: Option<i64>,
    pub front: String,
    pub back: String,
    pub ease_factor: f64,
    pub interval_days: i64,
    pub repetitions: i64,
    pub due_at: i64,
    pub last_rating: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodingProblem {
    pub id: i64,
    pub session_id: Option<i64>,
    pub title: String,
    pub language: String,
    pub prompt: String,
    pub starter_code: String,
    pub expected_tokens: Vec<String>,
    pub last_submission: String,
    pub passed: bool,
    pub feedback: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrawingArtifact {
    pub id: i64,
    pub session_id: i64,
    pub step_id: Option<i64>,
    pub title: String,
    pub svg_data: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionNote {
    pub session_id: i64,
    pub title: String,
    pub markdown: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphSourceFolder {
    pub id: i64,
    pub name: String,
    pub root_path: String,
    pub imported_count: usize,
    pub coverage_pct: u8,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub kind: String,
    pub id: i64,
    pub title: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettingsSnapshot {
    pub ai: AiConfig,
    pub api_key_configured: bool,
    pub vault_backend: String,
    pub providers: Vec<ProviderProfile>,
    pub prompts: Vec<PromptOverride>,
    pub stt: SttConfig,
    pub theme: ThemeConfig,
    pub graph_render: GraphRenderSettings,
    pub plugins: Vec<PluginRecord>,
}
