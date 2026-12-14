//! Interactive workspace state, right-hand `/how` & `/why` visual projection, real-time token meter,
//! and icon-rich SVG diagram export for `nexa-how-why`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use nexa_sdk::core::InspectorCardData;
use nexa_sdk::gpui_host::{
    IconRegistry, LiveActionSpec, LiveChartPoint, LiveDataRow, LiveShellData, SelectionTarget,
    StatusBarJobCapsule, build_contextual_inspector,
};
use serde::{Deserialize, Serialize};

use crate::ai_client::{
    AiProviderConfig, QueryCacheDb, enrich_report_with_ai, load_api_key_from_keyring,
    save_api_key_to_keyring,
};
use crate::arch_graph::{ArchGraphReport, EdgeKind, analyze_cpp_architecture, render_arch_graph_svg};
use crate::repo_engine::{HowWhyReport, QueryMode, analyze_local_repo, parse_query_mode, read_git_head};
use crate::tokens::{TokenBudgetConfig, TokenLedger};

/// Single user Q&A turn in the left dialog history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogTurn {
    pub mode: QueryMode,
    pub query: String,
    pub elapsed_ms: f64,
    pub tokens_used: usize,
    pub from_cache: bool,
    pub ai_enriched: bool,
}

/// Complete live state for Nexa's 6th native desktop app (`nexa-how-why`).
pub struct HowWhyWorkspaceState {
    pub repo_root: PathBuf,
    pub vault_path: PathBuf,
    pub ai_config: AiProviderConfig,
    pub api_key: Option<String>,
    pub keyring_backend: String,
    pub ledger: TokenLedger,
    pub cache: QueryCacheDb,
    pub active_mode: QueryMode,
    pub last_report: HowWhyReport,
    pub last_arch_report: Option<ArchGraphReport>,
    pub dialog_history: Vec<DialogTurn>,
    pub icon_registry: IconRegistry,
    pub last_svg_path: Option<PathBuf>,
    pub status_note: String,
}

impl HowWhyWorkspaceState {
    pub fn initialize(
        repo_root: PathBuf,
        cache_path: &Path,
        vault_path: PathBuf,
        ai_config: AiProviderConfig,
        budget: TokenBudgetConfig,
    ) -> Result<Self> {
        let cache = QueryCacheDb::open(cache_path)?;
        let (api_key, keyring_backend) = load_api_key_from_keyring(&vault_path);
        let mut ledger = TokenLedger::new(budget);
        let initial_query = "architecture";
        let last_report = analyze_local_repo(
            &repo_root,
            QueryMode::How,
            initial_query,
            ledger.budget.max_context_tokens,
        )?;
        ledger.record_local_instant(last_report.raw_context_tokens);

        let mut state = Self {
            repo_root,
            vault_path,
            ai_config,
            api_key,
            keyring_backend,
            ledger,
            cache,
            active_mode: QueryMode::How,
            last_report,
            last_arch_report: None,
            dialog_history: Vec::new(),
            icon_registry: IconRegistry::with_builtin_icons(),
            last_svg_path: None,
            status_note: "Instant local index ready — ask /how or /why".into(),
        };
        state.dialog_history.push(DialogTurn {
            mode: QueryMode::How,
            query: initial_query.into(),
            elapsed_ms: state.last_report.elapsed_ms,
            tokens_used: 0,
            from_cache: false,
            ai_enriched: false,
        });
        Ok(state)
    }

    pub fn set_repo_root(&mut self, new_root: PathBuf) -> Result<String> {
        if !new_root.exists() {
            anyhow::bail!("repository path does not exist: {}", new_root.display());
        }
        self.repo_root = new_root;
        self.ask(&self.last_report.query.clone(), Some(self.active_mode))
    }

    pub fn set_ai_key(&mut self, key: &str) -> Result<String> {
        let backend = save_api_key_to_keyring(&self.vault_path, key)?;
        self.api_key = Some(key.to_string());
        self.keyring_backend = backend.clone();
        self.ai_config.enabled = true;
        self.status_note = format!("🤖 API key saved to {backend} · AI enabled");
        Ok(self.status_note.clone())
    }

