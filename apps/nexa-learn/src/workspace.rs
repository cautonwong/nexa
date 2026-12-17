//! GPUI LiveShellData & domain workspace controller for Nexa Learn.

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use nexa_sdk::core::InspectorCardData;
use nexa_sdk::gpui_host::{
    ContextualInspectorModel, InspectorField, InspectorFieldKind, InspectorSection, LiveActionSpec,
    LiveDataRow, LiveShellData,
};
use serde_json::json;

use crate::agent::{
    answer_side_question, discover_models, evaluate_learning_turn, generate_transfer_practice,
    load_api_key, plan_steps_for_goal, render_knowledge_graph_svg, save_api_key,
    test_provider_connection,
};
use crate::models::{
    AiConfig, AiProviderKind, AppSettingsSnapshot, LearningPhase, SessionKind, StepStatus,
    curated_models_for,
};
use crate::store::LearnStore;

pub struct LearnWorkspace {
    pub store: LearnStore,
    pub db_path: PathBuf,
    pub vault_path: PathBuf,
    pub web_url: String,
    pub ai_config: AiConfig,
    pub api_key: Option<String>,
    pub vault_backend: String,
    pub selected_session_id: Option<i64>,
    pub filter_kind: Option<SessionKind>,
    pub search_query: String,
    pub attached_paths: Vec<String>,
    pub status_note: String,
    pub log_lines: Vec<String>,
}

impl LearnWorkspace {
    pub fn open(
        db_path: PathBuf,
        vault_path: PathBuf,
        ai_config: AiConfig,
        web_url: String,
    ) -> Result<Self> {
        let store = LearnStore::open(&db_path)?;
        let (api_key, vault_backend) = load_api_key(&vault_path);
        let mut ai_config = ai_config;
        if let Ok(profiles) = store.list_provider_profiles() {
            if let Some(active) = profiles.into_iter().find(|p| p.is_active) {
                ai_config.provider = active.provider;
                ai_config.base_url = active.base_url;
                ai_config.model = active.model;
                ai_config.cli_binary = active.cli_binary;
                ai_config.custom_headers_json = active.custom_headers_json;
                ai_config.available_models = curated_models_for(active.provider);
                ai_config.enabled = store.get_ai_enabled(active.provider != AiProviderKind::LocalZeroToken);
            }
        }
        let first_id = store.list_sessions(None, "")?.first().map(|s| s.id);
        let mut ws = Self {
            store,
            db_path,
            vault_path,
            web_url,
            ai_config,
            api_key,
            vault_backend,
            selected_session_id: first_id,
            filter_kind: None,
            search_query: String::new(),
            attached_paths: Vec::new(),
            status_note: "就绪 · 本地 0-Token 引擎、持久化知识图谱与 5 大内置插件已加载".into(),
            log_lines: Vec::new(),
        };
        ws.push_log(format!("DB: {}", ws.db_path.display()));
        ws.push_log(format!("Web Canvas & Settings: {}", ws.web_url));
        Ok(ws)
    }

    pub fn push_log(&mut self, line: String) {
        self.log_lines.push(line);
        if self.log_lines.len() > 40 {
            let drain = self.log_lines.len() - 40;
            self.log_lines.drain(0..drain);
        }
    }

    pub fn set_api_key(&mut self, key: String) -> Result<String> {
        let trimmed = key.trim().to_string();
        if trimmed.is_empty() {
            return Err(anyhow!("API Key 不能为空"));
        }
        let backend = save_api_key(&self.vault_path, &trimmed)?;
        self.vault_backend = backend.clone();
        self.api_key = Some(trimmed);
        let msg = format!("API Key 已加密存入保险库（后端：{backend}）");
        self.status_note = msg.clone();
        self.push_log(msg.clone());
        Ok(msg)
    }

    pub fn settings_snapshot(&self) -> AppSettingsSnapshot {
        AppSettingsSnapshot {
            ai: self.ai_config.clone(),
            api_key_configured: self.api_key.as_ref().is_some_and(|k| !k.trim().is_empty()),
            vault_backend: self.vault_backend.clone(),
            providers: self.store.list_provider_profiles().unwrap_or_default(),
            prompts: self.store.list_prompt_overrides().unwrap_or_default(),
            stt: self.store.get_stt_config(),
            theme: self.store.get_theme_config(),
            graph_render: self.store.get_graph_render_settings(),
            plugins: self.store.list_plugins().unwrap_or_default(),
        }
    }

