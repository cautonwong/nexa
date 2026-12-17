//! Pedagogical 4-stage Agent Harness, Multi-Provider AI (Official API Vault +
//! Custom OpenAI-Compatible + Ollama + Claude Code CLI Bridge), Bring-Your-Files
//! read-only inspector, Flashcard generator, and XML-safe Knowledge Graph SVG renderer.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{Result, anyhow};
use nexa_sdk::os::{OsKeyringBridge, SecretStore, http_request};
use serde_json::{Value, json};

use crate::models::{
    AiConfig, AiProviderKind, GraphRenderSettings, KnowledgeGraph, LearningPhase, LearningSession,
    LessonStep, PromptOverride, curated_models_for,
};

const KEYRING_SERVICE: &str = "com.nexa.learn.ai";
const KEYRING_ACCOUNT: &str = "default_api_key";

pub fn save_api_key(vault_path: &Path, key: &str) -> Result<String> {
    let keyring = OsKeyringBridge::open(vault_path, KEYRING_SERVICE)?;
    let backend = format!("{:?}", keyring.backend());
    keyring
        .set_secret(KEYRING_SERVICE, KEYRING_ACCOUNT, key.trim())
        .map_err(|e| anyhow!("保存 API Key 到加密保险库失败: {e}"))?;
    Ok(backend)
}

pub fn load_api_key(vault_path: &Path) -> (Option<String>, String) {
    if let Ok(keyring) = OsKeyringBridge::open(vault_path, KEYRING_SERVICE) {
        let backend = format!("{:?}", keyring.backend());
        if let Ok(secret) = keyring.get_secret(KEYRING_SERVICE, KEYRING_ACCOUNT) {
            if !secret.trim().is_empty() {
                return (Some(secret), backend);
            }
        }
        return (None, backend);
    }
    (None, "none".into())
}

pub struct TurnEvaluation {
    pub feedback: String,
    pub needs_repair: bool,
    pub extracted_claim: Option<String>,
    pub tokens_used: usize,
    pub cost_usd: f64,
}