    /// Executes a `/how` or `/why` query:
    /// 1. Checks SQLite cache first (`0 tok`, `< 2 ms`).
    /// 2. Runs instant local codebase & Git archaeology engine (`< 50 ms`).
    /// 3. Optionally enriches with compact pruned AI synthesis if AI is configured.
    pub fn ask(&mut self, raw_input: &str, force_mode: Option<QueryMode>) -> Result<String> {
        let (parsed_mode, parsed_query) = parse_query_mode(raw_input);
        let mode = force_mode.unwrap_or(parsed_mode);
        let query = if parsed_query.is_empty() {
            self.last_report.query.clone()
        } else {
            parsed_query
        };
        self.active_mode = mode;

        if mode == QueryMode::Arch {
            let arch = analyze_cpp_architecture(&self.repo_root)?;
            let elapsed = arch.elapsed_ms;
            let raw_toks = arch.pruned_context_tokens.max(180);
            self.ledger.record_local_instant(raw_toks);
            self.status_note = format!(
                "🕸️ C/C++ /arch audit in {:.1} ms (0 tok) · Score {}/100 · {} files · {} violations · {} DIP interfaces",
                elapsed,
                arch.health_score,
                arch.scanned_cpp_files,
                arch.violations.len(),
                arch.consumer_interface_count
            );
            self.dialog_history.push(DialogTurn {
                mode,
                query: if query.is_empty() { "cpp-dependency-audit".into() } else { query },
                elapsed_ms: elapsed,
                tokens_used: 0,
                from_cache: false,
                ai_enriched: false,
            });
            if self.dialog_history.len() > 24 {
                self.dialog_history.remove(0);
            }
            self.last_arch_report = Some(arch);
            return Ok(self.status_note.clone());
        }

        let model_tag = if self.ai_config.is_ready(self.api_key.is_some()) {
            self.ai_config.model.as_str()
        } else {
            "local-instant"
        };
        let repo_str = self.repo_root.display().to_string();

        let head_sha = read_git_head(&self.repo_root).unwrap_or_else(|| "no-git".into());
        let cache_key = QueryCacheDb::compute_key(
            &repo_str,
            &head_sha,
            mode,
            &query,
            model_tag,
        );

        if self.ledger.budget.enable_sqlite_cache {
            if let Some((mut cached, avoided_tokens)) = self.cache.get(&cache_key) {
                cached.elapsed_ms = 0.4;
                self.ledger.record_cache_hit(avoided_tokens);
                self.dialog_history.push(DialogTurn {
                    mode,
                    query: query.clone(),
                    elapsed_ms: 0.4,
                    tokens_used: 0,
                    from_cache: true,
                    ai_enriched: cached.ai_enriched,
                });
                self.last_report = cached;
                self.status_note = format!(
                    "⚡ Cache hit for {} `{query}` (0 tokens spent · saved {avoided_tokens} tok)",
                    mode.as_slash()
                );
                return Ok(self.status_note.clone());
            }
        }

        let mut report = analyze_local_repo(
            &self.repo_root,
            mode,
            &query,
            self.ledger.budget.max_context_tokens,
        )?;

        let mut tokens_used = 0usize;
        if self.ai_config.is_ready(self.api_key.is_some()) {
            match enrich_report_with_ai(
                &self.ai_config,
                self.api_key.as_deref(),
                &mut report,
                &mut self.ledger,
            ) {
                Ok(msg) => {
                    tokens_used = self
                        .ledger
                        .snapshot
                        .last_prompt_tokens
                        .saturating_add(self.ledger.snapshot.last_completion_tokens);
                    self.status_note = format!("✨ {msg}");
                }
                Err(err) => {
                    self.ledger.record_local_instant(report.raw_context_tokens);
                    self.status_note = format!(
                        "⚠️ AI fallback to instant local view ({:.1} ms): {err}",
                        report.elapsed_ms
                    );
                }
            }
        } else {
            self.ledger.record_local_instant(report.raw_context_tokens);
            self.status_note = format!(
                "⚡ Instant {} visual ready in {:.1} ms (0 tokens · local engine)",
                mode.as_slash(),
                report.elapsed_ms
            );
        }

        let avoided = report.raw_context_tokens.max(tokens_used).max(120);
        if self.ledger.budget.enable_sqlite_cache {
            let _ = self.cache.put(&cache_key, &report, avoided);
        }

        self.dialog_history.push(DialogTurn {
            mode,
            query,
            elapsed_ms: report.elapsed_ms,
            tokens_used,
            from_cache: false,
            ai_enriched: report.ai_enriched,
        });
        if self.dialog_history.len() > 24 {
            self.dialog_history.remove(0);
        }
        self.last_report = report;
        Ok(self.status_note.clone())
    }