    pub fn cycle_provider(&mut self) -> String {
        let order = [
            AiProviderKind::LocalZeroToken,
            AiProviderKind::AnthropicClaude,
            AiProviderKind::OpenAiCompat,
            AiProviderKind::GoogleGemini,
            AiProviderKind::OllamaLocal,
            AiProviderKind::ClaudeCodeCli,
        ];
        let idx = order.iter().position(|p| *p == self.ai_config.provider).unwrap_or(0);
        let next = order[(idx + 1) % order.len()];
        self.ai_config.provider = next;
        self.ai_config.enabled = next != AiProviderKind::LocalZeroToken;
        self.ai_config.available_models = curated_models_for(next);
        if let Some(m) = self.ai_config.available_models.first() {
            self.ai_config.model = m.clone();
        }
        self.ai_config.base_url = match next {
            AiProviderKind::AnthropicClaude => "https://api.anthropic.com/v1".into(),
            AiProviderKind::OpenAiCompat => "https://api.openai.com/v1".into(),
            AiProviderKind::GoogleGemini => "https://generativelanguage.googleapis.com/v1beta/openai".into(),
            AiProviderKind::OllamaLocal => "http://127.0.0.1:11434/v1".into(),
            AiProviderKind::LocalZeroToken | AiProviderKind::ClaudeCodeCli => String::new(),
        };
        self.status_note = format!("已切换接入模式：{}（{}）", next.display_name(), self.ai_config.model);
        self.push_log(self.status_note.clone());
        self.status_note.clone()
    }

    pub fn test_active_provider(&mut self) -> String {
        let msg = test_provider_connection(&self.ai_config, self.api_key.as_deref());
        self.status_note = msg.clone();
        self.push_log(msg.clone());
        msg
    }

    pub fn active_session_id(&mut self) -> Result<i64> {
        if let Some(id) = self.selected_session_id {
            if self.store.get_session(id)?.is_some() {
                return Ok(id);
            }
        }
        let all = self.store.list_sessions(None, "")?;
        let first = all
            .first()
            .map(|s| s.id)
            .ok_or_else(|| anyhow!("no learning sessions available"))?;
        self.selected_session_id = Some(first);
        Ok(first)
    }

    pub fn select_next_session(&mut self) -> Result<String> {
        let list = self.store.list_sessions(self.filter_kind, "")?;
        if list.is_empty() {
            return Ok("当前筛选下无课程".into());
        }
        let cur = self
            .selected_session_id
            .and_then(|id| list.iter().position(|s| s.id == id))
            .unwrap_or(0);
        let next = &list[(cur + 1) % list.len()];
        self.selected_session_id = Some(next.id);
        self.status_note = format!("已切换课程 #{} · {}", next.id, next.title);
        Ok(self.status_note.clone())
    }

    pub fn create_new_lesson(&mut self, goal_text: &str) -> Result<String> {
        let goal = if goal_text.trim().is_empty() {
            "理解贝叶斯推断为何等价于先验与似然的加权更新"
        } else {
            goal_text.trim()
        };
        let title: String = goal.chars().take(36).collect();
        let sid = self.store.create_session(&title, goal, SessionKind::Teaching)?;
        for (idx, (phase, stitle, pred, expl, chk)) in plan_steps_for_goal(goal).into_iter().enumerate() {
            let st = if idx == 0 { StepStatus::Active } else { StepStatus::Pending };
            self.store
                .add_step(sid, (idx + 1) as i64, phase, &stitle, &pred, &expl, &chk, st)?;
        }
        self.selected_session_id = Some(sid);
        self.status_note = format!("已新建课程 #{sid}（Measure → Plan → Teach → Practice）");
        self.push_log(self.status_note.clone());
        Ok(self.status_note.clone())
    }

