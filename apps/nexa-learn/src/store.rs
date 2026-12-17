//! Local SQLite WAL persistence for Nexa Learn sessions, 4-stage lesson steps,
//! thinking-out-loud turns, side questions, persistent knowledge graph, global search,
//! Markdown export, and delegation to extended plugin/settings tables (`store_ext`).

use std::path::Path;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::models::{
    CodingProblem, DrawingArtifact, Flashcard, GraphRenderSettings, GraphSourceFolder,
    KnowledgeGraph, LearnAnalytics, LearningPhase, LearningSession, LearningTurn, LessonStep,
    PluginRecord, PromptOverride, Proposition, ProviderProfile, ReasoningEdge, SearchHit,
    SessionKind, SessionNote, SideQuestion, StepStatus, SttConfig, ThemeConfig, now_unix,
};
use crate::store_ext;

pub struct LearnStore {
    conn: Connection,
}

impl LearnStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let store = Self { conn };
        store.init_schema()?;
        store.seed_if_empty()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS sessions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                goal TEXT NOT NULL,
                kind TEXT NOT NULL DEFAULT 'teaching',
                phase TEXT NOT NULL DEFAULT 'measure',
                mastery_pct INTEGER NOT NULL DEFAULT 0,
                total_tokens INTEGER NOT NULL DEFAULT 0,
                estimated_cost_usd REAL NOT NULL DEFAULT 0.0,
                dismissed INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS lesson_steps (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                ord INTEGER NOT NULL,
                phase TEXT NOT NULL,
                title TEXT NOT NULL,
                prediction_prompt TEXT NOT NULL,
                explanation TEXT NOT NULL,
                check_question TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'pending'
            );
            CREATE TABLE IF NOT EXISTS learning_turns (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                step_id INTEGER,
                learner_input TEXT NOT NULL,
                thinking_out_loud TEXT NOT NULL,
                confidence INTEGER NOT NULL DEFAULT 3,
                ai_feedback TEXT NOT NULL,
                repaired_misconception INTEGER NOT NULL DEFAULT 0,
                attached_paths_json TEXT NOT NULL DEFAULT '[]',
                tokens_used INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS side_questions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                step_id INTEGER,
                question TEXT NOT NULL,
                answer TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS propositions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                claim TEXT NOT NULL UNIQUE,
                domain TEXT NOT NULL DEFAULT 'general',
                confidence INTEGER NOT NULL DEFAULT 3,
                source_session_id INTEGER,
                pos_x REAL,
                pos_y REAL,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS reasoning_edges (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                from_id INTEGER NOT NULL REFERENCES propositions(id) ON DELETE CASCADE,
                to_id INTEGER NOT NULL REFERENCES propositions(id) ON DELETE CASCADE,
                relation TEXT NOT NULL DEFAULT 'premise_of',
                UNIQUE(from_id, to_id, relation)
            );
            ",
        )?;
        store_ext::init_ext_schema(&self.conn)?;
        Ok(())
    }

    fn seed_if_empty(&self) -> Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(());
        }

        let s1 = self.create_session(
            "傅里叶变换：从物理直觉到频域卷积",
            "理解为什么复指数是 LTI 系统的特征函数，以及时域卷积等价于频域相乘",
            SessionKind::Teaching,
        )?;
        self.add_step(
            s1,
            1,
            LearningPhase::Measure,
            "摸底：LTI 系统对正弦波做了什么？",
            "如果输入是纯正弦波 sin(ωt)，经过任意线性时不变（LTI）电路后，输出频率会改变吗？先猜并说出理由。",
            "LTI 系统的线性与时不变性保证：同一频率的正弦输入只能被缩放幅值并平移相位，绝不会产生新谐波。",
            "为什么非线性元件（如二极管）会打破这一结论并产生高次谐波？",
            StepStatus::Active,
        )?;
        self.add_step(
            s1,
            2,
            LearningPhase::Plan,
            "路径：复指数特征函数 → 卷积定理 → 频谱泄漏",
            "将任意信号分解为复指数叠加后，系统响应为何从积分退化为逐频点乘法？",
            "把信号写成 e^{jωt} 的线性组合，利用叠加原理即可把微分方程化为代数乘法 H(jω)。",
            "若矩形窗在时域截断信号，频域会发生什么变化？",
            StepStatus::Pending,
        )?;
        self.add_step(
            s1,
            3,
            LearningPhase::Teach,
            "精讲：特征函数与频率响应 H(jω)",
            "尝试用 2 句话把 h(t) * e^{jωt} = H(jω)e^{jωt} 的推导逻辑讲出来。",
            "令 τ 替换积分变量即可把 e^{jωt} 提到积分号外，余下积分只依赖 ω，定义为传递函数 H(jω)。",
            "当 H(jω) 在某频点相位线性下降时，时域信号表现为哪种物理现象？",
            StepStatus::Pending,
        )?;
        self.add_step(
            s1,
            4,
            LearningPhase::Practice,
            "迁移：设计抗混叠滤波器的截止频率",
            "给定 8 kHz 采样率与 3.2 kHz 有效带宽，请推理低通滤波器过渡带约束。",
            "依据奈奎斯特采样定理，4 kHz 以上分量会折叠回带内，必须在 [3.2 kHz, 4.0 kHz] 间完成充分衰减。",
            "如果改用 16 kHz 过采样，对模拟抗混叠滤波器阶数有何影响？",
            StepStatus::Pending,
        )?;

        let s2 = self.create_session(
            "Rust 所有权与无数据竞争并发",
            "掌握借用检查器如何通过编译期 XOR 规则消除悬垂指针与数据竞争",
            SessionKind::Practice,
        )?;
        self.add_step(
            s2,
            1,
            LearningPhase::Practice,
            "迁移诊断：可变引用与共享引用的生命周期冲突",
            "为什么 Vec::push(&mut self) 在持有元素引用时会被编译器拒绝？先预测内存层面发生了什么。",
            "push 可能触发堆内存重新分配并释放旧缓冲区，导致先前持有的元素引用立即成为悬垂指针。",
            "如何在不克隆整份数据的前提下安全修改容器元素？",
            StepStatus::Active,
        )?;

        let p1 = self.add_proposition("复指数 e^{jωt} 是所有线性时不变（LTI）系统的特征函数", "信号与系统", 4, Some(s1))?;
        let p2 = self.add_proposition("时域卷积等价于频域逐频点乘积 Y(jω)=H(jω)X(jω)", "信号与系统", 4, Some(s1))?;
        let p3 = self.add_proposition("时域截断（加窗）必然在频域引起与 Sinc 函数的卷积（频谱泄漏）", "信号与系统", 3, Some(s1))?;
        let p4 = self.add_proposition("Rust 编译期强制共享不可变（&T）与独占可变（&mut T）互斥", "系统编程", 5, Some(s2))?;
        let p5 = self.add_proposition("Vec 扩容会移动底层堆缓冲区，使既有元素引用失效", "系统编程", 4, Some(s2))?;
        let p6 = self.add_proposition("过采样可放宽模拟抗混叠滤波器过渡带并降低阶数", "信号与系统", 3, Some(s1))?;

        self.add_edge(p1, p2, "premise_of")?;
        self.add_edge(p2, p3, "applies_to")?;
        self.add_edge(p2, p6, "applies_to")?;
        self.add_edge(p5, p4, "refines")?;
        self.add_edge(p4, p5, "premise_of")?;

        self.add_side_question(
            s1,
            None,
            "为什么工程上常用复指数而不是纯实数 cos(ωt) 来推导？",
            "纯实数 cos(ωt) 求导会在 sin/cos 间来回切换，而 e^{jωt} 求导只乘以 jω，代数封闭性让微分方程直接变成多项式。",
        )?;
        Ok(())
    }

    pub fn create_session(&self, title: &str, goal: &str, kind: SessionKind) -> Result<i64> {
        let now = now_unix();
        self.conn.execute(
            "INSERT INTO sessions (title, goal, kind, phase, mastery_pct, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
            params![
                title,
                goal,
                kind.as_str(),
                if kind == SessionKind::Practice {
                    LearningPhase::Practice.as_str()
                } else {
                    LearningPhase::Measure.as_str()
                },
                now
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn dismiss_session(&self, id: i64, dismissed: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET dismissed=?1, updated_at=?2 WHERE id=?3",
            params![if dismissed { 1 } else { 0 }, now_unix(), id],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_step(
        &self,
        session_id: i64,
        ord: i64,
        phase: LearningPhase,
        title: &str,
        prediction_prompt: &str,
        explanation: &str,
        check_question: &str,
        status: StepStatus,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO lesson_steps (session_id, ord, phase, title, prediction_prompt, explanation, check_question, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![session_id, ord, phase.as_str(), title, prediction_prompt, explanation, check_question, status.as_str()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_sessions(&self, kind_filter: Option<SessionKind>, query: &str) -> Result<Vec<LearningSession>> {
        let q = query.trim().to_ascii_lowercase();
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.title, s.goal, s.kind, s.phase, s.mastery_pct, s.total_tokens, s.estimated_cost_usd, s.dismissed, s.created_at, s.updated_at,
                    (SELECT COUNT(*) FROM lesson_steps st WHERE st.session_id = s.id) AS step_count,
                    (SELECT COUNT(*) FROM lesson_steps st WHERE st.session_id = s.id AND st.status = 'verified') AS verified_steps
             FROM sessions s WHERE s.dismissed = 0 ORDER BY s.updated_at DESC, s.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let kind_s: String = r.get(3)?;
            let phase_s: String = r.get(4)?;
            Ok(LearningSession {
                id: r.get(0)?,
                title: r.get(1)?,
                goal: r.get(2)?,
                kind: SessionKind::from_db(&kind_s),
                phase: LearningPhase::from_db(&phase_s),
                mastery_pct: r.get::<_, i64>(5)?.clamp(0, 100) as u8,
                total_tokens: r.get::<_, i64>(6)?.max(0) as usize,
                estimated_cost_usd: r.get(7)?,
                dismissed: r.get::<_, i64>(8)? != 0,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
                step_count: r.get::<_, i64>(11)?.max(0) as usize,
                verified_steps: r.get::<_, i64>(12)?.max(0) as usize,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            let s = item?;
            if let Some(kf) = kind_filter {
                if s.kind != kf {
                    continue;
                }
            }
            if !q.is_empty()
                && !s.title.to_ascii_lowercase().contains(&q)
                && !s.goal.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            out.push(s);
        }
        Ok(out)
    }

    pub fn get_session(&self, id: i64) -> Result<Option<LearningSession>> {
        Ok(self.list_sessions(None, "")?.into_iter().find(|s| s.id == id))
    }

    pub fn list_steps(&self, session_id: i64) -> Result<Vec<LessonStep>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, ord, phase, title, prediction_prompt, explanation, check_question, status
             FROM lesson_steps WHERE session_id = ?1 ORDER BY ord ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |r| {
            let phase_s: String = r.get(3)?;
            let status_s: String = r.get(8)?;
            Ok(LessonStep {
                id: r.get(0)?,
                session_id: r.get(1)?,
                ord: r.get(2)?,
                phase: LearningPhase::from_db(&phase_s),
                title: r.get(4)?,
                prediction_prompt: r.get(5)?,
                explanation: r.get(6)?,
                check_question: r.get(7)?,
                status: StepStatus::from_db(&status_s),
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn update_step_status(&self, step_id: i64, status: StepStatus) -> Result<()> {
        self.conn.execute(
            "UPDATE lesson_steps SET status=?1 WHERE id=?2",
            params![status.as_str(), step_id],
        )?;
        Ok(())
    }

    pub fn update_session_progress(
        &self,
        session_id: i64,
        phase: LearningPhase,
        mastery_pct: u8,
        add_tokens: usize,
        add_cost_usd: f64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions
             SET phase=?1, mastery_pct=?2, total_tokens=total_tokens+?3,
                 estimated_cost_usd=estimated_cost_usd+?4, updated_at=?5
             WHERE id=?6",
            params![phase.as_str(), mastery_pct as i64, add_tokens as i64, add_cost_usd, now_unix(), session_id],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_turn(
        &self,
        session_id: i64,
        step_id: Option<i64>,
        learner_input: &str,
        thinking_out_loud: &str,
        confidence: u8,
        ai_feedback: &str,
        repaired_misconception: bool,
        attached_paths: &[String],
        tokens_used: usize,
    ) -> Result<i64> {
        let paths_json = serde_json::to_string(attached_paths).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO learning_turns
                (session_id, step_id, learner_input, thinking_out_loud, confidence, ai_feedback, repaired_misconception, attached_paths_json, tokens_used, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                session_id, step_id, learner_input, thinking_out_loud,
                confidence.clamp(1, 5) as i64, ai_feedback,
                if repaired_misconception { 1 } else { 0 }, paths_json, tokens_used as i64, now_unix()
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_turns(&self, session_id: i64) -> Result<Vec<LearningTurn>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, step_id, learner_input, thinking_out_loud, confidence, ai_feedback, repaired_misconception, attached_paths_json, tokens_used, created_at
             FROM learning_turns WHERE session_id=?1 ORDER BY id DESC LIMIT 40",
        )?;
        let rows = stmt.query_map(params![session_id], |r| {
            let paths_json: String = r.get(8)?;
            let attached_paths: Vec<String> = serde_json::from_str(&paths_json).unwrap_or_default();
            Ok(LearningTurn {
                id: r.get(0)?,
                session_id: r.get(1)?,
                step_id: r.get(2)?,
                learner_input: r.get(3)?,
                thinking_out_loud: r.get(4)?,
                confidence: r.get::<_, i64>(5)?.clamp(1, 5) as u8,
                ai_feedback: r.get(6)?,
                repaired_misconception: r.get::<_, i64>(7)? != 0,
                attached_paths,
                tokens_used: r.get::<_, i64>(9)?.max(0) as usize,
                created_at: r.get(10)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn add_side_question(&self, session_id: i64, step_id: Option<i64>, question: &str, answer: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO side_questions (session_id, step_id, question, answer, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![session_id, step_id, question, answer, now_unix()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_side_questions(&self, session_id: i64) -> Result<Vec<SideQuestion>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, step_id, question, answer, created_at FROM side_questions WHERE session_id=?1 ORDER BY id DESC",
        )?;
        let rows = stmt.query_map(params![session_id], |r| {
            Ok(SideQuestion {
                id: r.get(0)?,
                session_id: r.get(1)?,
                step_id: r.get(2)?,
                question: r.get(3)?,
                answer: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn add_proposition(&self, claim: &str, domain: &str, confidence: u8, source_session_id: Option<i64>) -> Result<i64> {
        let trimmed = claim.trim();
        if let Some(existing) = self
            .conn
            .query_row("SELECT id FROM propositions WHERE claim=?1", params![trimmed], |r| r.get::<_, i64>(0))
            .optional()?
        {
            self.conn.execute(
                "UPDATE propositions SET confidence=MAX(confidence, ?1) WHERE id=?2",
                params![confidence.clamp(1, 5) as i64, existing],
            )?;
            return Ok(existing);
        }
        self.conn.execute(
            "INSERT INTO propositions (claim, domain, confidence, source_session_id, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![trimmed, domain, confidence.clamp(1, 5) as i64, source_session_id, now_unix()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_proposition(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM propositions WHERE id=?1", params![id])?;
        Ok(())
    }

    pub fn update_proposition_position(&self, id: i64, x: f64, y: f64) -> Result<()> {
        self.conn.execute(
            "UPDATE propositions SET pos_x=?1, pos_y=?2 WHERE id=?3",
            params![x, y, id],
        )?;
        Ok(())
    }

    pub fn add_edge(&self, from_id: i64, to_id: i64, relation: &str) -> Result<()> {
        if from_id == to_id {
            return Ok(());
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO reasoning_edges (from_id, to_id, relation) VALUES (?1,?2,?3)",
            params![from_id, to_id, relation],
        )?;
        Ok(())
    }

    pub fn knowledge_graph(&self) -> Result<KnowledgeGraph> {
        let mut nstmt = self.conn.prepare(
            "SELECT id, claim, domain, confidence, source_session_id, pos_x, pos_y, created_at FROM propositions ORDER BY id ASC",
        )?;
        let nodes_iter = nstmt.query_map([], |r| {
            Ok(Proposition {
                id: r.get(0)?,
                claim: r.get(1)?,
                domain: r.get(2)?,
                confidence: r.get::<_, i64>(3)?.clamp(1, 5) as u8,
                source_session_id: r.get(4)?,
                pos_x: r.get(5)?,
                pos_y: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        let mut nodes = Vec::new();
        for n in nodes_iter {
            nodes.push(n?);
        }
        let mut estmt = self.conn.prepare("SELECT id, from_id, to_id, relation FROM reasoning_edges ORDER BY id ASC")?;
        let edges_iter = estmt.query_map([], |r| {
            Ok(ReasoningEdge {
                id: r.get(0)?,
                from_id: r.get(1)?,
                to_id: r.get(2)?,
                relation: r.get(3)?,
            })
        })?;
        let mut edges = Vec::new();
        for e in edges_iter {
            edges.push(e?);
        }
        Ok(KnowledgeGraph { nodes, edges })
    }

    pub fn import_markdown_notes(&self, domain: &str, markdown: &str) -> Result<usize> {
        let mut imported = 0usize;
        let mut prev_id: Option<i64> = None;
        for raw in markdown.lines() {
            let line = raw.trim().trim_start_matches(&['-', '*', '#', '>'][..]).trim();
            if line.chars().count() < 8 {
                continue;
            }
            let id = self.add_proposition(line, domain, 3, None)?;
            if let Some(p) = prev_id {
                self.add_edge(p, id, "refines")?;
            }
            prev_id = Some(id);
            imported += 1;
            if imported >= 24 {
                break;
            }
        }
        Ok(imported)
    }

    pub fn import_source_folder(&self, name: &str, root_path: &str) -> Result<(i64, usize)> {
        let mut total = 0usize;
        let p = Path::new(root_path);
        let import_one = |fp: &Path| -> Result<usize> {
            let ext = fp.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "pdf" {
                if let Ok((_, txt)) = crate::extras::extract_pdf_text(fp) {
                    return self.import_markdown_notes(name, &txt);
                }
            } else if matches!(ext.as_str(), "md" | "txt") {
                if let Ok(content) = std::fs::read_to_string(fp) {
                    return self.import_markdown_notes(name, &content);
                }
            }
            Ok(0)
        };
        if p.is_file() {
            total += import_one(p)?;
        } else if p.is_dir() {
            if let Ok(entries) = std::fs::read_dir(p) {
                for entry in entries.flatten().take(16) {
                    let ep = entry.path();
                    if ep.is_file() {
                        total += import_one(&ep)?;
                    }
                }
            }
        }
        let fid = store_ext::add_source_folder(&self.conn, name, root_path, total)?;
        Ok((fid, total))
    }

    pub fn export_session_markdown(&self, session_id: i64) -> Result<String> {
        let Some(sess) = self.get_session(session_id)? else {
            return Err(anyhow::anyhow!("session #{session_id} not found"));
        };
        let steps = self.list_steps(session_id)?;
        let turns = self.list_turns(session_id)?;
        let sides = self.list_side_questions(session_id)?;
        let note = self.get_session_note(session_id)?;

        let mut md = format!(
            "# {}\n\n- 类型：{}\n- 阶段：{}\n- 掌握度：{}%\n- 目标：{}\n\n## 学习步骤\n",
            sess.title,
            sess.kind.label_zh(),
            sess.phase.label_zh(),
            sess.mastery_pct,
            sess.goal
        );
        for st in steps {
            md.push_str(&format!(
                "### {}. [{}] {}（{}）\n- 预测：{}\n- 精讲：{}\n- 检验：{}\n\n",
                st.ord,
                st.phase.label_zh(),
                st.title,
                st.status.badge(),
                st.prediction_prompt,
                st.explanation,
                st.check_question
            ));
        }
        if !turns.is_empty() {
            md.push_str("## 思考轨迹（Thinking-Out-Loud）\n");
            for t in turns.iter().rev() {
                md.push_str(&format!(
                    "- **置信度 {}/5**：{}\n  - 导师反馈：{}\n",
                    t.confidence, t.thinking_out_loud, t.ai_feedback
                ));
            }
            md.push('\n');
        }
        if !sides.is_empty() {
            md.push_str("## 侧边追问\n");
            for sq in sides.iter().rev() {
                md.push_str(&format!("- **问**：{}\n  - **答**：{}\n", sq.question, sq.answer));
            }
            md.push('\n');
        }
        if !note.markdown.trim().is_empty() {
            md.push_str(&format!("## 随堂笔记\n{}\n", note.markdown));
        }
        Ok(md)
    }

    pub fn search_all(&self, query: &str) -> Result<Vec<SearchHit>> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let mut hits = Vec::new();
        for s in self.list_sessions(None, "")? {
            if s.title.to_ascii_lowercase().contains(&q) || s.goal.to_ascii_lowercase().contains(&q) {
                hits.push(SearchHit { kind: "session".into(), id: s.id, title: s.title, snippet: s.goal });
            }
        }
        let g = self.knowledge_graph()?;
        for n in g.nodes {
            if n.claim.to_ascii_lowercase().contains(&q) || n.domain.to_ascii_lowercase().contains(&q) {
                hits.push(SearchHit { kind: "proposition".into(), id: n.id, title: format!("[{}] P#{}", n.domain, n.id), snippet: n.claim });
            }
        }
        for c in self.list_flashcards()? {
            if c.front.to_ascii_lowercase().contains(&q) || c.back.to_ascii_lowercase().contains(&q) {
                hits.push(SearchHit { kind: "flashcard".into(), id: c.id, title: c.front, snippet: c.back });
            }
        }
        for s in self.list_sessions(None, "")? {
            for t in self.list_turns(s.id)? {
                if t.thinking_out_loud.to_ascii_lowercase().contains(&q) || t.ai_feedback.to_ascii_lowercase().contains(&q) {
                    hits.push(SearchHit { kind: "turn".into(), id: t.id, title: format!("会话 #{} 思考轮次", s.id), snippet: t.thinking_out_loud });
                }
            }
            for sq in self.list_side_questions(s.id)? {
                if sq.question.to_ascii_lowercase().contains(&q) || sq.answer.to_ascii_lowercase().contains(&q) {
                    hits.push(SearchHit { kind: "side_question".into(), id: sq.id, title: sq.question, snippet: sq.answer });
                }
            }
            let note = self.get_session_note(s.id)?;
            if note.markdown.to_ascii_lowercase().contains(&q) || note.title.to_ascii_lowercase().contains(&q) {
                hits.push(SearchHit { kind: "note".into(), id: s.id, title: note.title, snippet: note.markdown.chars().take(120).collect() });
            }
        }
        hits.truncate(40);
        Ok(hits)
    }

    pub fn analytics(&self) -> Result<LearnAnalytics> {
        let sessions = self.list_sessions(None, "")?;
        let total_sessions = sessions.len();
        let teaching_sessions = sessions.iter().filter(|s| s.kind == SessionKind::Teaching).count();
        let practice_sessions = sessions.iter().filter(|s| s.kind == SessionKind::Practice).count();
        let avg_mastery_pct = if total_sessions == 0 {
            0
        } else {
            (sessions.iter().map(|s| s.mastery_pct as usize).sum::<usize>() / total_sessions) as u8
        };
        let total_tokens: usize = sessions.iter().map(|s| s.total_tokens).sum();
        let estimated_cost_usd: f64 = sessions.iter().map(|s| s.estimated_cost_usd).sum();
        let total_propositions: i64 = self.conn.query_row("SELECT COUNT(*) FROM propositions", [], |r| r.get(0))?;
        let total_edges: i64 = self.conn.query_row("SELECT COUNT(*) FROM reasoning_edges", [], |r| r.get(0))?;
        let total_side_questions: i64 = self.conn.query_row("SELECT COUNT(*) FROM side_questions", [], |r| r.get(0))?;
        let total_flashcards: i64 = self.conn.query_row("SELECT COUNT(*) FROM flashcards", [], |r| r.get(0))?;
        let due_flashcards: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM flashcards WHERE due_at <= ?1",
            params![now_unix() + 60],
            |r| r.get(0),
        )?;
        let total_coding_problems: i64 = self.conn.query_row("SELECT COUNT(*) FROM coding_problems", [], |r| r.get(0))?;
        let solved_coding_problems: i64 = self.conn.query_row("SELECT COUNT(*) FROM coding_problems WHERE passed=1", [], |r| r.get(0))?;
        let total_drawings: i64 = self.conn.query_row("SELECT COUNT(*) FROM drawings", [], |r| r.get(0))?;

        Ok(LearnAnalytics {
            total_sessions,
            teaching_sessions,
            practice_sessions,
            total_propositions: total_propositions.max(0) as usize,
            total_edges: total_edges.max(0) as usize,
            total_side_questions: total_side_questions.max(0) as usize,
            total_flashcards: total_flashcards.max(0) as usize,
            due_flashcards: due_flashcards.max(0) as usize,
            total_coding_problems: total_coding_problems.max(0) as usize,
            solved_coding_problems: solved_coding_problems.max(0) as usize,
            total_drawings: total_drawings.max(0) as usize,
            avg_mastery_pct,
            total_tokens,
            estimated_cost_usd,
            compaction_events: total_tokens / 24_000,
        })
    }

    // Delegations to store_ext
    pub fn list_plugins(&self) -> Result<Vec<PluginRecord>> { store_ext::list_plugins(&self.conn) }
    pub fn set_plugin_enabled(&self, id: &str, enabled: bool) -> Result<()> { store_ext::set_plugin_enabled(&self.conn, id, enabled) }
    pub fn list_flashcards(&self) -> Result<Vec<Flashcard>> { store_ext::list_flashcards(&self.conn) }
    pub fn add_flashcard(&self, sid: Option<i64>, pid: Option<i64>, front: &str, back: &str) -> Result<i64> { store_ext::add_flashcard(&self.conn, sid, pid, front, back) }
    pub fn review_flashcard(&self, id: i64, rating: &str) -> Result<Flashcard> { store_ext::review_flashcard(&self.conn, id, rating) }
    pub fn list_coding_problems(&self) -> Result<Vec<CodingProblem>> { store_ext::list_coding_problems(&self.conn) }
    pub fn grade_coding_submission(&self, id: i64, code: &str) -> Result<CodingProblem> { store_ext::grade_coding_submission(&self.conn, id, code) }
    pub fn list_drawings(&self, session_id: i64) -> Result<Vec<DrawingArtifact>> { store_ext::list_drawings(&self.conn, session_id) }
    pub fn save_drawing(&self, sid: i64, step_id: Option<i64>, title: &str, svg: &str) -> Result<i64> { store_ext::save_drawing(&self.conn, sid, step_id, title, svg) }
    pub fn get_session_note(&self, session_id: i64) -> Result<SessionNote> { store_ext::get_session_note(&self.conn, session_id) }
    pub fn save_session_note(&self, session_id: i64, title: &str, markdown: &str) -> Result<()> { store_ext::save_session_note(&self.conn, session_id, title, markdown) }
    pub fn list_source_folders(&self) -> Result<Vec<GraphSourceFolder>> { store_ext::list_source_folders(&self.conn) }
    pub fn list_prompt_overrides(&self) -> Result<Vec<PromptOverride>> { store_ext::list_prompt_overrides(&self.conn) }
    pub fn save_prompt_override(&self, role_key: &str, content: &str) -> Result<()> { store_ext::save_prompt_override(&self.conn, role_key, content) }
    pub fn list_provider_profiles(&self) -> Result<Vec<ProviderProfile>> { store_ext::list_provider_profiles(&self.conn) }
    pub fn upsert_provider_profile(&self, p: &ProviderProfile) -> Result<()> { store_ext::upsert_provider_profile(&self.conn, p) }
    pub fn get_stt_config(&self) -> SttConfig { store_ext::get_stt_config(&self.conn) }
    pub fn save_stt_config(&self, cfg: &SttConfig) -> Result<()> { store_ext::set_setting_json(&self.conn, "stt_config", cfg) }
    pub fn get_theme_config(&self) -> ThemeConfig { store_ext::get_theme_config(&self.conn) }
    pub fn save_theme_config(&self, cfg: &ThemeConfig) -> Result<()> { store_ext::set_setting_json(&self.conn, "theme_config", cfg) }
    pub fn get_graph_render_settings(&self) -> GraphRenderSettings { store_ext::get_graph_render_settings(&self.conn) }
    pub fn save_graph_render_settings(&self, cfg: &GraphRenderSettings) -> Result<()> { store_ext::set_setting_json(&self.conn, "graph_render", cfg) }
    pub fn get_ai_enabled(&self, default_val: bool) -> bool {
        let v: Option<bool> = store_ext::get_setting_json(&self.conn, "ai_enabled");
        v.unwrap_or(default_val)
    }
    pub fn save_ai_enabled(&self, enabled: bool) -> Result<()> {
        store_ext::set_setting_json(&self.conn, "ai_enabled", &Some(enabled))
    }
    pub fn register_custom_plugin(&self, id: &str, name: &str, desc: &str, ver: &str) -> Result<()> {
        store_ext::register_custom_plugin(&self.conn, id, name, desc, ver)
    }
    pub fn reset_prompt_override(&self, role_key: &str) -> Result<String> {
        store_ext::reset_prompt_override(&self.conn, role_key)
    }
    pub fn list_side_threads(&self, session_id: i64) -> Result<Vec<serde_json::Value>> {
        store_ext::list_side_threads(&self.conn, session_id)
    }
    pub fn create_side_thread(&self, session_id: i64, anchor: &str) -> Result<String> {
        store_ext::create_side_thread(&self.conn, session_id, anchor)
    }
    pub fn stop_side_thread(&self, thread_id: &str) -> Result<()> {
        store_ext::stop_side_thread(&self.conn, thread_id)
    }
    pub fn bump_side_thread_tokens(&self, thread_id: &str, delta: usize) -> Result<()> {
        store_ext::bump_side_thread_tokens(&self.conn, thread_id, delta)
    }
    pub fn save_learner_image(&self, sid: i64, step_id: Option<i64>, title: &str, data_url: &str, svg: &str) -> Result<i64> {
        store_ext::save_learner_image(&self.conn, sid, step_id, title, data_url, svg)
    }
    pub fn list_learner_images(&self, sid: i64) -> Result<Vec<serde_json::Value>> {
        store_ext::list_learner_images(&self.conn, sid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_full_learn_store_and_plugins() {
        let dir = std::env::temp_dir().join(format!("nexa-learn-test-{}", now_unix()));
        let db = dir.join("learn.db");
        let store = LearnStore::open(&db).unwrap();
        let a = store.analytics().unwrap();
        assert_eq!(a.total_sessions, 2);
        assert_eq!(a.total_propositions, 6);
        assert_eq!(a.total_flashcards, 3);
        assert_eq!(a.total_coding_problems, 2);
        assert_eq!(store.list_plugins().unwrap().len(), 5);
        assert_eq!(store.list_provider_profiles().unwrap().len(), 6);
        let reviewed = store.review_flashcard(1, "good").unwrap();
        assert!(reviewed.interval_days >= 2);
        let graded = store.grade_coding_submission(2, "pub fn longest_str<'a>(a: &'a str, b: &'a str) -> &'a str { if a.len() >= b.len() { a } else { b } }").unwrap();
        assert!(graded.passed);
        let hits = store.search_all("LTI").unwrap();
        assert!(!hits.is_empty());
        let md = store.export_session_markdown(1).unwrap();
        assert!(md.contains("傅里叶变换"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