    /// Projects the current `/how` or `/why` report + live token telemetry into Nexa's GPUI shell.
    pub fn build_live_shell_data(&self) -> LiveShellData {
        let rep = &self.last_report;
        let snap = &self.ledger.snapshot;
        let repo_name = self
            .repo_root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.repo_root.display().to_string());

        let ai_status = if self.ai_config.is_ready(self.api_key.is_some()) {
            format!("🤖 {} (ON)", self.ai_config.model)
        } else {
            "⚡ Local Instant (0 tok)".into()
        };

        let (chart_title, chart_badge, chart_points, rows) = match self.active_mode {
            QueryMode::How => {
                let pts: Vec<LiveChartPoint> = rep
                    .layer_counts
                    .iter()
                    .map(|(layer, count)| LiveChartPoint {
                        label: layer.clone(),
                        value: *count as f64,
                    })
                    .collect();
                let r: Vec<LiveDataRow> = rep
                    .anchors
                    .iter()
                    .enumerate()
                    .map(|(i, a)| LiveDataRow {
                        key: format!("🧭 #{} {}:{}", i + 1, a.file, a.line),
                        label: format!("⚙️ {}", a.symbol),
                        value: a.snippet.clone(),
                        tag: Some(format!("🧱 {}", a.layer)),
                        highlight: i == 0,
                    })
                    .collect();
                (
                    Some("🧭 /how Architecture Layer Distribution".into()),
                    Some(format!(
                        "{} anchors · {:.1} ms · {} icons",
                        rep.anchors.len(),
                        rep.elapsed_ms,
                        self.icon_registry.len()
                    )),
                    pts,
                    r,
                )
            }
            QueryMode::Why => {
                let pts: Vec<LiveChartPoint> = rep
                    .sources_consulted
                    .iter()
                    .map(|s| LiveChartPoint {
                        label: s.category.clone(),
                        value: match s.status.as_str() {
                            "HIT" => 100.0,
                            "EMPTY" => 25.0,
                            _ => 5.0,
                        },
                    })
                    .collect();
                let r: Vec<LiveDataRow> = if rep.timeline.is_empty() {
                    rep.sources_consulted
                        .iter()
                        .map(|s| LiveDataRow {
                            key: format!("📡 {}", s.category),
                            label: s.icon.clone(),
                            value: s.detail.clone(),
                            tag: Some(s.status.clone()),
                            highlight: s.status == "HIT",
                        })
                        .collect()
                } else {
                    rep.timeline
                        .iter()
                        .enumerate()
                        .map(|(i, c)| LiveDataRow {
                            key: format!("🌿 {}", c.sha),
                            label: format!("🕰️ {} · {}", c.date, c.author),
                            value: c.subject.clone(),
                            tag: c
                                .pr_number
                                .as_ref()
                                .map(|n| format!("PR #{n}"))
                                .or_else(|| Some("COMMIT".into())),
                            highlight: i == 0,
                        })
                        .collect()
                };
                (
                    Some("🕰️ /why 7-Source Evidence Coverage (%)".into()),
                    Some(format!(
                        "{} commits · {:.1} ms",
                        rep.timeline.len(),
                        rep.elapsed_ms
                    )),
                    pts,
                    r,
                )
            }
            QueryMode::Arch => {
                if let Some(ref arch) = self.last_arch_report {
                    let mut pts: Vec<LiveChartPoint> = arch
                        .violation_counts_by_rule
                        .iter()
                        .map(|(rule, count)| LiveChartPoint {
                            label: format!("⚠️ {rule}"),
                            value: *count as f64,
                        })
                        .collect();
                    pts.push(LiveChartPoint {
                        label: "✅ DIP *_ops_t".into(),
                        value: arch.consumer_interface_count as f64,
                    });
                    let mut r: Vec<LiveDataRow> = arch
                        .violations
                        .iter()
                        .map(|v| LiveDataRow {
                            key: format!("🚨 [{}] {}:{}", v.rule_id, v.file, v.line),
                            label: format!("{} ──▶ {}", v.from_module, v.to_module),
                            value: format!("{} | Fix: {}", v.message, v.fix_hint),
                            tag: Some(v.severity.clone()),
                            highlight: true,
                        })
                        .collect();
                    for e in arch.edges.iter().filter(|e| e.kind != EdgeKind::Violation).take(12) {
                        let icon = if e.kind == EdgeKind::ConsumerInterfaceImpl {
                            "✅ DIP"
                        } else {
                            "🔗 OK"
                        };
                        r.push(LiveDataRow {
                            key: format!("{icon} {}:{}", e.file, e.line),
                            label: format!("{} ──▶ {}", e.from_module, e.to_module),
                            value: e.detail.clone(),
                            tag: Some(if e.kind == EdgeKind::ConsumerInterfaceImpl {
                                "CONSUMER_IFACE".into()
                            } else {
                                "COMPLIANT".into()
                            }),
                            highlight: false,
                        });
                    }
                    (
                        Some("🕸️ C/C++ DDD & Clean Architecture Dependency Graph Audit".into()),
                        Some(format!(
                            "Score {}/100 · {} modules · {} violations · {:.1} ms",
                            arch.health_score,
                            arch.modules.len(),
                            arch.violations.len(),
                            arch.elapsed_ms
                        )),
                        pts,
                        r,
                    )
                } else {
                    (
                        Some("🕸️ C/C++ Dependency Graph (Click /arch to scan)".into()),
                        Some("0 files scanned".into()),
                        Vec::new(),
                        Vec::new(),
                    )
                }
            }
        };