    pub fn submit_thinking(&mut self, raw_input: &str, confidence: u8) -> Result<String> {
        let sid = self.active_session_id()?;
        let sess = self
            .store
            .get_session(sid)?
            .ok_or_else(|| anyhow!("session #{sid} not found"))?;
        let steps = self.store.list_steps(sid)?;
        let active = steps
            .iter()
            .find(|s| matches!(s.status, StepStatus::Active | StepStatus::Repairing))
            .or_else(|| steps.first())
            .ok_or_else(|| anyhow!("session #{sid} has no lesson steps"))?;

        let text = if raw_input.trim().is_empty() {
            "复指数信号经过线性时不变系统后频率不变，仅缩放幅值并移相"
        } else {
            raw_input.trim()
        };
        let prompts = self.store.list_prompt_overrides().unwrap_or_default();
        let outcome = evaluate_learning_turn(
            &self.ai_config,
            self.api_key.as_deref(),
            &prompts,
            &sess,
            active,
            text,
            text,
            confidence,
            &self.attached_paths,
        );
        self.store.record_turn(
            sid,
            Some(active.id),
            text,
            text,
            confidence,
            &outcome.feedback,
            outcome.needs_repair,
            &self.attached_paths,
            outcome.tokens_used,
        )?;
        if outcome.needs_repair {
            self.store.update_step_status(active.id, StepStatus::Repairing)?;
            self.status_note = format!("触发概念修复（置信度 {confidence}/5）· 请先巩固当前步骤");
        } else {
            self.store.update_step_status(active.id, StepStatus::Verified)?;
            if let Some(next_step) = steps.iter().find(|s| s.ord > active.ord && s.status == StepStatus::Pending) {
                self.store.update_step_status(next_step.id, StepStatus::Active)?;
            }
            if let Some(claim) = outcome.extracted_claim {
                let nid = self.store.add_proposition(&claim, "learned", confidence, Some(sid))?;
                let g = self.store.knowledge_graph()?;
                if let Some(prev) = g.nodes.iter().rev().find(|n| n.id != nid) {
                    self.store.add_edge(prev.id, nid, "premise_of")?;
                }
            }
            let new_mastery = (sess.mastery_pct + 25).min(100);
            let next_phase = if new_mastery >= 100 {
                LearningPhase::Mastered
            } else {
                sess.phase.next()
            };
            self.store.update_session_progress(
                sid,
                next_phase,
                new_mastery,
                outcome.tokens_used,
                outcome.cost_usd,
            )?;
            self.status_note = format!(
                "步骤 #{} 验证通过 · 掌握度 {new_mastery}% · 已写入知识图谱",
                active.ord
            );
        }
        self.push_log(self.status_note.clone());
        Ok(self.status_note.clone())
    }

    pub fn ask_side(&mut self, question: &str) -> Result<String> {
        let sid = self.active_session_id()?;
        let sess = self
            .store
            .get_session(sid)?
            .ok_or_else(|| anyhow!("session #{sid} not found"))?;
        let steps = self.store.list_steps(sid)?;
        let active = steps.iter().find(|s| s.status == StepStatus::Active);
        let q = if question.trim().is_empty() {
            "这一步的物理直觉在边界条件下会失效吗？"
        } else {
            question.trim()
        };
        let prompts = self.store.list_prompt_overrides().unwrap_or_default();
        let (ans, tok, cost) = answer_side_question(&self.ai_config, self.api_key.as_deref(), &prompts, &sess, active, q);
        self.store.add_side_question(sid, active.map(|s| s.id), q, &ans)?;
        if tok > 0 {
            self.store
                .update_session_progress(sid, sess.phase, sess.mastery_pct, tok, cost)?;
        }
        self.status_note = format!("侧边追问已记录（Session #{sid}）");
        self.push_log(self.status_note.clone());
        Ok(self.status_note.clone())
    }

    pub fn generate_practice_from_graph(&mut self) -> Result<String> {
        let g = self.store.knowledge_graph()?;
        let (title, prompt, expl, chk) = generate_transfer_practice(&g);
        let sid = self.store.create_session(&title, &expl, SessionKind::Practice)?;
        self.store
            .add_step(sid, 1, LearningPhase::Practice, &title, &prompt, &expl, &chk, StepStatus::Active)?;
        self.selected_session_id = Some(sid);
        self.status_note = format!("已从知识图谱生成迁移练习 #{sid}");
        self.push_log(self.status_note.clone());
        Ok(self.status_note.clone())
    }

    pub fn export_graph_svg(&mut self) -> Result<PathBuf> {
        let g = self.store.knowledge_graph()?;
        let a = self.store.analytics()?;
        let rs = self.store.get_graph_render_settings();
        let badge = format!("{} tok · ${:.4}", a.total_tokens, a.estimated_cost_usd);
        let svg = render_knowledge_graph_svg(&g, &badge, &rs);
        let out_dir = std::env::temp_dir().join("nexa-learn");
        let _ = std::fs::create_dir_all(&out_dir);
        let path = out_dir.join("nexa-learn-knowledge-graph.svg");
        std::fs::write(&path, svg)?;
        self.status_note = format!("已导出知识图谱 SVG: {}", path.display());
        self.push_log(self.status_note.clone());
        Ok(path)
    }

