//! Advanced LearnHarness parity helpers:
//! - Pure-Rust PDF text extractor (no external binary dependency)
//! - Bring-Your-Files unified inspector (ls / read / grep / recursive find / pdf)
//! - Plan Tree & Mermaid flowchart generator
//! - Interactive SVG Demo generator for Teach/Practice steps
//! - STT Whisper / Local HTTP audio transcription forwarder
//! - Default System Prompt templates for one-click reset

use std::path::Path;
use std::time::Duration;

use anyhow::{Result, anyhow};
use nexa_sdk::os::http_request;
use serde_json::{Value, json};

use crate::models::{LessonStep, SttConfig};

/// Pure-Rust best-effort PDF text extractor: extracts literal `(text)` strings
/// from uncompressed PDF streams / content objects plus page count metadata.
pub fn extract_pdf_text(path: &Path) -> Result<(usize, String)> {
    let bytes = std::fs::read(path)?;
    let raw = String::from_utf8_lossy(&bytes);
    let page_count = raw.matches("/Type /Page").count().saturating_sub(raw.matches("/Type /Pages").count()).max(1);

    let mut out = String::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    let mut in_paren = false;
    let mut escaped = false;
    let mut buf = String::new();

    while i < chars.len() {
        let ch = chars[i];
        if !in_paren {
            if ch == '(' {
                in_paren = true;
                buf.clear();
            }
        } else if escaped {
            match ch {
                'n' => buf.push('\n'),
                'r' => buf.push('\r'),
                't' => buf.push('\t'),
                other => buf.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == ')' {
            in_paren = false;
            let trimmed = buf.trim();
            if trimmed.chars().count() >= 4
                && trimmed.chars().all(|c| !c.is_control() || c == '\n' || c == '\t')
            {
                out.push_str(trimmed);
                out.push('\n');
                if out.len() > 16_000 {
                    break;
                }
            }
        } else {
            buf.push(ch);
        }
        i += 1;
    }

    if out.trim().is_empty() {
        out = format!("[PDF 共 {page_count} 页；检测到压缩流或扫描页，已保留路径引用供外部解析]");
    }
    Ok((page_count, out))
}

fn collect_find(root: &Path, query: &str, depth: usize, out: &mut Vec<String>) {
    if depth > 4 || out.len() >= 60 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    let ql = query.to_ascii_lowercase();
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        if ql.is_empty() || name.to_ascii_lowercase().contains(&ql) {
            out.push(p.to_string_lossy().to_string());
            if out.len() >= 60 {
                return;
            }
        }
        if p.is_dir() {
            collect_find(&p, query, depth + 1, out);
        }
    }
}

pub fn inspect_local_path_v2(
    raw_path: &str,
    mode: &str,
    query: Option<&str>,
) -> Result<Value> {
    let path = Path::new(raw_path.trim());
    if !path.exists() {
        return Err(anyhow!("路径不存在: {}", path.display()));
    }
    let q = query.unwrap_or("").trim();

    if mode == "find" || (path.is_dir() && !q.is_empty() && mode != "ls") {
        let mut found = Vec::new();
        collect_find(path, q, 0, &mut found);
        return Ok(json!({
            "kind": "find",
            "path": raw_path,
            "query": q,
            "matches": found
        }));
    }

    if mode == "pdf" || path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        let (pages, text) = extract_pdf_text(path)?;
        let preview: String = text.chars().take(1800).collect();
        return Ok(json!({
            "kind": "pdf",
            "path": raw_path,
            "pages": pages,
            "preview": preview
        }));
    }

    if path.is_dir() {
        let mut entries = Vec::new();
        for ent in std::fs::read_dir(path)?.flatten().take(50) {
            let meta = ent.metadata().ok();
            entries.push(json!({
                "name": ent.file_name().to_string_lossy(),
                "is_dir": meta.as_ref().is_some_and(|m| m.is_dir()),
                "bytes": meta.map(|m| m.len()).unwrap_or(0)
            }));
        }
        return Ok(json!({ "kind": "dir", "path": raw_path, "entries": entries }));
    }

    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|_| "[二进制或非 UTF-8 文件，已仅保留路径引用]".into());
    let grep_matches: Vec<String> = if !q.is_empty() {
        let ql = q.to_ascii_lowercase();
        content
            .lines()
            .enumerate()
            .filter(|(_, l)| l.to_ascii_lowercase().contains(&ql))
            .take(25)
            .map(|(i, l)| format!("L{}: {}", i + 1, l))
            .collect()
    } else {
        Vec::new()
    };
    let preview: String = content.chars().take(1500).collect();
    Ok(json!({
        "kind": "file",
        "path": raw_path,
        "preview": preview,
        "grep_matches": grep_matches
    }))
}

pub fn build_plan_tree(session_title: &str, steps: &[LessonStep]) -> Value {
    let mut mermaid = String::from("flowchart LR\n");
    let mut nodes = Vec::new();
    for (idx, st) in steps.iter().enumerate() {
        let nid = format!("S{}", st.ord);
        let safe_title = st.title.replace('"', "'");
        mermaid.push_str(&format!(
            "  {nid}[\"#{}. {} ({})\"]\n",
            st.ord,
            safe_title,
            st.status.badge()
        ));
        if idx > 0 {
            let prev = format!("S{}", steps[idx - 1].ord);
            mermaid.push_str(&format!("  {prev} --> {nid}\n"));
        }
        nodes.push(json!({
            "id": st.id,
            "ord": st.ord,
            "phase": st.phase.as_str(),
            "phase_zh": st.phase.label_zh(),
            "title": st.title,
            "status": st.status.as_str(),
            "status_badge": st.status.badge()
        }));
    }
    json!({
        "title": session_title,
        "mermaid": mermaid,
        "nodes": nodes
    })
}