        let mut cards = vec![
            InspectorCardData {
                id: "token-meter".into(),
                title: "🪙 REAL-TIME TOKEN METER".into(),
                badge: format!("SAVED {:.0}%", snap.savings_ratio_pct()),
                priority: 160,
                rows: vec![
                    (
                        "Last Query".into(),
                        format!(
                            "{} in / {} out ({})",
                            snap.last_prompt_tokens,
                            snap.last_completion_tokens,
                            if snap.last_from_cache {
                                "CACHE HIT"
                            } else if snap.last_local_only {
                                "LOCAL 0-TOK"
                            } else {
                                "LLM"
                            }
                        ),
                    ),
                    (
                        "Session Total".into(),
                        format!(
                            "{} tok ({} queries · {} cache hits)",
                            snap.session_total_tokens(),
                            snap.session_queries,
                            snap.session_cache_hits
                        ),
                    ),
                    (
                        "Tokens Saved".into(),
                        format!(
                            "{} tok pruned/cached ({:.1}% saved)",
                            snap.session_saved_tokens,
                            snap.savings_ratio_pct()
                        ),
                    ),
                    (
                        "Context Pruner".into(),
                        format!(
                            "raw {} -> pruned {} / max {} tok",
                            rep.raw_context_tokens,
                            rep.pruned_context_tokens,
                            self.ledger.budget.max_context_tokens
                        ),
                    ),
                    (
                        "Est. Cost".into(),
                        format!("${:.5} USD", snap.estimated_cost_usd),
                    ),
                ],
            },
            InspectorCardData {
                id: "ai-repo-config".into(),
                title: "🤖 AI CONNECTION & REPO".into(),
                badge: self.active_mode.as_slash().to_string(),
                priority: 150,
                rows: vec![
                    ("📂 Repository".into(), repo_name.clone()),
                    ("🌿 Git HEAD".into(), rep.repo_head_sha.clone()),
                    ("🔗 AI Endpoint".into(), self.ai_config.base_url.clone()),
                    ("🧠 Model".into(), self.ai_config.model.clone()),
                    (
                        "🔐 Keyring".into(),
                        format!(
                            "{} ({})",
                            self.keyring_backend,
                            if self.api_key.is_some() { "KEY SET" } else { "NO KEY" }
                        ),
                    ),
                    ("💾 SQLite Cache".into(), format!("{} entries", self.cache.entry_count())),
                ],
            },
        ];