    pub fn refresh_models(&mut self) -> String {
        match discover_models(&self.ai_config, self.api_key.as_deref()) {
            Ok(list) => {
                if let Some(first) = list.first() {
                    self.ai_config.model = first.clone();
                }
                let n = list.len();
                self.ai_config.available_models = list;
                self.status_note = format!("已拉取 {n} 个模型（当前：{}）", self.ai_config.model);
                self.status_note.clone()
            }
            Err(e) => {
                self.status_note = format!("拉取模型失败（保持本地 0-Token）：{e}");
                self.status_note.clone()
            }
        }
    }

    pub fn build_live_shell_data(&mut self) -> LiveShellData {
        let sessions = self
            .store
            .list_sessions(self.filter_kind, &self.search_query)
            .unwrap_or_default();
        let active_id = self
            .selected_session_id
            .filter(|id| sessions.iter().any(|s| s.id == *id))
            .or_else(|| sessions.first().map(|s| s.id));
        self.selected_session_id = active_id;
        let selected_row = active_id.and_then(|id| sessions.iter().position(|s| s.id == id));

        let rows: Vec<LiveDataRow> = sessions
            .iter()
            .map(|s| LiveDataRow {
                key: format!("#{}", s.id),
                label: s.title.clone(),
                value: format!("{} · 掌握 {}%", s.phase.label_zh(), s.mastery_pct),
                tag: Some(format!("{} · {}/{}", s.kind.label_zh(), s.verified_steps, s.step_count)),
                highlight: s.phase == LearningPhase::Measure || s.mastery_pct < 50,
            })
            .collect();

        let analytics = self.store.analytics().ok();
        let graph = self.store.knowledge_graph().ok();
        let mut inspector_cards = Vec::new();
        let mut contextual_inspector = None;

        if let Some(sid) = active_id {
            if let Ok(Some(sess)) = self.store.get_session(sid) {
                let steps = self.store.list_steps(sid).unwrap_or_default();
                let turns = self.store.list_turns(sid).unwrap_or_default();
                let side_qs = self.store.list_side_questions(sid).unwrap_or_default();
                let active_step = steps
                    .iter()
                    .find(|s| matches!(s.status, StepStatus::Active | StepStatus::Repairing))
                    .or_else(|| steps.first());

                let mut fields = vec![
                    InspectorField {
                        label: "当前阶段".into(),
                        value: sess.phase.label_zh().into(),
                        kind: InspectorFieldKind::Badge,
                    },
                    InspectorField {
                        label: "掌握进度".into(),
                        value: format!("{}% ({}/{})", sess.mastery_pct, sess.verified_steps, sess.step_count),
                        kind: InspectorFieldKind::NumericTabular,
                    },
                    InspectorField {
                        label: "模型引擎".into(),
                        value: format!("{} · {}", self.ai_config.provider.display_name(), self.ai_config.model),
                        kind: InspectorFieldKind::Text,
                    },
                ];
                if let Some(st) = active_step {
                    fields.push(InspectorField {
                        label: "预测引导".into(),
                        value: st.prediction_prompt.clone(),
                        kind: InspectorFieldKind::Text,
                    });
                    fields.push(InspectorField {
                        label: "检验问题".into(),
                        value: st.check_question.clone(),
                        kind: InspectorFieldKind::Text,
                    });
                }

                contextual_inspector = Some(ContextualInspectorModel {
                    title: sess.title.clone(),
                    subtitle: sess.goal.clone(),
                    sections: vec![InspectorSection {
                        title: "Measure → Plan → Teach → Practice".into(),
                        fields,
                    }],
                    cli_equivalent: format!(
                        "nexa-learn --session {} --think \"你的推理过程\" --confidence 4",
                        sess.id
                    ),
                    json_payload: json!({
                        "session_id": sess.id,
                        "phase": sess.phase.as_str(),
                        "mastery_pct": sess.mastery_pct,
                        "provider": self.ai_config.provider.as_str(),
                        "model": self.ai_config.model,
                    }),
                });

                inspector_cards.push(InspectorCardData {
                    id: "steps".into(),
                    title: "课程步骤地图".into(),
                    badge: format!("{} 步", steps.len()),
                    priority: 10,
                    rows: steps
                        .iter()
                        .map(|st| (format!("#{} {}", st.ord, st.phase.label_zh()), format!("{} [{}]", st.title, st.status.badge())))
                        .collect(),
                });

                if !turns.is_empty() {
                    inspector_cards.push(InspectorCardData {
                        id: "turns".into(),
                        title: "最近思考轨迹".into(),
                        badge: format!("{} 轮", turns.len()),
                        priority: 20,
                        rows: turns
                            .iter()
                            .take(3)
                            .map(|t| (format!("置信 {}/5", t.confidence), t.ai_feedback.clone()))
                            .collect(),
                    });
                }

                if !side_qs.is_empty() {
                    inspector_cards.push(InspectorCardData {
                        id: "side_questions".into(),
                        title: "侧边追问记录".into(),
                        badge: format!("{} 条", side_qs.len()),
                        priority: 30,
                        rows: side_qs
                            .iter()
                            .take(3)
                            .map(|q| (q.question.clone(), q.answer.clone()))
                            .collect(),
                    });
                }
            }
        }

        if let Some(g) = graph {
            inspector_cards.push(InspectorCardData {
                id: "knowledge_graph".into(),
                title: "持久化知识图谱".into(),
                badge: format!("{} 命题 · {} 边", g.nodes.len(), g.edges.len()),
                priority: 40,
                rows: g
                    .nodes
                    .iter()
                    .rev()
                    .take(5)
                    .map(|n| (format!("P#{} [{}]", n.id, n.domain), n.claim.clone()))
                    .collect(),
            });
        }

        let status_badge = match analytics {
            Some(a) => format!(
                "{} 命题 · {} 闪卡 · {} tok · ${:.4}",
                a.total_propositions, a.due_flashcards, a.total_tokens, a.estimated_cost_usd
            ),
            None => "本地 0-Token".into(),
        };

        LiveShellData {
            header_subtitle: self.status_note.clone(),
            status_badge,
            rows,
            selected_row,
            inspector_cards,
            contextual_inspector,
            connection_target: self.web_url.clone(),
            tab_titles: vec![
                "学习画布".into(),
                "知识图谱".into(),
                "闪卡与代码".into(),
                "模型设置".into(),
            ],
            actions: vec![
                LiveActionSpec { id: "submit_turn".into(), label: "提交思考".into(), primary: true },
                LiveActionSpec { id: "side_question".into(), label: "侧边追问".into(), primary: false },
                LiveActionSpec { id: "open_web".into(), label: "完整画布与设置".into(), primary: false },
                LiveActionSpec { id: "new_lesson".into(), label: "新建课程".into(), primary: false },
                LiveActionSpec { id: "gen_practice".into(), label: "图谱出题".into(), primary: false },
                LiveActionSpec { id: "export_svg".into(), label: "导出图谱".into(), primary: false },
                LiveActionSpec { id: "cycle_provider".into(), label: format!("接入: {}", self.ai_config.provider.display_name()), primary: false },
                LiveActionSpec { id: "test_provider".into(), label: "测试模型/CLI".into(), primary: false },
                LiveActionSpec { id: "fetch_models".into(), label: "拉取模型".into(), primary: false },
                LiveActionSpec { id: "next_session".into(), label: "切换课程".into(), primary: false },
                LiveActionSpec { id: "filter_all".into(), label: "全部".into(), primary: false },
                LiveActionSpec { id: "filter_teaching".into(), label: "仅教学".into(), primary: false },
                LiveActionSpec { id: "filter_practice".into(), label: "仅练习".into(), primary: false },
            ],
            bottom_log_lines: self.log_lines.clone(),
            ..LiveShellData::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::now_unix;

    #[test]
    fn workspace_cycle_and_shell_data() {
        let dir = std::env::temp_dir().join(format!("nexa-learn-ws-{}", now_unix()));
        let mut ws = LearnWorkspace::open(
            dir.join("learn.db"),
            dir.join("vault"),
            AiConfig::default(),
            "http://127.0.0.1:8790".into(),
        )
        .unwrap();
        let msg = ws.submit_thinking("复指数经过线性时不变系统后仅缩放幅值并移相，绝不产生新频率", 5).unwrap();
        assert!(msg.contains("验证通过"));
        let prov = ws.cycle_provider();
        assert!(prov.contains("Anthropic Claude"));
        let shell = ws.build_live_shell_data();
        assert!(shell.is_populated());
        assert!(shell.contextual_inspector.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
