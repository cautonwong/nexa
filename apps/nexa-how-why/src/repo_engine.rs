//! Instant local `/how` and `/why` codebase & Git archaeology engine.
//!
//! Runs locally in milliseconds so the right-hand visual canvas populates immediately on
//! every user query (0 LLM tokens required for the first paint), and prepares an
//! ultra-compact pruned context slice when an AI endpoint is configured.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::tokens::{estimate_tokens, prune_code_context};

/// The ONLY two cognitive modes supported by `nexa-how-why` (Lauren Tan `pstack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryMode {
    How,
    Why,
    Arch,
}

impl QueryMode {
    pub fn as_slash(self) -> &'static str {
        match self {
            Self::How => "/how",
            Self::Why => "/why",
            Self::Arch => "/arch",
        }
    }
}

/// Auto-routes a user prompt to `/how` or `/why` based on explicit prefix or phrasing.
pub fn parse_query_mode(input: &str) -> (QueryMode, String) {
    let trimmed = input.trim();
    if let Some(rest) = trimmed.strip_prefix("/arch") {
        return (QueryMode::Arch, rest.trim().to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("/why") {
        return (QueryMode::Why, rest.trim().to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("/how") {
        return (QueryMode::How, rest.trim().to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("依赖")
        || lower.contains("clean architecture")
        || lower.contains("ddd")
        || lower.contains("dip")
        || lower.contains("消费者定接口")
        || lower.contains("dependency graph")
    {
        return (QueryMode::Arch, trimmed.to_string());
    }
    if lower.starts_with("why ")
        || lower.contains("为什么")
        || lower.contains("为何")
        || lower.contains("rationale")
        || lower.contains("tradeoff")
    {
        (QueryMode::Why, trimmed.to_string())
    } else {
        (QueryMode::How, trimmed.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeAnchor {
    pub file: String,
    pub line: usize,
    pub symbol: String,
    pub layer: String,
    pub snippet: String,
    #[serde(default)]
    pub excerpt: String,
    pub score: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitCommitEvent {
    pub sha: String,
    pub date: String,
    pub author: String,
    pub subject: String,
    pub pr_number: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceSourceStatus {
    pub category: String,
    pub icon: String,
    pub status: String, // "HIT", "EMPTY", "NOT_CONNECTED"
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeConstraints {
    pub preserve: Vec<String>,
    pub change: Vec<String>,
    pub avoid: Vec<String>,
    pub risk: Vec<String>,
}

/// Unified structured visual report rendered on the right-hand canvas.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HowWhyReport {
    pub mode: QueryMode,
    pub query: String,
    pub repo_path: String,
    pub repo_head_sha: String,
    pub elapsed_ms: f64,
    pub ai_enriched: bool,
    pub from_cache: bool,
    pub raw_context_tokens: usize,
    pub pruned_context_tokens: usize,
    pub pruned_context: String,
    pub anchors: Vec<CodeAnchor>,
    pub layer_counts: Vec<(String, usize)>,
    // `/how` 5-section mental model
    pub overview: String,
    pub key_concepts: Vec<String>,
    pub how_it_works: Vec<String>,
    pub where_things_live: Vec<String>,
    pub gotchas: Vec<String>,
    // `/why` code archaeology + epistemic separation
    pub timeline: Vec<GitCommitEvent>,
    pub sources_consulted: Vec<EvidenceSourceStatus>,
    pub what_we_found: Vec<String>,
    pub reasonable_inferences: Vec<String>,
    pub competing_hypotheses: Vec<String>,
    pub what_we_dont_know: Vec<String>,
    pub constraints: ChangeConstraints,
}

/// Executes an instant local `/how` or `/why` investigation on `repo_root`.
pub fn analyze_local_repo(
    repo_root: &Path,
    mode: QueryMode,
    query: &str,
    max_context_tokens: usize,
) -> Result<HowWhyReport> {
    let started = Instant::now();
    let head_sha = read_git_head(repo_root).unwrap_or_else(|| "no-git".into());
    let keywords = extract_keywords(query);

    let mut files = Vec::new();
    collect_source_files(repo_root, repo_root, &mut files, 0, 1200);

    let mut anchors: Vec<CodeAnchor> = Vec::new();
    let mut layer_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut defensive_hits: Vec<String> = Vec::new();
    let mut doc_hits: Vec<String> = Vec::new();

    let query_mentions_test = keywords.iter().any(|k| k.contains("test"));
    for rel in &files {
        let layer = infer_layer(rel);
        *layer_map.entry(layer.clone()).or_insert(0) += 1;

        let lower_path = rel.to_ascii_lowercase();
        if !query_mentions_test
            && (lower_path.contains("/tests/")
                || lower_path.ends_with("_test.rs")
                || lower_path.ends_with("_test.c")
                || lower_path.ends_with("_test.cpp"))
        {
            continue;
        }
        let path_score: usize = keywords
            .iter()
            .filter(|kw| lower_path.contains(kw.as_str()))
            .count()
            * 5;
        let is_doc_or_example = lower_path.starts_with("docs/")
            || lower_path.contains("/docs/")
            || lower_path.starts_with("examples/")
            || lower_path.contains("/examples/")
            || (!query_mentions_test
                && (lower_path.starts_with("test/") || lower_path.contains("/test/")));
        let is_core_impl = lower_path.starts_with("src/")
            || lower_path.contains("/src/")
            || lower_path.starts_with("include/")
            || lower_path.contains("/include/");

        let full = repo_root.join(rel);
        let Ok(content) = fs::read_to_string(&full) else {
            continue;
        };

        if lower_path.ends_with(".md") {
            let doc_matches = keywords
                .iter()
                .filter(|kw| content.to_ascii_lowercase().contains(kw.as_str()))
                .count();
            if doc_matches > 0 && doc_hits.len() < 5 {
                doc_hits.push(format!("{rel} ({doc_matches} keyword hits)"));
            }
            continue;
        }

        let mut file_best: Option<CodeAnchor> = None;
        for (idx, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if !query_mentions_test && trimmed.starts_with("#[cfg(test)]") {
                break;
            }
            let sym = extract_symbol_name(trimmed);
            let lower_line = trimmed.to_ascii_lowercase();
            let kw_hits: usize = keywords
                .iter()
                .filter(|kw| lower_line.contains(kw.as_str()))
                .count();

            if kw_hits > 0 && is_defensive_line(&lower_line) && defensive_hits.len() < 6 {
                defensive_hits.push(format!("{rel}:{} — {}", idx + 1, truncate_chars(trimmed, 76)));
            }

            let exact_sym_boost = sym
                .as_ref()
                .map(|s| {
                    let ls = s.to_ascii_lowercase();
                    if keywords.iter().any(|kw| ls == *kw || ls.contains(kw.as_str())) {
                        12
                    } else {
                        2
                    }
                })
                .unwrap_or(0);
            let raw_score = path_score + kw_hits * 4 + exact_sym_boost;
            let score = if raw_score == 0 {
                0
            } else if is_doc_or_example {
                (raw_score / 3).max(1)
            } else if is_core_impl && exact_sym_boost >= 12 {
                raw_score + 10
            } else if is_core_impl {
                raw_score + 3
            } else {
                raw_score
            };
            if score == 0 || (keywords.is_empty() && sym.is_none()) {
                continue;
            }
            if score > file_best.as_ref().map(|a| a.score).unwrap_or(0) {
                let excerpt = extract_code_excerpt(&content, idx, 10);
                file_best = Some(CodeAnchor {
                    file: rel.clone(),
                    line: idx + 1,
                    symbol: sym.unwrap_or_else(|| {
                        let fname = rel.rsplit('/').next().unwrap_or(&rel);
                        format!("{fname}:{}", idx + 1)
                    }),
                    layer: layer.clone(),
                    snippet: truncate_chars(trimmed, 110),
                    excerpt,
                    score,
                });
            }
        }
        if let Some(anchor) = file_best {
            anchors.push(anchor);
        }
    }

    anchors.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.file.cmp(&b.file)));
    anchors.truncate(10);

    let top_files: Vec<String> = anchors.iter().take(4).map(|a| a.file.clone()).collect();
    let timeline = read_git_timeline(repo_root, &top_files, 12);

    // Build rich-but-compact raw context (multi-line function excerpts + git commits) and prune to budget.
    let mut raw_ctx = String::new();
    for a in anchors.iter().take(5) {
        raw_ctx.push_str(&format!(
            "FILE {}:{} [layer:{}] [sym:{}]\n{}\n",
            a.file,
            a.line,
            a.layer,
            a.symbol,
            if a.excerpt.is_empty() { a.snippet.as_str() } else { a.excerpt.as_str() }
        ));
    }
    if !doc_hits.is_empty() {
        raw_ctx.push_str(&format!("DOCS {}\n", doc_hits.join("; ")));
    }
    for c in timeline.iter().take(8) {
        raw_ctx.push_str(&format!("COMMIT {} {} {}\n", c.sha, c.date, c.subject));
    }
    let raw_context_tokens = estimate_tokens(&raw_ctx);
    let (pruned_context, _saved) = prune_code_context(&raw_ctx, max_context_tokens, true);
    let pruned_context_tokens = estimate_tokens(&pruned_context);

    let mut layer_counts: Vec<(String, usize)> = layer_map.into_iter().collect();
    layer_counts.sort_by(|a, b| b.1.cmp(&a.1));
    layer_counts.truncate(8);

    // Construct `/how` 5-section mental model from verified local facts.
    let overview = if anchors.is_empty() {
        format!(
            "Scanned {} source files in `{}` (HEAD `{}`); no direct symbol match for `{query}`.",
            files.len(),
            repo_root.display(),
            short_sha(&head_sha)
        )
    } else {
        format!(
            "Found {} high-signal code anchors across {} layers for `{query}` (top entry: `{}:{}` in `{}`).",
            anchors.len(),
            layer_counts.len(),
            anchors[0].file,
            anchors[0].line,
            anchors[0].layer
        )
    };

    let key_concepts: Vec<String> = anchors
        .iter()
        .take(5)
        .map(|a| format!("`{}` ({}:{}) — {}", a.symbol, a.file, a.line, a.snippet))
        .collect();

    let how_it_works: Vec<String> = if anchors.is_empty() {
        vec!["Try a specific crate, module, struct, or function name (e.g. `sandbox`, `oauth`, `tray`).".into()]
    } else {
        anchors
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, a)| format!("Step {}: [{}] `{}` at {}:{}", i + 1, a.layer, a.symbol, a.file, a.line))
            .collect()
    };

    let where_things_live: Vec<String> = layer_counts
        .iter()
        .take(5)
        .map(|(layer, count)| format!("`{layer}` owns {count} source files"))
        .collect();

    let gotchas: Vec<String> = if defensive_hits.is_empty() {
        vec!["No explicit defensive guards detected on matched lines; verify error boundaries before refactoring.".into()]
    } else {
        defensive_hits.clone()
    };

    // Construct `/why` 7-category Sources Consulted coverage map (Lauren Tan pstack standard).
    let sources_consulted = vec![
        EvidenceSourceStatus {
            category: "1. Source Control (git/PR)".into(),
            icon: "git-branch".into(),
            status: if timeline.is_empty() { "EMPTY".into() } else { "HIT".into() },
            detail: format!("{} commits inspected on matched anchors", timeline.len()),
        },
        EvidenceSourceStatus {
            category: "2. Long-Form Docs (*.md)".into(),
            icon: "folder-open".into(),
            status: if doc_hits.is_empty() { "EMPTY".into() } else { "HIT".into() },
            detail: if doc_hits.is_empty() {
                "No matching Markdown design docs found".into()
            } else {
                doc_hits.join("; ")
            },
        },
        EvidenceSourceStatus {
            category: "3. Issue / Ticket Tracker".into(),
            icon: "radar".into(),
            status: "NOT_CONNECTED".into(),
            detail: "Skipped: no Linear/Jira/GitHub Issues MCP mounted".into(),
        },
        EvidenceSourceStatus {
            category: "4. Real-Time Team Chat".into(),
            icon: "radar".into(),
            status: "NOT_CONNECTED".into(),
            detail: "Skipped: no Slack/Discord MCP mounted".into(),
        },
        EvidenceSourceStatus {
            category: "5. Infra Observability".into(),
            icon: "waveform".into(),
            status: "NOT_CONNECTED".into(),
            detail: "Skipped: no Datadog/Grafana MCP mounted".into(),
        },
        EvidenceSourceStatus {
            category: "6. Error Tracking".into(),
            icon: "alert-triangle".into(),
            status: "NOT_CONNECTED".into(),
            detail: "Skipped: no Sentry/Rollbar MCP mounted".into(),
        },
        EvidenceSourceStatus {
            category: "7. Product Analytics".into(),
            icon: "database".into(),
            status: "NOT_CONNECTED".into(),
            detail: "Skipped: no Warehouse/Databricks MCP mounted".into(),
        },
    ];

    let what_we_found: Vec<String> = if timeline.is_empty() {
        vec!["No git history found for matched paths (untracked or non-git directory).".into()]
    } else {
        timeline
            .iter()
            .take(5)
            .map(|c| {
                let pr = c
                    .pr_number
                    .as_ref()
                    .map(|n| format!(" (PR #{n})"))
                    .unwrap_or_default();
                format!("`{}` ({}) — {}{pr}", c.sha, c.date, c.subject)
            })
            .collect()
    };

    let mut reasonable_inferences = Vec::new();
    if !defensive_hits.is_empty() {
        reasonable_inferences.push(format!(
            "Defensive code patterns ({} guards/checks) suggest prior edge-case or regression hardening.",
            defensive_hits.len()
        ));
    }
    if timeline.len() >= 2 {
        reasonable_inferences.push(format!(
            "Current shape accreted across at least {} commits (earliest seen: `{}`); avoid assuming only the latest commit explains the design.",
            timeline.len(),
            timeline.last().map(|c| c.sha.as_str()).unwrap_or("?")
        ));
    }
    if reasonable_inferences.is_empty() {
        reasonable_inferences.push("Attach an AI endpoint or mount external MCP sources to deepen rationale synthesis.".into());
    }

    let competing_hypotheses = vec![
        "AI 未启用：当前仅展示本地 Git 提交与代码锚点原始证据；开启 Claude / OpenAI 后将基于剪枝上下文生成针对此代码的因果推理与竞争假说。".into(),
    ];

    let what_we_dont_know = vec![
        "Unrecorded verbal/chat discussions (Slack/Discord MCP not connected).".into(),
        "Production incident or error-rate triggers (Sentry/Observability MCP not connected).".into(),
    ];

    let constraints = ChangeConstraints {
        preserve: if defensive_hits.is_empty() {
            vec!["Existing public module boundaries and CI tests on matched anchors.".into()]
        } else {
            defensive_hits.iter().take(2).cloned().collect()
        },
        change: anchors
            .iter()
            .take(2)
            .map(|a| format!("Localized logic inside `{}` ({}:{})", a.symbol, a.file, a.line))
            .collect(),
        avoid: vec![
            "Dropping defensive checks without verifying the commit/issue that introduced them.".into(),
        ],
        risk: vec![
            "Recency bias: check earlier commits in the timeline before removing legacy fallback paths.".into(),
        ],
    };

    Ok(HowWhyReport {
        mode,
        query: query.to_string(),
        repo_path: repo_root.display().to_string(),
        repo_head_sha: head_sha,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        ai_enriched: false,
        from_cache: false,
        raw_context_tokens,
        pruned_context_tokens,
        pruned_context,
        anchors,
        layer_counts,
        overview,
        key_concepts,
        how_it_works,
        where_things_live,
        gotchas,
        timeline,
        sources_consulted,
        what_we_found,
        reasonable_inferences,
        competing_hypotheses,
        what_we_dont_know,
        constraints,
    })
}

pub fn read_git_head(repo: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(repo)
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        None
    }
}

fn read_git_timeline(repo: &Path, paths: &[String], limit: usize) -> Vec<GitCommitEvent> {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo).args([
        "log",
        &format!("-n{limit}"),
        "--date=short",
        "--pretty=format:%h\t%ad\t%an\t%s",
    ]);
    if !paths.is_empty() {
        cmd.arg("--");
        for p in paths {
            cmd.arg(p);
        }
    }
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut events = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let parts: Vec<&str> = line.splitn(4, '\t').collect();
        if parts.len() == 4 {
            let subject = parts[3].to_string();
            let pr_number = extract_pr_number(&subject);
            events.push(GitCommitEvent {
                sha: parts[0].to_string(),
                date: parts[1].to_string(),
                author: parts[2].to_string(),
                subject,
                pr_number,
            });
        }
    }
    events
}

fn extract_pr_number(subject: &str) -> Option<String> {
    let idx = subject.find("(#")?;
    let rest = &subject[idx + 2..];
    let end = rest.find(')')?;
    let num = &rest[..end];
    if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
        Some(num.to_string())
    } else {
        None
    }
}

fn collect_source_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<String>,
    depth: usize,
    max_files: usize,
) {
    if depth > 6 || out.len() >= max_files {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= max_files {
            break;
        }
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.')
            || matches!(
                name_str.as_ref(),
                "target" | "node_modules" | "dist" | "build" | "vendor" | "__pycache__"
            )
        {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_source_files(root, &path, out, depth + 1, max_files);
        } else if ft.is_file() && is_supported_source(&name_str) {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn is_supported_source(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        ".rs", ".ts", ".tsx", ".js", ".jsx", ".py", ".go", ".c", ".h", ".cpp", ".hpp", ".java",
        ".toml", ".md",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

fn infer_layer(rel_path: &str) -> String {
    let mut parts = rel_path.split('/');
    match (parts.next(), parts.next()) {
        (Some(a), Some(b)) if matches!(a, "crates" | "apps" | "features" | "packages" | "tools") => {
            format!("{a}/{b}")
        }
        (Some(a), Some(_)) => a.to_string(),
        _ => "root".to_string(),
    }
}

fn extract_keywords(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(|w| w.trim().to_ascii_lowercase())
        .filter(|w| w.len() >= 2 && !matches!(w.as_str(), "how" | "why" | "does" | "work" | "the" | "and" | "for"))
        .collect()
}

fn extract_symbol_name(trimmed: &str) -> Option<String> {
    for kw in [
        "pub async fn ",
        "pub fn ",
        "fn ",
        "pub struct ",
        "struct ",
        "pub enum ",
        "enum ",
        "pub trait ",
        "def ",
        "class ",
        "export function ",
        "function ",
    ] {
        if let Some(rest) = trimmed.strip_prefix(kw) {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

fn is_defensive_line(lower: &str) -> bool {
    [
        "guard", "fallback", "timeout", "retry", "limit", "forbid", "reject", "403", "bail!",
        "validate",
    ]
    .iter()
    .any(|pat| lower.contains(pat))
}

fn short_sha(sha: &str) -> &str {
    &sha[..sha.len().min(8)]
}


/// Extracts up to `max_lines` compact, comment-stripped lines starting at `start_idx`
/// so the LLM sees actual control flow rather than guessing from a 1-line signature.
fn extract_code_excerpt(content: &str, start_idx: usize, max_lines: usize) -> String {
    let mut out = Vec::with_capacity(max_lines);
    for line in content.lines().skip(start_idx) {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') {
            continue;
        }
        out.push(truncate_chars(t, 120));
        if out.len() >= max_lines {
            break;
        }
    }
    out.join("\n")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_how_and_why_modes_and_analyzes_local_repo_fast() {
        assert_eq!(parse_query_mode("/how sandbox").0, QueryMode::How);
        assert_eq!(parse_query_mode("/why tray_wnd_proc").0, QueryMode::Why);
        assert_eq!(parse_query_mode("为什么用 Landlock").0, QueryMode::Why);

        let dir = std::env::temp_dir().join(format!("nexa_how_why_repo_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/demo/src")).unwrap();
        fs::write(
            dir.join("crates/demo/src/lib.rs"),
            "pub fn validate_origin_guard(origin: &str) -> bool {\n    origin == \"http://127.0.0.1\"\n}\n",
        )
        .unwrap();

        let rep = analyze_local_repo(&dir, QueryMode::How, "validate_origin_guard", 800).unwrap();
        assert!(!rep.anchors.is_empty());
        assert_eq!(rep.anchors[0].symbol, "validate_origin_guard");
        assert!(rep.anchors[0].excerpt.contains("http://127.0.0.1"));
        assert_eq!(rep.sources_consulted.len(), 7);
        assert!(rep.pruned_context_tokens <= 800);
        let _ = fs::remove_dir_all(&dir);
    }
}