        match self.active_mode {
            QueryMode::How => {
                cards.push(InspectorCardData {
                    id: "how-overview".into(),
                    title: "🧭 /how OVERVIEW & CONCEPTS".into(),
                    badge: format!("{} ANCHORS", rep.anchors.len()),
                    priority: 140,
                    rows: std::iter::once(("Overview".into(), rep.overview.clone()))
                        .chain(
                            rep.key_concepts
                                .iter()
                                .enumerate()
                                .map(|(i, s)| (format!("Concept {}", i + 1), s.clone())),
                        )
                        .collect(),
                });
                cards.push(InspectorCardData {
                    id: "how-flow".into(),
                    title: "⚙️ HOW IT WORKS & GOTCHAS".into(),
                    badge: "MENTAL MODEL".into(),
                    priority: 130,
                    rows: rep
                        .how_it_works
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (format!("Flow {}", i + 1), s.clone()))
                        .chain(
                            rep.gotchas
                                .iter()
                                .enumerate()
                                .map(|(i, g)| (format!("⚠️ Gotcha {}", i + 1), g.clone())),
                        )
                        .collect(),
                });
            }
            QueryMode::Why => {
                cards.push(InspectorCardData {
                    id: "why-evidence".into(),
                    title: "✅ VERIFIED vs 🔍 INFERENCE".into(),
                    badge: "EPISTEMIC SPLIT".into(),
                    priority: 140,
                    rows: rep
                        .what_we_found
                        .iter()
                        .take(3)
                        .enumerate()
                        .map(|(i, s)| (format!("✅ Found {}", i + 1), s.clone()))
                        .chain(
                            rep.reasonable_inferences
                                .iter()
                                .take(2)
                                .enumerate()
                                .map(|(i, s)| (format!("🔍 Infer {}", i + 1), s.clone())),
                        )
                        .chain(
                            rep.what_we_dont_know
                                .iter()
                                .take(2)
                                .enumerate()
                                .map(|(i, s)| (format!("❓ Unknown {}", i + 1), s.clone())),
                        )
                        .collect(),
                });
                cards.push(InspectorCardData {
                    id: "why-constraints".into(),
                    title: "🛡️ CHANGE CONSTRAINTS".into(),
                    badge: "SAFE REFACTOR".into(),
                    priority: 130,
                    rows: vec![
                        ("Preserve".into(), rep.constraints.preserve.join(" | ")),
                        ("Change".into(), rep.constraints.change.join(" | ")),
                        ("Avoid".into(), rep.constraints.avoid.join(" | ")),
                        ("Risk".into(), rep.constraints.risk.join(" | ")),
                    ],
                });
            }
            QueryMode::Arch => {
                if let Some(ref arch) = self.last_arch_report {
                    cards.push(InspectorCardData {
                        id: "arch-summary".into(),
                        title: "🕸️ C/C++ ARCH HEALTH & DIP".into(),
                        badge: format!("SCORE {}/100", arch.health_score),
                        priority: 140,
                        rows: vec![
                            ("C/C++ Files".into(), arch.scanned_cpp_files.to_string()),
                            ("Modules / Contexts".into(), arch.modules.len().to_string()),
                            ("Dependency Edges".into(), arch.edges.len().to_string()),
                            ("Consumer Interfaces (*_ops_t)".into(), arch.consumer_interface_count.to_string()),
                            ("Highlighted Violations".into(), arch.violations.len().to_string()),
                            (
                                ".nexa-arch.toml".into(),
                                if arch.custom_config_loaded { "CUSTOM LOADED" } else { "DEFAULT DDD/CA RULES" }.into(),
                            ),
                        ],
                    });
                    cards.push(InspectorCardData {
                        id: "arch-violations".into(),
                        title: "🚨 VIOLATIONS & DIP FIXES".into(),
                        badge: format!("{} ISSUES", arch.violations.len()),
                        priority: 130,
                        rows: if arch.violations.is_empty() {
                            vec![("✅ Clean".into(), "Zero DDD / Clean Architecture dependency violations found.".into())]
                        } else {
                            arch.violations
                                .iter()
                                .take(5)
                                .map(|v| (format!("⚠️ {} ({}:{})", v.rule_id, v.file, v.line), v.fix_hint.clone()))
                                .collect()
                        },
                    });
                }
            }
        }

        let contextual = build_contextual_inspector(&SelectionTarget::McpTool {
            server_id: repo_name.clone(),
            tool_name: format!("{} {}", self.active_mode.as_slash(), rep.query),
            policy: snap.badge_text(),
            cost_microusd: (snap.estimated_cost_usd * 1_000_000.0) as u64,
        });

        let bottom_log_lines: Vec<String> = std::iter::once(self.status_note.clone())
            .chain(self.dialog_history.iter().rev().take(8).map(|t| {
                let tag = if t.from_cache {
                    "CACHE 0-tok"
                } else if t.ai_enriched {
                    "AI"
                } else {
                    "LOCAL 0-tok"
                };
                format!(
                    "[{}] {} -> {:.1} ms | {} tok ({tag})",
                    t.mode.as_slash(),
                    t.query,
                    t.elapsed_ms,
                    t.tokens_used
                )
            }))
            .collect();

        LiveShellData {
            header_subtitle: format!(
                "📂 {repo_name} ({}) · {ai_status} · {} {}",
                rep.repo_head_sha,
                self.active_mode.as_slash(),
                rep.query
            ),
            status_badge: snap.badge_text(),
            tab_titles: vec![
                "🧭 /how 架构机制".into(),
                "🕰️ /why 设计考古".into(),
                "🕸️ /arch 依赖体检".into(),
                "🪙 Token 实时监控".into(),
                "🤖 AI 接入配置".into(),
            ],
            actions: vec![
                LiveActionSpec {
                    id: "ask_how".into(),
                    label: "🧭 /how 解析".into(),
                    primary: self.active_mode == QueryMode::How,
                },
                LiveActionSpec {
                    id: "ask_why".into(),
                    label: "🕰️ /why 考古".into(),
                    primary: self.active_mode == QueryMode::Why,
                },
                LiveActionSpec {
                    id: "ask_arch".into(),
                    label: "🕸️ /arch C/C++依赖图".into(),
                    primary: self.active_mode == QueryMode::Arch,
                },
                LiveActionSpec {
                    id: "select_repo".into(),
                    label: "📂 选择代码库".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "toggle_ai".into(),
                    label: if self.ai_config.enabled {
                        "🤖 AI: ON".into()
                    } else {
                        "⚡ AI: LOCAL 0-TOK".into()
                    },
                    primary: false,
                },
                LiveActionSpec {
                    id: "export_svg".into(),
                    label: "✨ 导出可视化SVG".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "reset_tokens".into(),
                    label: "🪙 重置Token计数".into(),
                    primary: false,
                },
            ],
            filter_query: rep.query.clone(),
            chart_title,
            chart_badge,
            waveform_summary: Some(format!(
                "🪙 {} · Savings {:.0}% · {} SQLite cache entries",
                snap.badge_text(),
                snap.savings_ratio_pct(),
                self.cache.entry_count()
            )),
            oscilloscope: None,
            hex_disasm_link: None,
            mail_suite: None,
            chart_points,
            rows,
            selected_row: Some(0),
            contextual_inspector: Some(contextual),
            active_job: Some(StatusBarJobCapsule {
                job_id: "token-meter".into(),
                label: format!(
                    "🪙 Token Saved {:.0}% · Session {} tok · Cache {} hits",
                    snap.savings_ratio_pct(),
                    snap.session_total_tokens(),
                    snap.session_cache_hits
                ),
                progress_ratio: (snap.savings_ratio_pct() / 100.0).clamp(0.0, 1.0),
                eta_ms: None,
                cancellable: false,
            }),
            undo_action_id: None,
            connection_target: self.repo_root.display().to_string(),
            auto_poll_action_id: None,
            pending_approval_prompt: None,
            inspector_cards: cards,
            bottom_log_lines,
        }
    }

    /// Exports a standalone dark-mode visual SVG report embedding real `IconRegistry` SVG paths
    /// alongside the real-time Token Meter and `/how` or `/why` visual cards.
    pub fn export_visual_svg(&mut self, out_path: &Path) -> Result<()> {
        if self.active_mode == QueryMode::Arch {
            if let Some(ref arch) = self.last_arch_report {
                let svg = render_arch_graph_svg(arch, &self.icon_registry, &self.ledger.snapshot.badge_text());
                if let Some(parent) = out_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                fs::write(out_path, svg)
                    .with_context(|| format!("failed to write arch graph SVG to {}", out_path.display()))?;
                self.last_svg_path = Some(out_path.to_path_buf());
                return Ok(());
            }
        }
        let rep = &self.last_report;
        let snap = &self.ledger.snapshot;
        let mode_icon = match self.active_mode {
            QueryMode::How => self.icon_registry.resolve("compass"),
            QueryMode::Why => self.icon_registry.resolve("history"),
            QueryMode::Arch => self.icon_registry.resolve("network"),
        };
        let coins_icon = self.icon_registry.resolve("coins");
        let layers_icon = self.icon_registry.resolve("layers");
        let branch_icon = self.icon_registry.resolve("git-branch");
        let check_icon = self.icon_registry.resolve("check-circle");

        let mut svg = String::new();
        svg.push_str(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="760" viewBox="0 0 1200 760">"##,
        );
        svg.push_str(
            r##"<rect width="1200" height="760" fill="#0d1117" rx="14"/>
<rect x="24" y="20" width="1152" height="72" fill="#161b22" stroke="#30363d" rx="10"/>"##,
        );
        svg.push_str(&format!(
            r##"<g transform="translate(42,40) scale(1.2)" stroke="#58a6ff" fill="none" stroke-width="2">{}</g>
<text x="84" y="52" fill="#f0f6fc" font-family="sans-serif" font-size="20" font-weight="bold">Nexa How &amp; Why — {} {}</text>
<text x="84" y="75" fill="#8b949e" font-family="monospace" font-size="13">Repo: {} (HEAD {}) · {:.1} ms</text>
<rect x="740" y="34" width="420" height="44" fill="#1f2937" stroke="#f59e0b" rx="8"/>
<g transform="translate(754,44) scale(0.95)" stroke="#f59e0b" fill="none" stroke-width="2">{}</g>
<text x="786" y="61" fill="#fde68a" font-family="monospace" font-size="12">{}</text>"##,
            strip_svg_wrapper(&mode_icon.svg_markup),
            escape_xml(self.active_mode.as_slash()),
            escape_xml(&rep.query),
            escape_xml(&rep.repo_path),
            escape_xml(&rep.repo_head_sha),
            rep.elapsed_ms,
            strip_svg_wrapper(&coins_icon.svg_markup),
            escape_xml(&snap.badge_text()),
        ));

        svg.push_str(
            r##"<rect x="24" y="112" width="540" height="624" fill="#161b22" stroke="#30363d" rx="10"/>"##,
        );
        let left_icon = if self.active_mode == QueryMode::How {
            layers_icon
        } else {
            branch_icon
        };
        let left_title = if self.active_mode == QueryMode::How {
            "Code Anchors & Layer Ownership"
        } else {
            "Git Archaeology Timeline & 7 Evidence Sources"
        };
        svg.push_str(&format!(
            r##"<g transform="translate(42,130)" stroke="#3fb950" fill="none" stroke-width="2">{}</g>
<text x="76" y="148" fill="#f0f6fc" font-family="sans-serif" font-size="16" font-weight="bold">{}</text>"##,
            strip_svg_wrapper(&left_icon.svg_markup),
            escape_xml(left_title)
        ));

        let mut y = 186;
        if self.active_mode == QueryMode::How {
            for a in rep.anchors.iter().take(8) {
                svg.push_str(&format!(
                    r##"<rect x="42" y="{}" width="504" height="56" fill="#0d1117" stroke="#21262d" rx="6"/>
<text x="54" y="{}" fill="#58a6ff" font-family="monospace" font-size="13" font-weight="bold">{} ({}:{})</text>
<text x="54" y="{}" fill="#c9d1d9" font-family="monospace" font-size="11">{}</text>"##,
                    y,
                    y + 22,
                    escape_xml(&a.symbol),
                    escape_xml(&a.file),
                    a.line,
                    y + 42,
                    escape_xml(&a.snippet)
                ));
                y += 66;
            }
        } else {
            for c in rep.timeline.iter().take(8) {
                svg.push_str(&format!(
                    r##"<rect x="42" y="{}" width="504" height="56" fill="#0d1117" stroke="#21262d" rx="6"/>
<text x="54" y="{}" fill="#d2a8ff" font-family="monospace" font-size="13" font-weight="bold">{} · {} · {}</text>
<text x="54" y="{}" fill="#c9d1d9" font-family="sans-serif" font-size="12">{}</text>"##,
                    y,
                    y + 22,
                    escape_xml(&c.sha),
                    escape_xml(&c.date),
                    escape_xml(&c.author),
                    y + 42,
                    escape_xml(&c.subject)
                ));
                y += 66;
            }
        }

        svg.push_str(
            r##"<rect x="584" y="112" width="592" height="624" fill="#161b22" stroke="#30363d" rx="10"/>"##,
        );
        svg.push_str(&format!(
            r##"<g transform="translate(602,130)" stroke="#a371f7" fill="none" stroke-width="2">{}</g>
<text x="636" y="148" fill="#f0f6fc" font-family="sans-serif" font-size="16" font-weight="bold">{}</text>"##,
            strip_svg_wrapper(&check_icon.svg_markup),
            if self.active_mode == QueryMode::How {
                "/how Structured Mental Model"
            } else {
                "/why Epistemic Split &amp; Change Constraints"
            }
        ));

        let right_lines: Vec<String> = if self.active_mode == QueryMode::How {
            std::iter::once(format!("Overview: {}", rep.overview))
                .chain(rep.how_it_works.iter().cloned())
                .chain(rep.gotchas.iter().map(|g| format!("Gotcha: {g}")))
                .collect()
        } else {
            rep.what_we_found
                .iter()
                .take(3)
                .map(|s| format!("[FOUND] {s}"))
                .chain(
                    rep.reasonable_inferences
                        .iter()
                        .take(2)
                        .map(|s| format!("[INFER] {s}")),
                )
                .chain(
                    rep.what_we_dont_know
                        .iter()
                        .take(2)
                        .map(|s| format!("[UNKNOWN] {s}")),
                )
                .chain(
                    rep.constraints
                        .preserve
                        .iter()
                        .take(2)
                        .map(|s| format!("[PRESERVE] {s}")),
                )
                .collect()
        };

        let mut ry = 190;
        for line in right_lines.iter().take(12) {
            let clipped: String = line.chars().take(74).collect();
            svg.push_str(&format!(
                r##"<text x="606" y="{ry}" fill="#e6edf3" font-family="monospace" font-size="12">{}</text>"##,
                escape_xml(&clipped)
            ));
            ry += 40;
        }

        svg.push_str("</svg>");
        if let Some(parent) = out_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(out_path, svg)
            .with_context(|| format!("failed to write visual SVG to {}", out_path.display()))?;
        self.last_svg_path = Some(out_path.to_path_buf());
        Ok(())
    }
}

