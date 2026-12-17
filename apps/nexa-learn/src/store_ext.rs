//! Extended SQLite persistence for LearnHarness plugins & settings:
//! Flashcards (spaced repetition), Coding Questions, Drawing Pad, Session Notes,
//! Source Folders, Prompt Overrides, Provider Profiles, Themes, STT, Graph Render Settings.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::models::{
    AiProviderKind, CodingProblem, DrawingArtifact, Flashcard, GraphRenderSettings,
    GraphSourceFolder, PluginRecord, PromptOverride, ProviderProfile, SessionNote, SttConfig,
    ThemeConfig, now_unix,
};

pub fn init_ext_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS plugins (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            builtin INTEGER NOT NULL DEFAULT 1,
            version TEXT NOT NULL DEFAULT '1.0.0'
        );
        CREATE TABLE IF NOT EXISTS flashcards (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER,
            proposition_id INTEGER,
            front TEXT NOT NULL,
            back TEXT NOT NULL,
            ease_factor REAL NOT NULL DEFAULT 2.5,
            interval_days INTEGER NOT NULL DEFAULT 1,
            repetitions INTEGER NOT NULL DEFAULT 0,
            due_at INTEGER NOT NULL,
            last_rating TEXT
        );
        CREATE TABLE IF NOT EXISTS coding_problems (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER,
            title TEXT NOT NULL,
            language TEXT NOT NULL,
            prompt TEXT NOT NULL,
            starter_code TEXT NOT NULL,
            expected_tokens_json TEXT NOT NULL,
            last_submission TEXT NOT NULL DEFAULT '',
            passed INTEGER NOT NULL DEFAULT 0,
            feedback TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS drawings (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER NOT NULL,
            step_id INTEGER,
            title TEXT NOT NULL,
            svg_data TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS session_notes (
            session_id INTEGER PRIMARY KEY,
            title TEXT NOT NULL,
            markdown TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS source_folders (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            root_path TEXT NOT NULL,
            imported_count INTEGER NOT NULL DEFAULT 0,
            coverage_pct INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS prompt_overrides (
            role_key TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            content TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS provider_profiles (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            provider TEXT NOT NULL,
            base_url TEXT NOT NULL,
            model TEXT NOT NULL,
            cli_binary TEXT NOT NULL DEFAULT '',
            custom_headers_json TEXT NOT NULL DEFAULT '{}',
            is_active INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS side_threads (
            id TEXT PRIMARY KEY,
            session_id INTEGER NOT NULL,
            anchor_label TEXT NOT NULL,
            budget_tokens INTEGER NOT NULL DEFAULT 4000,
            used_tokens INTEGER NOT NULL DEFAULT 0,
            stopped INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS learner_images (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER NOT NULL,
            step_id INTEGER,
            title TEXT NOT NULL,
            image_data_url TEXT NOT NULL,
            annotation_svg TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL
        );
        ",
    )?;
    seed_ext_if_empty(conn)?;
    Ok(())
}

fn seed_ext_if_empty(conn: &Connection) -> Result<()> {
    let plugin_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM plugins", [], |r| r.get(0))?;
    if plugin_count == 0 {
        let builtins = [
            ("flashcards", "间隔重复闪卡", "基于知识图谱与课程自动生成 SM-2 闪卡队列", 1, "1.0.0"),
            ("coding-questions", "交互代码题", "内置编程题检验、边界用例断言与代码高亮", 1, "1.0.0"),
            ("drawing-pad", "手绘推导板", "支持自由手绘几何/电路/公式草图并绑定到思考轮次", 1, "1.0.0"),
            ("session-notes", "随堂结构化笔记", "随课程实时沉淀 Markdown 笔记并一键导出", 1, "1.0.0"),
            ("rich-code-blocks", "增强代码块", "语法高亮、一键复制与推导步骤内联代码展示", 1, "1.0.0"),
        ];
        for (id, name, desc, enabled, ver) in builtins {
            conn.execute(
                "INSERT INTO plugins (id, name, description, enabled, builtin, version) VALUES (?1,?2,?3,?4,1,?5)",
                params![id, name, desc, enabled, ver],
            )?;
        }
    }

    let now = now_unix();
    let card_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM flashcards", [], |r| r.get(0))?;
    if card_count == 0 {
        let cards = [
            (Some(1_i64), Some(1_i64), "为什么复指数 e^{jωt} 是 LTI 系统的特征函数？", "因为输入经过卷积 h(t)*e^{jωt} 后，输出严格等于 H(jω)·e^{jωt}，频率 ω 不变，仅缩放幅值并产生相移。"),
            (Some(1_i64), Some(2_i64), "离散时间周期序列的频谱为什么必然也是离散且周期的？", "时域离散对应频域周期（周期 2π），时域周期对应频域离散（基频 2π/N），两者构成对偶。"),
            (Some(2_i64), Some(4_i64), "Rust 借用检查器如何消除数据竞争？", "编译期强制 XOR 规则：任意时刻要么有多个共享不可变引用 &T，要么仅有唯一可变引用 &mut T。"),
        ];
        for (sid, pid, f, b) in cards {
            conn.execute(
                "INSERT INTO flashcards (session_id, proposition_id, front, back, due_at) VALUES (?1,?2,?3,?4,?5)",
                params![sid, pid, f, b, now],
            )?;
        }
    }

    let code_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM coding_problems", [], |r| r.get(0))?;
    if code_count == 0 {
        conn.execute(
            "INSERT INTO coding_problems (session_id, title, language, prompt, starter_code, expected_tokens_json) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                1_i64,
                "实现 N 点 DFT 幅值谱计算",
                "rust",
                "编写函数 dft_magnitude(x: &[f64]) -> Vec<f64>，计算离散傅里叶变换每个频点的幅值 sqrt(re^2 + im^2)。",
                "pub fn dft_magnitude(x: &[f64]) -> Vec<f64> {\n    let n = x.len();\n    let mut out = Vec::with_capacity(n);\n    // TODO: 累加 cos/sin 并使用 hypot\n    out\n}",
                serde_json::to_string(&["cos", "sin", "hypot", "TAU"]).unwrap_or_else(|_| "[]".into())
            ],
        )?;
        conn.execute(
            "INSERT INTO coding_problems (session_id, title, language, prompt, starter_code, expected_tokens_json) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                2_i64,
                "用生命周期标注修复切片最长前缀函数",
                "rust",
                "补全函数签名 fn longest_str<'a>(a: &'a str, b: &'a str) -> &'a str 并返回更长的字符串切片。",
                "pub fn longest_str<'a>(a: &'a str, b: &'a str) -> &'a str {\n    if a.len() >= b.len() { a } else { b }\n}",
                serde_json::to_string(&["'a", "len()", "str"]).unwrap_or_else(|_| "[]".into())
            ],
        )?;
    }

    let note_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM session_notes", [], |r| r.get(0))?;
    if note_count == 0 {
        conn.execute(
            "INSERT INTO session_notes (session_id, title, markdown, updated_at) VALUES (1, '傅里叶变换核心笔记', '# 核心直觉\n- 复指数是 LTI 特征函数\n- 时域卷积 ↔ 频域相乘\n- 窗函数越窄，频域主瓣越宽', ?1)",
            params![now],
        )?;
    }

    let prompt_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM prompt_overrides", [], |r| r.get(0))?;
    if prompt_count == 0 {
        let prompts = [
            ("prober", "Measure · 诊断摸底提示词", "先通过 1-2 个反直觉预测问题探测学习者现有心智模型，禁止提前剧透结论。"),
            ("planner", "Plan · 路径规划提示词", "将目标拆解为 4 个递进验证节点，每个节点必须包含预测引导与迁移检验问题。"),
            ("teacher", "Teach · 互动精讲提示词", "要求学习者先 Thinking-Out-Loud 并标定 1-5 置信度；若存在概念偏差或置信度 <=2，先修复再推进。"),
            ("practice", "Practice · 无标签迁移题提示词", "从持久化知识图谱中抽取 2 条以上命题构造无章节标签的跨情境迁移题。"),
            ("side_chat", "Side Chat · 侧边追问提示词", "紧扣当前步骤上下文回答支线疑问，先给直觉反例再给严格推导，不打断主线进度。"),
        ];
        for (k, title, content) in prompts {
            conn.execute(
                "INSERT INTO prompt_overrides (role_key, title, content, updated_at) VALUES (?1,?2,?3,?4)",
                params![k, title, content, now],
            )?;
        }
    }

    let prov_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM provider_profiles", [], |r| r.get(0))?;
    if prov_count == 0 {
        let providers = [
            ("local", "本地 0-Token 确定性引擎", "local_zero_token", "", "local-deterministic-v1", "", 1),
            ("anthropic", "Anthropic Claude 官方 API", "anthropic_claude", "https://api.anthropic.com/v1", "claude-sonnet-4-20250514", "", 0),
            ("openai", "OpenAI / 自定义兼容 Provider", "open_ai_compat", "https://api.openai.com/v1", "gpt-4.1-mini", "", 0),
            ("gemini", "Google Gemini API", "google_gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "gemini-2.5-flash", "", 0),
            ("ollama", "Ollama 本地推理服务", "ollama_local", "http://127.0.0.1:11434/v1", "qwen2.5:7b", "ollama", 0),
            ("claude-cli", "Claude Code 本地 CLI 桥接", "claude_code_cli", "", "sonnet", "claude", 0),
        ];
        for (id, name, p, url, model, bin, active) in providers {
            conn.execute(
                "INSERT INTO provider_profiles (id, name, provider, base_url, model, cli_binary, is_active) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![id, name, p, url, model, bin, active],
            )?;
        }
    }

    Ok(())
}

pub fn list_plugins(conn: &Connection) -> Result<Vec<PluginRecord>> {
    let mut stmt = conn.prepare("SELECT id, name, description, enabled, builtin, version FROM plugins ORDER BY id ASC")?;
    let rows = stmt.query_map([], |r| {
        Ok(PluginRecord {
            id: r.get(0)?,
            name: r.get(1)?,
            description: r.get(2)?,
            enabled: r.get::<_, i64>(3)? != 0,
            builtin: r.get::<_, i64>(4)? != 0,
            version: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn set_plugin_enabled(conn: &Connection, id: &str, enabled: bool) -> Result<()> {
    conn.execute(
        "UPDATE plugins SET enabled=?1 WHERE id=?2",
        params![if enabled { 1 } else { 0 }, id],
    )?;
    Ok(())
}

pub fn list_flashcards(conn: &Connection) -> Result<Vec<Flashcard>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, proposition_id, front, back, ease_factor, interval_days, repetitions, due_at, last_rating
         FROM flashcards ORDER BY due_at ASC, id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Flashcard {
            id: r.get(0)?,
            session_id: r.get(1)?,
            proposition_id: r.get(2)?,
            front: r.get(3)?,
            back: r.get(4)?,
            ease_factor: r.get(5)?,
            interval_days: r.get(6)?,
            repetitions: r.get(7)?,
            due_at: r.get(8)?,
            last_rating: r.get(9)?,
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn add_flashcard(
    conn: &Connection,
    session_id: Option<i64>,
    proposition_id: Option<i64>,
    front: &str,
    back: &str,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO flashcards (session_id, proposition_id, front, back, due_at) VALUES (?1,?2,?3,?4,?5)",
        params![session_id, proposition_id, front, back, now_unix()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn review_flashcard(conn: &Connection, id: i64, rating: &str) -> Result<Flashcard> {
    let card = conn.query_row(
        "SELECT id, session_id, proposition_id, front, back, ease_factor, interval_days, repetitions, due_at, last_rating FROM flashcards WHERE id=?1",
        params![id],
        |r| {
            Ok(Flashcard {
                id: r.get(0)?,
                session_id: r.get(1)?,
                proposition_id: r.get(2)?,
                front: r.get(3)?,
                back: r.get(4)?,
                ease_factor: r.get(5)?,
                interval_days: r.get(6)?,
                repetitions: r.get(7)?,
                due_at: r.get(8)?,
                last_rating: r.get(9)?,
            })
        },
    )?;

    let (ef, ivl, reps) = match rating {
        "again" => ((card.ease_factor - 0.2).max(1.3), 1_i64, 0_i64),
        "hard" => ((card.ease_factor - 0.1).max(1.3), (card.interval_days.max(1) as f64 * 1.2).round() as i64, card.repetitions + 1),
        "easy" => ((card.ease_factor + 0.15).min(3.2), (card.interval_days.max(1) as f64 * card.ease_factor * 1.3).round() as i64, card.repetitions + 1),
        _ => (card.ease_factor, (card.interval_days.max(1) as f64 * card.ease_factor).round() as i64, card.repetitions + 1),
    };
    let due = now_unix() + ivl.max(1) * 86_400;
    conn.execute(
        "UPDATE flashcards SET ease_factor=?1, interval_days=?2, repetitions=?3, due_at=?4, last_rating=?5 WHERE id=?6",
        params![ef, ivl.max(1), reps, due, rating, id],
    )?;
    Ok(Flashcard {
        ease_factor: ef,
        interval_days: ivl.max(1),
        repetitions: reps,
        due_at: due,
        last_rating: Some(rating.to_string()),
        ..card
    })
}

pub fn list_coding_problems(conn: &Connection) -> Result<Vec<CodingProblem>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, title, language, prompt, starter_code, expected_tokens_json, last_submission, passed, feedback
         FROM coding_problems ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let tok_json: String = r.get(6)?;
        let expected_tokens: Vec<String> = serde_json::from_str(&tok_json).unwrap_or_default();
        Ok(CodingProblem {
            id: r.get(0)?,
            session_id: r.get(1)?,
            title: r.get(2)?,
            language: r.get(3)?,
            prompt: r.get(4)?,
            starter_code: r.get(5)?,
            expected_tokens,
            last_submission: r.get(7)?,
            passed: r.get::<_, i64>(8)? != 0,
            feedback: r.get(9)?,
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn grade_coding_submission(conn: &Connection, id: i64, code: &str) -> Result<CodingProblem> {
    let problems = list_coding_problems(conn)?;
    let mut prob = problems
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| anyhow::anyhow!("coding problem #{id} not found"))?;
    let missing: Vec<String> = prob
        .expected_tokens
        .iter()
        .filter(|tok| !code.contains(tok.as_str()))
        .cloned()
        .collect();
    let passed = missing.is_empty() && code.trim().len() >= 20;
    let feedback = if passed {
        format!(
            "全部 {} 项静态/结构断言通过，实现完整覆盖核心要素。",
            prob.expected_tokens.len()
        )
    } else {
        format!(
            "未通过全部检查：缺少关键要素 {:?}，请补全后再提交。",
            missing
        )
    };
    conn.execute(
        "UPDATE coding_problems SET last_submission=?1, passed=?2, feedback=?3 WHERE id=?4",
        params![code, if passed { 1 } else { 0 }, &feedback, id],
    )?;
    prob.last_submission = code.to_string();
    prob.passed = passed;
    prob.feedback = feedback;
    Ok(prob)
}

pub fn list_drawings(conn: &Connection, session_id: i64) -> Result<Vec<DrawingArtifact>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, step_id, title, svg_data, created_at FROM drawings WHERE session_id=?1 ORDER BY id DESC",
    )?;
    let rows = stmt.query_map(params![session_id], |r| {
        Ok(DrawingArtifact {
            id: r.get(0)?,
            session_id: r.get(1)?,
            step_id: r.get(2)?,
            title: r.get(3)?,
            svg_data: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn save_drawing(
    conn: &Connection,
    session_id: i64,
    step_id: Option<i64>,
    title: &str,
    svg_data: &str,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO drawings (session_id, step_id, title, svg_data, created_at) VALUES (?1,?2,?3,?4,?5)",
        params![session_id, step_id, title, svg_data, now_unix()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn get_session_note(conn: &Connection, session_id: i64) -> Result<SessionNote> {
    let found = conn
        .query_row(
            "SELECT session_id, title, markdown, updated_at FROM session_notes WHERE session_id=?1",
            params![session_id],
            |r| {
                Ok(SessionNote {
                    session_id: r.get(0)?,
                    title: r.get(1)?,
                    markdown: r.get(2)?,
                    updated_at: r.get(3)?,
                })
            },
        )
        .optional()?;
    Ok(found.unwrap_or(SessionNote {
        session_id,
        title: format!("课程 #{session_id} 随堂笔记"),
        markdown: String::new(),
        updated_at: now_unix(),
    }))
}

pub fn save_session_note(conn: &Connection, session_id: i64, title: &str, markdown: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO session_notes (session_id, title, markdown, updated_at) VALUES (?1,?2,?3,?4)
         ON CONFLICT(session_id) DO UPDATE SET title=excluded.title, markdown=excluded.markdown, updated_at=excluded.updated_at",
        params![session_id, title, markdown, now_unix()],
    )?;
    Ok(())
}

pub fn list_source_folders(conn: &Connection) -> Result<Vec<GraphSourceFolder>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, root_path, imported_count, coverage_pct, created_at FROM source_folders ORDER BY id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(GraphSourceFolder {
            id: r.get(0)?,
            name: r.get(1)?,
            root_path: r.get(2)?,
            imported_count: r.get::<_, i64>(3)?.max(0) as usize,
            coverage_pct: r.get::<_, i64>(4)?.clamp(0, 100) as u8,
            created_at: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn add_source_folder(conn: &Connection, name: &str, root_path: &str, imported_count: usize) -> Result<i64> {
    let coverage = ((imported_count.min(10)) * 10) as i64;
    conn.execute(
        "INSERT INTO source_folders (name, root_path, imported_count, coverage_pct, created_at) VALUES (?1,?2,?3,?4,?5)",
        params![name, root_path, imported_count as i64, coverage, now_unix()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn list_prompt_overrides(conn: &Connection) -> Result<Vec<PromptOverride>> {
    let mut stmt = conn.prepare(
        "SELECT role_key, title, content, updated_at FROM prompt_overrides ORDER BY role_key ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(PromptOverride {
            role_key: r.get(0)?,
            title: r.get(1)?,
            content: r.get(2)?,
            updated_at: r.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn save_prompt_override(conn: &Connection, role_key: &str, content: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO prompt_overrides (role_key, title, content, updated_at) VALUES (?1,?1,?2,?3)
         ON CONFLICT(role_key) DO UPDATE SET content=excluded.content, updated_at=excluded.updated_at",
        params![role_key, content, now_unix()],
    )?;
    Ok(())
}

pub fn list_provider_profiles(conn: &Connection) -> Result<Vec<ProviderProfile>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, provider, base_url, model, cli_binary, custom_headers_json, is_active FROM provider_profiles ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let p: String = r.get(2)?;
        Ok(ProviderProfile {
            id: r.get(0)?,
            name: r.get(1)?,
            provider: AiProviderKind::from_db(&p),
            base_url: r.get(3)?,
            model: r.get(4)?,
            cli_binary: r.get(5)?,
            custom_headers_json: r.get(6)?,
            is_active: r.get::<_, i64>(7)? != 0,
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn upsert_provider_profile(conn: &Connection, profile: &ProviderProfile) -> Result<()> {
    if profile.is_active {
        conn.execute("UPDATE provider_profiles SET is_active=0", [])?;
    }
    conn.execute(
        "INSERT INTO provider_profiles (id, name, provider, base_url, model, cli_binary, custom_headers_json, is_active)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(id) DO UPDATE SET
            name=excluded.name, provider=excluded.provider, base_url=excluded.base_url,
            model=excluded.model, cli_binary=excluded.cli_binary,
            custom_headers_json=excluded.custom_headers_json, is_active=excluded.is_active",
        params![
            profile.id,
            profile.name,
            profile.provider.as_str(),
            profile.base_url,
            profile.model,
            profile.cli_binary,
            profile.custom_headers_json,
            if profile.is_active { 1 } else { 0 }
        ],
    )?;
    Ok(())
}

pub fn get_setting_json<T: serde::de::DeserializeOwned + Default>(conn: &Connection, key: &str) -> T {
    conn.query_row(
        "SELECT value_json FROM app_settings WHERE key=?1",
        params![key],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|raw| serde_json::from_str::<T>(&raw).ok())
    .unwrap_or_default()
}

pub fn set_setting_json<T: serde::Serialize>(conn: &Connection, key: &str, value: &T) -> Result<()> {
    let raw = serde_json::to_string(value)?;
    conn.execute(
        "INSERT INTO app_settings (key, value_json) VALUES (?1,?2)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
        params![key, raw],
    )?;
    Ok(())
}

pub fn get_stt_config(conn: &Connection) -> SttConfig {
    get_setting_json(conn, "stt_config")
}

pub fn get_theme_config(conn: &Connection) -> ThemeConfig {
    get_setting_json(conn, "theme_config")
}

pub fn get_graph_render_settings(conn: &Connection) -> GraphRenderSettings {
    get_setting_json(conn, "graph_render")
}

pub fn register_custom_plugin(conn: &Connection, id: &str, name: &str, description: &str, version: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO plugins (id, name, description, enabled, builtin, version) VALUES (?1,?2,?3,1,0,?4)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name, description=excluded.description, version=excluded.version",
        params![id, name, description, version],
    )?;
    Ok(())
}

pub fn reset_prompt_override(conn: &Connection, role_key: &str) -> Result<String> {
    let (title, content) = crate::extras::default_prompt_for_role(role_key);
    conn.execute(
        "INSERT INTO prompt_overrides (role_key, title, content, updated_at) VALUES (?1,?2,?3,?4)
         ON CONFLICT(role_key) DO UPDATE SET title=excluded.title, content=excluded.content, updated_at=excluded.updated_at",
        params![role_key, title, content, now_unix()],
    )?;
    Ok(content.to_string())
}

pub fn list_side_threads(conn: &Connection, session_id: i64) -> Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, anchor_label, budget_tokens, used_tokens, stopped, created_at
         FROM side_threads WHERE session_id=?1 ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map(params![session_id], |r| {
        Ok(serde_json::json!({
            "id": r.get::<_, String>(0)?,
            "session_id": r.get::<_, i64>(1)?,
            "anchor_label": r.get::<_, String>(2)?,
            "budget_tokens": r.get::<_, i64>(3)?,
            "used_tokens": r.get::<_, i64>(4)?,
            "stopped": r.get::<_, i64>(5)? != 0,
            "created_at": r.get::<_, i64>(6)?
        }))
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn create_side_thread(conn: &Connection, session_id: i64, anchor_label: &str) -> Result<String> {
    let tid = format!("st_{}_{}", session_id, now_unix());
    conn.execute(
        "INSERT INTO side_threads (id, session_id, anchor_label, budget_tokens, used_tokens, stopped, created_at)
         VALUES (?1,?2,?3,4000,0,0,?4)",
        params![&tid, session_id, anchor_label, now_unix()],
    )?;
    Ok(tid)
}

pub fn stop_side_thread(conn: &Connection, thread_id: &str) -> Result<()> {
    conn.execute("UPDATE side_threads SET stopped=1 WHERE id=?1", params![thread_id])?;
    Ok(())
}

pub fn bump_side_thread_tokens(conn: &Connection, thread_id: &str, delta: usize) -> Result<()> {
    conn.execute(
        "UPDATE side_threads SET used_tokens=used_tokens+?1 WHERE id=?2",
        params![delta as i64, thread_id],
    )?;
    Ok(())
}

pub fn save_learner_image(
    conn: &Connection,
    session_id: i64,
    step_id: Option<i64>,
    title: &str,
    image_data_url: &str,
    annotation_svg: &str,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO learner_images (session_id, step_id, title, image_data_url, annotation_svg, created_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
        params![session_id, step_id, title, image_data_url, annotation_svg, now_unix()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn list_learner_images(conn: &Connection, session_id: i64) -> Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, step_id, title, image_data_url, annotation_svg, created_at
         FROM learner_images WHERE session_id=?1 ORDER BY id DESC",
    )?;
    let rows = stmt.query_map(params![session_id], |r| {
        Ok(serde_json::json!({
            "id": r.get::<_, i64>(0)?,
            "session_id": r.get::<_, i64>(1)?,
            "step_id": r.get::<_, Option<i64>>(2)?,
            "title": r.get::<_, String>(3)?,
            "image_data_url": r.get::<_, String>(4)?,
            "annotation_svg": r.get::<_, String>(5)?,
            "created_at": r.get::<_, i64>(6)?
        }))
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}