pub fn build_interactive_demo(step_title: &str, param_freq: f64, param_gain: f64) -> Value {
    let freq = param_freq.clamp(0.5, 8.0);
    let gain = param_gain.clamp(0.2, 2.0);
    let mut pts_in = Vec::new();
    let mut pts_out = Vec::new();
    for i in 0..=80 {
        let t = i as f64 / 80.0;
        let x = 24.0 + t * 520.0;
        let y_in = 80.0 - 42.0 * (t * std::f64::consts::TAU * freq).sin();
        let y_out = 80.0 - (42.0 * gain).min(68.0) * (t * std::f64::consts::TAU * freq - 0.7).sin();
        pts_in.push(format!("{x:.1},{y_in:.1}"));
        pts_out.push(format!("{x:.1},{y_out:.1}"));
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 568 160\" width=\"100%\" height=\"160\">\
         <rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"#0b0f14\"/>\
         <line x1=\"24\" y1=\"80\" x2=\"544\" y2=\"80\" stroke=\"#263244\" stroke-dasharray=\"4 4\"/>\
         <polyline fill=\"none\" stroke=\"#8b949e\" stroke-width=\"1.6\" points=\"{}\"/>\
         <polyline fill=\"none\" stroke=\"#38bdf8\" stroke-width=\"2.2\" points=\"{}\"/>\
         <text x=\"24\" y=\"20\" fill=\"#e6edf3\" font-size=\"12\" font-family=\"monospace\">交互演示：f={freq:.1} Hz · |H(jω)|={gain:.2} · 频率不变仅缩放移相</text>\
         </svg>",
        pts_in.join(" "),
        pts_out.join(" ")
    );
    json!({
        "title": step_title,
        "freq": freq,
        "gain": gain,
        "svg": svg
    })
}

pub fn transcribe_audio_via_stt(
    stt: &SttConfig,
    api_key: Option<&str>,
    transcript_hint: Option<&str>,
    audio_base64: Option<&str>,
) -> Value {
    if let Some(hint) = transcript_hint.filter(|s| !s.trim().is_empty()) {
        return json!({
            "ok": true,
            "engine": stt.engine,
            "text": hint.trim()
        });
    }
    if stt.engine == "web_speech" {
        return json!({
            "ok": true,
            "engine": "web_speech",
            "text": "",
            "note": "当前使用浏览器 Web Speech API，请直接点击语音听写按钮实时转写"
        });
    }
    let endpoint = if stt.engine == "openai_whisper" {
        "https://api.openai.com/v1/audio/transcriptions"
    } else {
        stt.endpoint_url.trim()
    };
    let payload = json!({
        "model": stt.model,
        "language": stt.language,
        "audio_base64": audio_base64.unwrap_or("")
    })
    .to_string();
    let mut headers = vec![("content-type", "application/json".to_string())];
    if let Some(k) = api_key.filter(|k| !k.trim().is_empty()) {
        headers.push(("authorization", format!("Bearer {k}")));
    }
    match http_request("POST", endpoint, &headers, Some(&payload), Duration::from_secs(15)) {
        Ok((status, body)) if status < 400 => {
            let parsed: Value = serde_json::from_str(&body).unwrap_or_else(|_| json!({"text": body}));
            let text = parsed["text"].as_str().unwrap_or("").to_string();
            json!({ "ok": true, "engine": stt.engine, "text": text })
        }
        Ok((status, body)) => json!({
            "ok": false,
            "engine": stt.engine,
            "error": format!("STT HTTP {status}: {}", body.chars().take(160).collect::<String>())
        }),
        Err(e) => json!({
            "ok": false,
            "engine": stt.engine,
            "error": format!("连接 STT 端点 {endpoint} 失败：{e}")
        }),
    }
}

pub fn default_prompt_for_role(role_key: &str) -> (&'static str, &'static str) {
    match role_key {
        "prober" => ("Measure · 诊断摸底提示词", "先通过 1-2 个反直觉预测问题探测学习者现有心智模型，禁止提前剧透结论。"),
        "planner" => ("Plan · 路径规划提示词", "将目标拆解为 4 个递进验证节点，每个节点必须包含预测引导与迁移检验问题。"),
        "teacher" => ("Teach · 互动精讲提示词", "要求学习者先 Thinking-Out-Loud 并标定 1-5 置信度；若存在概念偏差或置信度 <=2，先修复再推进。"),
        "practice" => ("Practice · 无标签迁移题提示词", "从持久化知识图谱中抽取 2 条以上命题构造无章节标签的跨情境迁移题。"),
        "side_chat" => ("Side Chat · 侧边追问提示词", "紧扣当前步骤上下文回答支线疑问，先给直觉反例再给严格推导，不打断主线进度。"),
        _ => ("自定义提示词", "保持严谨、清晰、基于第一性原理的苏格拉底式引导。"),
    }
}