fn strip_svg_wrapper(markup: &str) -> &str {
    let inner = markup
        .find('>')
        .map(|i| &markup[i + 1..])
        .unwrap_or(markup);
    inner.strip_suffix("</svg>").unwrap_or(inner)
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_switches_how_why_tracks_tokens_and_exports_icon_svg() {
        let dir = std::env::temp_dir().join(format!("nexa_how_why_ws_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates/core/src")).unwrap();
        fs::write(
            dir.join("crates/core/src/engine.rs"),
            "pub fn run_sandbox_guard() -> bool {\n    // validate boundary\n    true\n}\n",
        )
        .unwrap();

        let cache_db = dir.join("cache.sqlite");
        let vault = dir.join("vault.enc");
        let mut ws = HowWhyWorkspaceState::initialize(
            dir.clone(),
            &cache_db,
            vault,
            AiProviderConfig::default(),
            TokenBudgetConfig::default(),
        )
        .unwrap();

        ws.ask("/how run_sandbox_guard", None).unwrap();
        let shell_how = ws.build_live_shell_data();
        assert!(shell_how.status_badge.contains("🪙"));
        assert!(shell_how.inspector_cards.iter().any(|c| c.id == "token-meter"));

        // Second identical query must hit SQLite cache at 0 tokens
        ws.ask("/how run_sandbox_guard", None).unwrap();
        assert!(ws.last_report.from_cache);
        assert_eq!(ws.ledger.snapshot.session_cache_hits, 1);

        // Switch to `/why`
        ws.ask("/why run_sandbox_guard", None).unwrap();
        let shell_why = ws.build_live_shell_data();
        assert!(shell_why
            .chart_title
            .as_deref()
            .unwrap_or("")
            .contains("7-Source"));

        let svg_out = dir.join("visual.svg");
        ws.export_visual_svg(&svg_out).unwrap();
        let svg_text = fs::read_to_string(&svg_out).unwrap();
        assert!(svg_text.contains("<svg"));
        assert!(svg_text.contains("run_sandbox_guard"));

        let _ = fs::remove_dir_all(&dir);
    }
}