pub fn plan_steps_for_goal(goal: &str) -> Vec<(LearningPhase, String, String, String, String)> {
    let topic: String = goal.chars().take(28).collect();
    vec![
        (
            LearningPhase::Measure,
            format!("摸底：{topic} 的直觉边界"),
            format!("围绕「{topic}」，先凭直觉预测在极端边界条件下会发生什么？请写出你的猜测和理由。"),
            format!("这一步用于暴露前概念：在「{topic}」中，直觉往往会在非线性或离散边界处与真实机制分叉。"),
            "如果你只改一个控制变量，结果会单调变化还是出现相变/拐点？".into(),
        ),
        (
            LearningPhase::Plan,
            format!("路径：拆解 {topic} 核心机制"),
            "把目标拆成「守恒/不变量 → 关键变换 → 失效边界」三步，你认为哪一步最容易出错？".into(),
            format!("我们按「定义不变量 → 构造反例 → 推导核心关系」推进「{topic}」，每步验证通过后再前进。"),
            "哪一个前提一旦不成立，整个推导就会坍塌？".into(),
        ),
        (
            LearningPhase::Teach,
            format!("精讲：{topic} 底层推理链"),
            "先用自己的话写出核心因果链（不要背诵术语），并标定 1–5 的置信度。".into(),
            format!("核心机制在于把「{topic}」中的局部作用累积为全局不变量，所有公式都是该守恒律的代数表达。"),
            "你能举一个日常生活中同构但不叫这个名字的例子吗？".into(),
        ),
        (
            LearningPhase::Practice,
            format!("迁移：{topic} 无标签实战"),
            "面对一个未标注章节的新情境，你会如何识别它属于同一类问题并给出定量判断？".into(),
            "真正的掌握体现在剥离教科书提示后，仍能从第一性原理定位主导约束并验证边界。".into(),
            "如果题目把其中一个隐含假设反过来，你的结论要如何修正？".into(),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_learning_turn(
    cfg: &AiConfig,
    api_key: Option<&str>,
    prompts: &[PromptOverride],
    session: &LearningSession,
    step: &LessonStep,
    learner_input: &str,
    thinking_out_loud: &str,
    confidence: u8,
    attached_paths: &[String],
) -> TurnEvaluation {
    let uncertainty_markers = ["不确定", "猜", "不知道", "好像", "不太懂", "maybe", "guess", "unsure", "confused"];
    let lower = format!("{learner_input} {thinking_out_loud}").to_ascii_lowercase();
    let has_uncertainty = uncertainty_markers.iter().any(|m| lower.contains(m));
    let too_short = thinking_out_loud.trim().chars().count() < 8;
    let needs_repair = confidence <= 2 || has_uncertainty || too_short;

    if cfg.enabled && cfg.provider != AiProviderKind::LocalZeroToken {
        let role_key = match step.phase {
            LearningPhase::Measure => "prober",
            LearningPhase::Plan => "planner",
            LearningPhase::Practice => "practice",
            _ => "teacher",
        };
        let sys_override = prompts
            .iter()
            .find(|p| p.role_key == role_key)
            .map(|p| p.content.as_str())
            .unwrap_or("你是严格的苏格拉底式学习导师：先诊断学习者的思考过程与置信度，有误区先修复再推进。");

        let user_prompt = format!(
            "课程：{}\n目标：{}\n当前步骤：[{}] {}\n预测题：{}\n检验题：{}\n学习者思考过程：{}\n置信度：{}/5\n引用本地文件：{:?}\n请用中文给出 2-4 句精准反馈：{}",
            session.title,
            session.goal,
            step.phase.label_zh(),
            step.title,
            step.prediction_prompt,
            step.check_question,
            thinking_out_loud,
            confidence,
            attached_paths,
            if needs_repair {
                "检测到置信度偏低或存在不确定性，请先指出思维断层并给出一个微型反例引导修复，不要直接推进下一步。"
            } else {
                "若推理成立，请肯定核心洞察并提炼一条可写入知识图谱的命题。"
            }
        );

        if let Ok((text, tok)) = call_ai_provider(cfg, api_key, sys_override, &user_prompt) {
            let cost = estimate_cost_usd(cfg.provider, tok);
            return TurnEvaluation {
                feedback: text,
                needs_repair,
                extracted_claim: if !needs_repair {
                    Some(extract_proposition_claim(step, thinking_out_loud))
                } else {
                    None
                },
                tokens_used: tok,
                cost_usd: cost,
            };
        }
    }

    let attach_note = if attached_paths.is_empty() {
        String::new()
    } else {
        format!("（已关联本地参考文件 {} 个，未复制原文件）", attached_paths.len())
    };

    if needs_repair {
        let feedback = format!(
            "[概念修复拦截 · 置信度 {confidence}/5] 你的思考过程里仍有不确定点，先不急着跳到下一步。回到「{}」的检验问题：{} —— 提示：{}{attach_note}",
            step.title, step.check_question, step.explanation
        );
        TurnEvaluation {
            feedback,
            needs_repair: true,
            extracted_claim: None,
            tokens_used: 0,
            cost_usd: 0.0,
        }
    } else {
        let claim = extract_proposition_claim(step, thinking_out_loud);
        let feedback = format!(
            "[验证通过 · 置信度 {confidence}/5] 推理链自洽。已将命题「{claim}」写入持久化知识图谱，并解锁下一学习节点。{attach_note}"
        );
        TurnEvaluation {
            feedback,
            needs_repair: false,
            extracted_claim: Some(claim),
            tokens_used: 0,
            cost_usd: 0.0,
        }
    }
}

fn extract_proposition_claim(step: &LessonStep, thinking: &str) -> String {
    let cleaned = thinking.trim().replace('\n', " ");
    if cleaned.chars().count() >= 12 {
        let clipped: String = cleaned.chars().take(68).collect();
        format!("{}：{}", step.title, clipped)
    } else {
        format!("{} — {}", step.title, step.explanation.chars().take(48).collect::<String>())
    }
}

pub fn answer_side_question(
    cfg: &AiConfig,
    api_key: Option<&str>,
    prompts: &[PromptOverride],
    session: &LearningSession,
    active_step: Option<&LessonStep>,
    question: &str,
) -> (String, usize, f64) {
    let step_ctx = active_step
        .map(|s| format!("[{}] {} — {}", s.phase.label_zh(), s.title, s.explanation))
        .unwrap_or_else(|| session.goal.clone());

    if cfg.enabled && cfg.provider != AiProviderKind::LocalZeroToken {
        let sys = prompts
            .iter()
            .find(|p| p.role_key == "side_chat")
            .map(|p| p.content.as_str())
            .unwrap_or("你是学习者的侧边追问导师，回答直击机制本质，不打断主线进度。");
        let user = format!("课程：{}\n当前步骤上下文：{}\n学习者侧边追问：{}\n请简洁清晰作答。", session.title, step_ctx, question);
        if let Ok((ans, tok)) = call_ai_provider(cfg, api_key, sys, &user) {
            return (ans, tok, estimate_cost_usd(cfg.provider, tok));
        }
    }

    let local = format!(
        "关于「{}」：在当前上下文（{}）中，关键在于区分“表面数值变化”与“底层不变量”。建议把你的追问代入极端边界（如趋近 0 或无穷大），就能立即看清前提何时失效。",
        question.trim(),
        active_step.map(|s| s.title.as_str()).unwrap_or(&session.title)
    );
    (local, 0, 0.0)
}

pub fn generate_transfer_practice(graph: &KnowledgeGraph) -> (String, String, String, String) {
    let n1 = graph.nodes.first().map(|n| n.claim.as_str()).unwrap_or("核心不变量约束");
    let n2 = graph.nodes.last().map(|n| n.claim.as_str()).unwrap_or("边界条件失效分析");
    (
        "跨主题无标签迁移挑战".into(),
        format!("不给章节提示：综合判断当「{n1}」与「{n2}」同时作用于一个真实工程系统时，哪个约束会最先触发失效？请写出推理过程。"),
        format!("本题由你的持久化知识图谱（{} 命题 · {} 推理边）自动合成，检验脱离章节标签后的真实迁移能力。", graph.nodes.len(), graph.edges.len()),
        "若将系统采样率或并发度翻倍，你的结论是否反转？说明理由。".into(),
    )
}

pub fn call_ai_provider(
    cfg: &AiConfig,
    api_key: Option<&str>,
    system_prompt: &str,
    user_prompt: &str,
) -> Result<(String, usize)> {
    match cfg.provider {
        AiProviderKind::LocalZeroToken => Err(anyhow!("当前为本地 0-Token 模式")),
        AiProviderKind::ClaudeCodeCli => call_claude_code_cli(cfg, system_prompt, user_prompt),
        AiProviderKind::AnthropicClaude => call_anthropic_api(cfg, api_key, system_prompt, user_prompt),
        AiProviderKind::OpenAiCompat | AiProviderKind::GoogleGemini | AiProviderKind::OllamaLocal => {
            call_openai_compat_api(cfg, api_key, system_prompt, user_prompt)
        }
    }
}

fn call_claude_code_cli(cfg: &AiConfig, system_prompt: &str, user_prompt: &str) -> Result<(String, usize)> {
    let bin = if cfg.cli_binary.trim().is_empty() {
        "claude"
    } else {
        cfg.cli_binary.trim()
    };
    let merged = format!("[System]\n{system_prompt}\n\n[User]\n{user_prompt}");
    let mut cmd = Command::new(bin);
    cmd.arg("-p").arg(&merged);
    if !cfg.model.trim().is_empty() && cfg.model != "claude-code-default" {
        cmd.arg("--model").arg(cfg.model.trim());
    }
    let output = cmd
        .output()
        .map_err(|e| anyhow!("启动本地 CLI `{bin}` 失败（请确认已安装并在 PATH 中）: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("CLI `{bin}` 返回非零状态: {}", err.trim()));
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        return Err(anyhow!("CLI `{bin}` 未返回文本输出"));
    }
    let approx_tokens = (merged.chars().count() + text.chars().count()) / 3;
    Ok((text, approx_tokens))
}

fn call_anthropic_api(
    cfg: &AiConfig,
    api_key: Option<&str>,
    system_prompt: &str,
    user_prompt: &str,
) -> Result<(String, usize)> {
    let key = api_key.filter(|k| !k.trim().is_empty()).ok_or_else(|| anyhow!("未配置 Anthropic API Key"))?;
    let url = format!("{}/messages", cfg.base_url.trim_end_matches('/'));
    let body = json!({
        "model": cfg.model,
        "max_tokens": cfg.max_output_tokens.max(256),
        "system": system_prompt,
        "messages": [{"role": "user", "content": user_prompt}]
    })
    .to_string();
    let headers = vec![
        ("content-type", "application/json".to_string()),
        ("x-api-key", key.to_string()),
        ("anthropic-version", "2023-06-01".to_string()),
    ];
    let (status, resp_body) = http_request("POST", &url, &headers, Some(&body), Duration::from_secs(30))?;
    if status >= 400 {
        return Err(anyhow!("Anthropic API HTTP {status}"));
    }
    let v: Value = serde_json::from_str(&resp_body)?;
    let text = v["content"][0]["text"].as_str().unwrap_or("").trim().to_string();
    let tok = (v["usage"]["input_tokens"].as_u64().unwrap_or(0)
        + v["usage"]["output_tokens"].as_u64().unwrap_or(0)) as usize;
    Ok((text, tok))
}

fn call_openai_compat_api(
    cfg: &AiConfig,
    api_key: Option<&str>,
    system_prompt: &str,
    user_prompt: &str,
) -> Result<(String, usize)> {
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let body = json!({
        "model": cfg.model,
        "max_tokens": cfg.max_output_tokens.max(256),
        "messages": [
            {"role": "system", "content": system_prompt},
            {"role": "user", "content": user_prompt}
        ]
    })
    .to_string();
    let mut owned_headers = vec![("content-type".to_string(), "application/json".to_string())];
    if let Some(k) = api_key.filter(|k| !k.trim().is_empty()) {
        owned_headers.push(("authorization".to_string(), format!("Bearer {k}")));
    }
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&cfg.custom_headers_json) {
        for (hk, hv) in map {
            if let Some(sv) = hv.as_str() {
                owned_headers.push((hk, sv.to_string()));
            }
        }
    }
    let headers: Vec<(&str, String)> = owned_headers.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let (status, resp_body) = http_request("POST", &url, &headers, Some(&body), Duration::from_secs(30))?;
    if status >= 400 {
        return Err(anyhow!("OpenAI-Compat API HTTP {status}"));
    }
    let v: Value = serde_json::from_str(&resp_body)?;
    let text = v["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_string();
    let tok = v["usage"]["total_tokens"].as_u64().unwrap_or(0) as usize;
    Ok((text, tok))
}

pub fn discover_models(cfg: &AiConfig, api_key: Option<&str>) -> Result<Vec<String>> {
    match cfg.provider {
        AiProviderKind::LocalZeroToken | AiProviderKind::ClaudeCodeCli => {
            Ok(curated_models_for(cfg.provider))
        }
        AiProviderKind::AnthropicClaude => {
            let key = api_key.filter(|k| !k.trim().is_empty()).ok_or_else(|| anyhow!("请先在设置中保存 API Key"))?;
            let url = format!("{}/models", cfg.base_url.trim_end_matches('/'));
            let headers = vec![
                ("x-api-key", key.to_string()),
                ("anthropic-version", "2023-06-01".to_string()),
            ];
            let (status, resp_body) = http_request("GET", &url, &headers, None, Duration::from_secs(12))?;
            if status >= 400 {
                return Ok(curated_models_for(cfg.provider));
            }
            let v: Value = serde_json::from_str(&resp_body)?;
            let list: Vec<String> = v["data"]
                .as_array()
                .map(|arr| arr.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
                .unwrap_or_default();
            Ok(if list.is_empty() { curated_models_for(cfg.provider) } else { list })
        }
        AiProviderKind::OpenAiCompat | AiProviderKind::GoogleGemini | AiProviderKind::OllamaLocal => {
            let url = format!("{}/models", cfg.base_url.trim_end_matches('/'));
            let mut headers: Vec<(&str, String)> = Vec::new();
            if let Some(k) = api_key.filter(|k| !k.trim().is_empty()) {
                headers.push(("authorization", format!("Bearer {k}")));
            }
            let (status, resp_body) = http_request("GET", &url, &headers, None, Duration::from_secs(10))?;
            if status >= 400 {
                return Ok(curated_models_for(cfg.provider));
            }
            let v: Value = serde_json::from_str(&resp_body)?;
            let list: Vec<String> = v["data"]
                .as_array()
                .map(|arr| arr.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
                .unwrap_or_default();
            Ok(if list.is_empty() { curated_models_for(cfg.provider) } else { list })
        }
    }
}

pub fn test_provider_connection(cfg: &AiConfig, api_key: Option<&str>) -> String {
    match cfg.provider {
        AiProviderKind::LocalZeroToken => "本地 0-Token 引擎就绪（无需网络与密钥）".into(),
        AiProviderKind::ClaudeCodeCli => {
            let bin = if cfg.cli_binary.trim().is_empty() { "claude" } else { cfg.cli_binary.trim() };
            match Command::new(bin).arg("--version").output() {
                Ok(o) if o.status.success() => format!("CLI 桥接可用：{} ({})", bin, String::from_utf8_lossy(&o.stdout).trim()),
                Ok(o) => format!("CLI `{bin}` 返回错误码 {:?}", o.status.code()),
                Err(e) => format!("未检测到本地 CLI `{bin}`：{e}"),
            }
        }
        _ => match discover_models(cfg, api_key) {
            Ok(list) => format!("连接成功：检测到 {} 个可用模型（首选 {}）", list.len(), list.first().map(String::as_str).unwrap_or("-")),
            Err(e) => format!("连接失败：{e}"),
        },
    }
}

pub fn inspect_local_path(raw_path: &str, grep_query: Option<&str>) -> Result<Value> {
    let path = Path::new(raw_path.trim());
    if !path.exists() {
        return Err(anyhow!("路径不存在: {}", path.display()));
    }
    if path.is_dir() {
        let mut entries = Vec::new();
        for ent in std::fs::read_dir(path)?.flatten().take(40) {
            let meta = ent.metadata().ok();
            entries.push(json!({
                "name": ent.file_name().to_string_lossy(),
                "is_dir": meta.as_ref().is_some_and(|m| m.is_dir()),
                "bytes": meta.map(|m| m.len()).unwrap_or(0)
            }));
        }
        Ok(json!({ "kind": "dir", "path": raw_path, "entries": entries }))
    } else {
        let content = std::fs::read_to_string(path).unwrap_or_else(|_| "[二进制或非 UTF-8 文件，已仅保留路径引用]".into());
        let matches: Vec<String> = if let Some(q) = grep_query.filter(|s| !s.trim().is_empty()) {
            let ql = q.to_ascii_lowercase();
            content
                .lines()
                .enumerate()
                .filter(|(_, l)| l.to_ascii_lowercase().contains(&ql))
                .take(20)
                .map(|(i, l)| format!("L{}: {}", i + 1, l))
                .collect()
        } else {
            Vec::new()
        };
        let preview: String = content.chars().take(1200).collect();
        Ok(json!({
            "kind": "file",
            "path": raw_path,
            "preview": preview,
            "grep_matches": matches
        }))
    }
}

pub fn estimate_cost_usd(provider: AiProviderKind, total_tokens: usize) -> f64 {
    let rate_per_1k = match provider {
        AiProviderKind::LocalZeroToken | AiProviderKind::OllamaLocal | AiProviderKind::ClaudeCodeCli => 0.0,
        AiProviderKind::AnthropicClaude => 0.006,
        AiProviderKind::OpenAiCompat => 0.002,
        AiProviderKind::GoogleGemini => 0.001,
    };
    (total_tokens as f64 / 1000.0) * rate_per_1k
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn render_knowledge_graph_svg(
    graph: &KnowledgeGraph,
    badge: &str,
    settings: &GraphRenderSettings,
) -> String {
    let w = 960.0_f64;
    let h = 540.0_f64;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"100%\" height=\"100%\" fill=\"#0d1117\"/>\
         <text x=\"24\" y=\"34\" fill=\"#f0f6fc\" font-family=\"system-ui,sans-serif\" font-size=\"16\" font-weight=\"600\">Nexa Learn 持久化知识图谱</text>\
         <text x=\"24\" y=\"54\" fill=\"#8b949e\" font-family=\"system-ui,sans-serif\" font-size=\"12\">{} · 布局 {} · {} 命题 · {} 推理边</text>",
        xml_escape(badge),
        xml_escape(&settings.layout),
        graph.nodes.len(),
        graph.edges.len()
    );

    let mut coords: Vec<(i64, f64, f64)> = Vec::new();
    let count = graph.nodes.len().max(1);
    for (idx, node) in graph.nodes.iter().enumerate() {
        let (x, y) = if let (Some(px), Some(py)) = (node.pos_x, node.pos_y) {
            (px.clamp(60.0, w - 60.0), py.clamp(80.0, h - 50.0))
        } else if settings.layout == "radial" {
            let angle = (idx as f64 / count as f64) * std::f64::consts::TAU;
            (w * 0.5 + 300.0 * angle.cos(), h * 0.54 + 170.0 * angle.sin())
        } else {
            let col = idx % 3;
            let row = idx / 3;
            (170.0 + (col as f64) * 310.0, 130.0 + (row as f64) * 140.0)
        };
        coords.push((node.id, x, y));
    }

    for edge in &graph.edges {
        if let (Some(&(_, x1, y1)), Some(&(_, x2, y2))) = (
            coords.iter().find(|c| c.0 == edge.from_id),
            coords.iter().find(|c| c.0 == edge.to_id),
        ) {
            svg.push_str(&format!(
                "<line x1=\"{x1:.1}\" y1=\"{y1:.1}\" x2=\"{x2:.1}\" y2=\"{y2:.1}\" stroke=\"#38bdf8\" stroke-opacity=\"0.45\" stroke-width=\"1.6\"/>"
            ));
            if settings.show_edge_labels {
                let mx = (x1 + x2) * 0.5;
                let my = (y1 + y2) * 0.5 - 6.0;
                svg.push_str(&format!(
                    "<text x=\"{mx:.1}\" y=\"{my:.1}\" text-anchor=\"middle\" fill=\"#79c0ff\" font-family=\"monospace\" font-size=\"10\">{}</text>",
                    xml_escape(&edge.relation)
                ));
            }
        }
    }

    for (idx, node) in graph.nodes.iter().enumerate() {
        let (_, x, y) = coords[idx];
        let stroke = if node.confidence >= 4 { "#3fb950" } else if node.confidence == 3 { "#38bdf8" } else { "#d29922" };
        let label: String = node.claim.chars().take(22).collect();
        svg.push_str(&format!(
            "<g><rect x=\"{:.1}\" y=\"{:.1}\" width=\"230\" height=\"64\" rx=\"10\" fill=\"#161b22\" stroke=\"{stroke}\" stroke-width=\"{}\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" fill=\"#8b949e\" font-family=\"monospace\" font-size=\"10\">P#{} · {} · 置信 {}/5</text>\
             <text x=\"{:.1}\" y=\"{:.1}\" fill=\"#e6edf3\" font-family=\"system-ui,sans-serif\" font-size=\"12\">{}</text></g>",
            x - 115.0,
            y - 32.0,
            if settings.show_confidence_rings { "1.8" } else { "1.0" },
            x - 103.0,
            y - 10.0,
            node.id,
            xml_escape(&node.domain),
            node.confidence,
            x - 103.0,
            y + 14.0,
            xml_escape(&label)
        ));
    }

    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Proposition, ReasoningEdge};

    #[test]
    fn low_confidence_triggers_repair_and_svg_escapes_xml() {
        let cfg = AiConfig::default();
        let sess = LearningSession {
            id: 1, title: "Test".into(), goal: "Goal".into(), kind: crate::models::SessionKind::Teaching,
            phase: LearningPhase::Measure, mastery_pct: 0, total_tokens: 0, estimated_cost_usd: 0.0,
            dismissed: false, step_count: 1, verified_steps: 0, created_at: 0, updated_at: 0,
        };
        let step = LessonStep {
            id: 1, session_id: 1, ord: 1, phase: LearningPhase::Measure, title: "Step 1".into(),
            prediction_prompt: "Pred".into(), explanation: "Expl".into(), check_question: "Chk".into(),
            status: crate::models::StepStatus::Active,
        };
        let ev = evaluate_learning_turn(&cfg, None, &[], &sess, &step, "不确定", "我不太懂", 2, &[]);
        assert!(ev.needs_repair);

        let g = KnowledgeGraph {
            nodes: vec![Proposition {
                id: 1, claim: "A < B & C".into(), domain: "math".into(), confidence: 4,
                source_session_id: Some(1), pos_x: None, pos_y: None, created_at: 0,
            }],
            edges: vec![ReasoningEdge { id: 1, from_id: 1, to_id: 1, relation: "premise_of".into() }],
        };
        let svg = render_knowledge_graph_svg(&g, "0 tok", &GraphRenderSettings::default());
        assert!(svg.contains("A &lt; B &amp; C"));
    }
}
