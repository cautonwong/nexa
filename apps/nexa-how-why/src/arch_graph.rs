//! C/C++ DDD & Clean Architecture Dependency Graph & Violation Auditor (`/arch`).
//!
//! Runs 100% locally in milliseconds (0 LLM tokens):
//! - Scans `.c/.h/.cc/.cpp/.hpp/.hxx` files and extracts `#include` edges with exact `file:line`
//! - Classifies modules into Clean Architecture / DDD layers (with optional `.nexa-arch.toml`)
//! - Detects Consumer-Driven Interfaces (`*_ops_t`, `*_vtable_t`, C++ pure virtual `= 0`)
//! - Flags 5 concrete architectural violations:
//!   1. `LAYER_INVERSION` — Inner layer (`Domain`/`Application`) includes outer layer (`Adapter`/`CompositionRoot`)
//!   2. `DIP_CONCRETE_VENDOR` — Core layer directly includes vendor/HAL/RTOS/driver headers instead of defining a consumer interface
//!   3. `INCLUDE_CYCLE` — Cyclic dependency between modules
//!   4. `BOUNDED_CONTEXT_LEAK` — Cross-context direct `#include` into another module's `internal/` or `private/` headers
//!   5. `ENCAPSULATION_OR_ALLOC` — Exposed mutable aggregate struct fields in core `.h` or implicit `malloc`/`new` / mutable static state in core `.c`/`.cpp`
//! - Renders a dark-mode layered SVG dependency graph with green dashed DIP arrows and thick red violation arrows.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use nexa_sdk::gpui_host::IconRegistry;
use serde::{Deserialize, Serialize};

use crate::tokens::estimate_tokens;

/// Clean Architecture / DDD concentric layer classification (lower ring = more inner/pure).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchLayer {
    Domain,
    Application,
    Port,
    Adapter,
    CompositionRoot,
    External,
}

impl ArchLayer {
    pub fn ring_depth(self) -> u8 {
        match self {
            Self::Domain => 0,
            Self::Port => 1,
            Self::Application => 1,
            Self::Adapter => 2,
            Self::CompositionRoot => 3,
            Self::External => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Domain => "Domain (Core)",
            Self::Port => "Port / Interface",
            Self::Application => "Application / UseCase",
            Self::Adapter => "Adapter / Driver / BSP",
            Self::CompositionRoot => "Composition Root",
            Self::External => "External / Vendor HAL",
        }
    }

    pub fn color_hex(self) -> &'static str {
        match self {
            Self::Domain => "#e8e8e8",
            Self::Port => "#3fb950",
            Self::Application => "#a371f7",
            Self::Adapter => "#d29922",
            Self::CompositionRoot => "#d4d4d4",
            Self::External => "#888888",
        }
    }

    pub fn is_core(self) -> bool {
        matches!(self, Self::Domain | Self::Application)
    }
}

/// Optional `.nexa-arch.toml` layer mapping configuration.
#[derive(Debug, Clone)]
pub struct ArchRulesConfig {
    pub domain_dirs: Vec<String>,
    pub application_dirs: Vec<String>,
    pub port_dirs: Vec<String>,
    pub adapter_dirs: Vec<String>,
    pub composition_dirs: Vec<String>,
    pub vendor_patterns: Vec<String>,
    pub loaded_from_file: bool,
}

impl Default for ArchRulesConfig {
    fn default() -> Self {
        Self {
            domain_dirs: vec!["domain".into(), "core".into(), "model".into(), "entity".into()],
            application_dirs: vec!["usecase".into(), "application".into(), "service".into(), "app".into()],
            port_dirs: vec!["port".into(), "ports".into(), "interface".into(), "interfaces".into(), "api".into()],
            adapter_dirs: vec![
                "adapter".into(),
                "adapters".into(),
                "infra".into(),
                "infrastructure".into(),
                "driver".into(),
                "drivers".into(),
                "bsp".into(),
                "hal".into(),
                "platform".into(),
                "acl".into(),
            ],
            composition_dirs: vec!["main".into(), "cmd".into(), "bootstrap".into(), "entry".into()],
            vendor_patterns: vec![
                "stm32".into(),
                "esp_".into(),
                "nrf".into(),
                "freertos".into(),
                "hal_".into(),
                "driver_".into(),
                "bsp_".into(),
                "windows.h".into(),
                "sys/socket.h".into(),
                "sqlite3.h".into(),
                "curl/".into(),
                "openssl/".into(),
            ],
            loaded_from_file: false,
        }
    }
}

impl ArchRulesConfig {
    pub fn load_for_repo(repo_root: &Path) -> Self {
        let mut cfg = Self::default();
        let path = repo_root.join(".nexa-arch.toml");
        let Ok(text) = fs::read_to_string(&path) else {
            return cfg;
        };
        cfg.loaded_from_file = true;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            if let Some((key, val)) = line.split_once('=') {
                let items = parse_toml_string_list(val);
                if items.is_empty() {
                    continue;
                }
                match key.trim() {
                    "domain" => cfg.domain_dirs = items,
                    "application" => cfg.application_dirs = items,
                    "port" | "ports" => cfg.port_dirs = items,
                    "adapter" | "adapters" => cfg.adapter_dirs = items,
                    "composition_root" | "main" => cfg.composition_dirs = items,
                    "vendor_headers" => cfg.vendor_patterns = items,
                    _ => {}
                }
            }
        }
        cfg
    }

    pub fn classify_module(&self, module_name: &str, sample_file: &str) -> ArchLayer {
        let lower_mod = module_name.to_ascii_lowercase();
        let lower_file = sample_file.to_ascii_lowercase();
        let segs: Vec<&str> = lower_file.split('/').collect();

        if segs.iter().any(|s| self.composition_dirs.iter().any(|d| s == d))
            || lower_file.ends_with("/main.c")
            || lower_file.ends_with("/main.cpp")
            || lower_file == "main.c"
            || lower_file == "main.cpp"
        {
            return ArchLayer::CompositionRoot;
        }
        if segs.iter().any(|s| self.adapter_dirs.iter().any(|d| s == d))
            || self.adapter_dirs.iter().any(|d| lower_mod.contains(d))
        {
            return ArchLayer::Adapter;
        }
        if segs.iter().any(|s| self.port_dirs.iter().any(|d| s == d)) {
            return ArchLayer::Port;
        }
        if segs.iter().any(|s| self.domain_dirs.iter().any(|d| s == d))
            || self.domain_dirs.iter().any(|d| lower_mod.contains(d))
        {
            return ArchLayer::Domain;
        }
        if segs.iter().any(|s| self.application_dirs.iter().any(|d| s == d))
            || self.application_dirs.iter().any(|d| lower_mod.contains(d))
        {
            return ArchLayer::Application;
        }
        ArchLayer::Application
    }

    pub fn is_vendor_header(&self, include_target: &str) -> bool {
        let lower = include_target.to_ascii_lowercase();
        self.vendor_patterns.iter().any(|pat| lower.contains(pat))
    }
}

fn parse_toml_string_list(raw: &str) -> Vec<String> {
    let trimmed = raw.trim().trim_start_matches('[').trim_end_matches(']');
    trimmed
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchModuleNode {
    pub id: String,
    pub layer: ArchLayer,
    pub file_count: usize,
    pub consumer_interfaces: Vec<String>,
    pub violation_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Compliant,
    ConsumerInterfaceImpl,
    Violation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchDependencyEdge {
    pub from_module: String,
    pub to_module: String,
    pub file: String,
    pub line: usize,
    pub include_raw: String,
    pub kind: EdgeKind,
    pub rule_id: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchViolation {
    pub rule_id: String,
    pub severity: String, // "ERROR" | "WARN"
    pub from_module: String,
    pub to_module: String,
    pub file: String,
    pub line: usize,
    pub message: String,
    pub fix_hint: String,
}

/// Complete C/C++ DDD & Clean Architecture dependency graph audit report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchGraphReport {
    pub repo_path: String,
    pub elapsed_ms: f64,
    pub custom_config_loaded: bool,
    pub scanned_cpp_files: usize,
    pub health_score: u8,
    pub modules: Vec<ArchModuleNode>,
    pub edges: Vec<ArchDependencyEdge>,
    pub violations: Vec<ArchViolation>,
    pub consumer_interface_count: usize,
    pub violation_counts_by_rule: Vec<(String, usize)>,
    pub pruned_context_tokens: usize,
    pub pruned_context: String,
}

/// Runs an instant local C/C++ DDD & Clean Architecture dependency audit on `repo_root`.
pub fn analyze_cpp_architecture(repo_root: &Path) -> Result<ArchGraphReport> {
    let started = Instant::now();
    let cfg = ArchRulesConfig::load_for_repo(repo_root);

    let mut cpp_files = Vec::new();
    collect_cpp_files(repo_root, repo_root, &mut cpp_files, 0, 1500);
    cpp_files.sort();

    // Map filename / relative path -> module id for fast `#include` resolution.
    let mut file_to_module: BTreeMap<String, String> = BTreeMap::new();
    let mut basename_to_paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut module_files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut module_interfaces: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut file_contents: BTreeMap<String, String> = BTreeMap::new();

    for rel in &cpp_files {
        let module = infer_cpp_module(rel);
        file_to_module.insert(rel.clone(), module.clone());
        module_files.entry(module.clone()).or_default().push(rel.clone());
        if let Some(base) = Path::new(rel).file_name().and_then(|n| n.to_str()) {
            basename_to_paths
                .entry(base.to_string())
                .or_default()
                .push(rel.clone());
        }

        if let Ok(content) = fs::read_to_string(repo_root.join(rel)) {
            if is_header(rel) {
                let ifaces = detect_consumer_interfaces(&content);
                if !ifaces.is_empty() {
                    module_interfaces.entry(module).or_default().extend(ifaces);
                }
            }
            file_contents.insert(rel.clone(), content);
        }
    }

    let mut module_layers: BTreeMap<String, ArchLayer> = BTreeMap::new();
    for (m, files) in &module_files {
        let sample = files.first().map(|s| s.as_str()).unwrap_or(m.as_str());
        module_layers.insert(m.clone(), cfg.classify_module(m, sample));
    }

    let mut edges: Vec<ArchDependencyEdge> = Vec::new();
    let mut violations: Vec<ArchViolation> = Vec::new();
    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut external_nodes: BTreeSet<String> = BTreeSet::new();
    let mut seen_edge_keys: BTreeSet<(String, String, String)> = BTreeSet::new();

    for rel in &cpp_files {
        let Some(content) = file_contents.get(rel) else {
            continue;
        };
        let src_mod = file_to_module
            .get(rel)
            .cloned()
            .unwrap_or_else(|| "root".into());
        let src_layer = module_layers
            .get(&src_mod)
            .copied()
            .unwrap_or(ArchLayer::Application);

        // Check Rule 5: Core encapsulation (non-opaque struct in .h) & implicit heap/global state in .c/.cpp
        if src_layer.is_core() {
            check_six_walls_purity(rel, &src_mod, content, &mut violations);
        }

        let mut in_block_comment = false;
        for (idx, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if in_block_comment {
                if trimmed.contains("*/") {
                    in_block_comment = false;
                }
                continue;
            }
            if trimmed.starts_with("/*") {
                if !trimmed.contains("*/") {
                    in_block_comment = true;
                }
                continue;
            }
            if trimmed.starts_with("//") || trimmed.contains("arch-ignore:") {
                continue;
            }
            let Some((inc_target, is_system)) = parse_include_directive(trimmed) else {
                continue;
            };
            let line_no = idx + 1;

            // Resolve include target to local module or external vendor header.
            let resolved_path = resolve_include_path(rel, &inc_target, &file_to_module, &basename_to_paths);

            if let Some(target_rel) = resolved_path {
                let dst_mod = file_to_module
                    .get(&target_rel)
                    .cloned()
                    .unwrap_or_else(|| "root".into());
                if dst_mod == src_mod {
                    continue;
                }
                let dst_layer = module_layers
                    .get(&dst_mod)
                    .copied()
                    .unwrap_or(ArchLayer::Application);

                adj.entry(src_mod.clone()).or_default().insert(dst_mod.clone());

                // Determine edge kind & check architectural rules.
                let mut kind = EdgeKind::Compliant;
                let mut rule_id: Option<String> = None;
                let mut detail = format!("{} -> {}", src_layer.label(), dst_layer.label());

                let target_lower = target_rel.to_ascii_lowercase();
                if src_layer.is_core()
                    && (dst_layer == ArchLayer::Adapter || dst_layer == ArchLayer::CompositionRoot)
                {
                    kind = EdgeKind::Violation;
                    rule_id = Some("LAYER_INVERSION".into());
                    detail = format!(
                        "{} `{src_mod}` includes outer {} `{dst_mod}`",
                        src_layer.label(),
                        dst_layer.label()
                    );
                    violations.push(ArchViolation {
                        rule_id: "LAYER_INVERSION".into(),
                        severity: "ERROR".into(),
                        from_module: src_mod.clone(),
                        to_module: dst_mod.clone(),
                        file: rel.clone(),
                        line: line_no,
                        message: format!(
                            "Inner {} `{src_mod}` directly includes outer {} `{target_rel}`",
                            src_layer.label(),
                            dst_layer.label()
                        ),
                        fix_hint: format!(
                            "Invert dependency: define a consumer-driven `*_ops_t` (or pure virtual interface) inside `{src_mod}` and inject `{dst_mod}` from Composition Root (`main`)."
                        ),
                    });
                } else if src_layer.is_core()
                    && dst_layer.is_core()
                    && (target_lower.contains("/internal/")
                        || target_lower.contains("/private/")
                        || target_lower.contains("_internal.h")
                        || target_lower.contains("_priv.h"))
                {
                    kind = EdgeKind::Violation;
                    rule_id = Some("BOUNDED_CONTEXT_LEAK".into());
                    detail = format!("Cross-context include of private header `{target_rel}`");
                    violations.push(ArchViolation {
                        rule_id: "BOUNDED_CONTEXT_LEAK".into(),
                        severity: "ERROR".into(),
                        from_module: src_mod.clone(),
                        to_module: dst_mod.clone(),
                        file: rel.clone(),
                        line: line_no,
                        message: format!(
                            "`{src_mod}` bypasses aggregate/port boundary to include private `{target_rel}`"
                        ),
                        fix_hint: format!(
                            "Expose a minimal public port/ACL header in `{dst_mod}` or define a consumer role interface in `{src_mod}`."
                        ),
                    });
                } else if src_layer == ArchLayer::Adapter
                    && (dst_layer.is_core() || dst_layer == ArchLayer::Port)
                    && module_interfaces
                        .get(&dst_mod)
                        .map(|v| !v.is_empty())
                        .unwrap_or(false)
                {
                    kind = EdgeKind::ConsumerInterfaceImpl;
                    let ifaces = module_interfaces
                        .get(&dst_mod)
                        .map(|v| v.join(", "))
                        .unwrap_or_default();
                    detail = format!("Implements consumer interface: {ifaces}");
                }

                let key = (src_mod.clone(), dst_mod.clone(), inc_target.clone());
                if seen_edge_keys.insert(key) {
                    edges.push(ArchDependencyEdge {
                        from_module: src_mod.clone(),
                        to_module: dst_mod,
                        file: rel.clone(),
                        line: line_no,
                        include_raw: inc_target,
                        kind,
                        rule_id,
                        detail,
                    });
                }
            } else if src_layer.is_core() && cfg.is_vendor_header(&inc_target) {
                let ext_node = format!("ext:{}", vendor_bucket_name(&inc_target));
                external_nodes.insert(ext_node.clone());
                let key = (src_mod.clone(), ext_node.clone(), inc_target.clone());
                if seen_edge_keys.insert(key) {
                    edges.push(ArchDependencyEdge {
                        from_module: src_mod.clone(),
                        to_module: ext_node.clone(),
                        file: rel.clone(),
                        line: line_no,
                        include_raw: inc_target.clone(),
                        kind: EdgeKind::Violation,
                        rule_id: Some("DIP_CONCRETE_VENDOR".into()),
                        detail: format!(
                            "Core directly includes concrete vendor/HAL header `{}`",
                            inc_target
                        ),
                    });
                }
                violations.push(ArchViolation {
                    rule_id: "DIP_CONCRETE_VENDOR".into(),
                    severity: "ERROR".into(),
                    from_module: src_mod.clone(),
                    to_module: ext_node,
                    file: rel.clone(),
                    line: line_no,
                    message: format!(
                        "{} `{src_mod}` directly includes concrete vendor/HAL header `{}` (violates Consumer-Driven Interface)",
                        src_layer.label(),
                        if is_system { format!("<{inc_target}>") } else { format!("\"{inc_target}\"") }
                    ),
                    fix_hint: format!(
                        "Remove `{inc_target}` from `{rel}`; declare a minimal `*_ops_t` (1-4 function pointers) in `{src_mod}` and move `{inc_target}` into `adapter/` or `bsp/`."
                    ),
                });
            }
        }
    }

    // Rule 3: Detect all 2-node and multi-hop (3+ node) cyclic module dependencies.
    let cycles = detect_module_cycles(&adj);
    for cycle in &cycles {
        let chain = cycle.join(" -> ");
        let first = cycle.first().cloned().unwrap_or_default();
        let last = cycle.get(cycle.len().saturating_sub(2)).cloned().unwrap_or_else(|| first.clone());
        for pair in cycle.windows(2) {
            for e in &mut edges {
                if e.from_module == pair[0] && e.to_module == pair[1] {
                    e.kind = EdgeKind::Violation;
                    if e.rule_id.is_none() {
                        e.rule_id = Some("INCLUDE_CYCLE".into());
                    }
                }
            }
        }
        violations.push(ArchViolation {
            rule_id: "INCLUDE_CYCLE".into(),
            severity: "ERROR".into(),
            from_module: last.clone(),
            to_module: first.clone(),
            file: chain.clone(),
            line: 1,
            message: format!("Circular dependency cycle detected: `{chain}`"),
            fix_hint: "Break the cycle by extracting a consumer-driven port/interface header (`*_ops_t`) owned by the higher-level consumer.".into(),
        });
    }

    // Build module node summaries.
    let mut mod_violation_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut rule_counts: BTreeMap<String, usize> = BTreeMap::new();
    for v in &violations {
        *mod_violation_counts.entry(v.from_module.clone()).or_insert(0) += 1;
        *rule_counts.entry(v.rule_id.clone()).or_insert(0) += 1;
    }

    let mut modules: Vec<ArchModuleNode> = module_files
        .iter()
        .map(|(m, files)| {
            let mut ifaces = module_interfaces.get(m).cloned().unwrap_or_default();
            ifaces.sort();
            ifaces.dedup();
            ArchModuleNode {
                id: m.clone(),
                layer: module_layers.get(m).copied().unwrap_or(ArchLayer::Application),
                file_count: files.len(),
                consumer_interfaces: ifaces,
                violation_count: mod_violation_counts.get(m).copied().unwrap_or(0),
            }
        })
        .collect();

    for ext in external_nodes {
        modules.push(ArchModuleNode {
            id: ext,
            layer: ArchLayer::External,
            file_count: 1,
            consumer_interfaces: Vec::new(),
            violation_count: 0,
        });
    }
    modules.sort_by(|a, b| a.layer.ring_depth().cmp(&b.layer.ring_depth()).then_with(|| a.id.cmp(&b.id)));

    let consumer_interface_count: usize = modules.iter().map(|m| m.consumer_interfaces.len()).sum();
    let error_count = violations.iter().filter(|v| v.severity == "ERROR").count();
    let warn_count = violations.iter().filter(|v| v.severity != "ERROR").count();
    let penalty = (error_count * 15 + warn_count * 5).min(100);
    let health_score = (100usize.saturating_sub(penalty)) as u8;

    let mut violation_counts_by_rule: Vec<(String, usize)> = rule_counts.into_iter().collect();
    violation_counts_by_rule.sort_by(|a, b| b.1.cmp(&a.1));

    // Compact summary for optional AI enrichment (token-saving).
    let mut pruned = String::new();
    pruned.push_str(&format!(
        "CPP_ARCH files={} modules={} edges={} dip_interfaces={} violations={} score={}/100\n",
        cpp_files.len(),
        modules.len(),
        edges.len(),
        consumer_interface_count,
        violations.len(),
        health_score
    ));
    for v in violations.iter().take(12) {
        pruned.push_str(&format!(
            "VIOLATION {} {}:{} {} -> {} | {}\n",
            v.rule_id, v.file, v.line, v.from_module, v.to_module, v.message
        ));
    }
    let pruned_context_tokens = estimate_tokens(&pruned);

    Ok(ArchGraphReport {
        repo_path: repo_root.display().to_string(),
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        custom_config_loaded: cfg.loaded_from_file,
        scanned_cpp_files: cpp_files.len(),
        health_score,
        modules,
        edges,
        violations,
        consumer_interface_count,
        violation_counts_by_rule,
        pruned_context_tokens,
        pruned_context: pruned,
    })
}

/// Renders a dark-mode Clean Architecture layered dependency graph SVG with embedded icons,
/// green dashed DIP edges (`implements *_ops_t`), and thick red violation arrows (`#f85149`).
pub fn render_arch_graph_svg(
    report: &ArchGraphReport,
    icons: &IconRegistry,
    token_badge: &str,
) -> String {
    let mut lane_counts = [0usize; 4];
    for m in &report.modules {
        let idx = match m.layer {
            ArchLayer::Domain => 0,
            ArchLayer::Application | ArchLayer::Port => 1,
            ArchLayer::Adapter => 2,
            ArchLayer::CompositionRoot | ArchLayer::External => 3,
        };
        lane_counts[idx] += 1;
    }
    let max_per_lane = lane_counts.into_iter().max().unwrap_or(1).max(4);
    let lane_height = 68 + max_per_lane * 86;
    let bottom_y = 106 + lane_height + 16;
    let width = 1280usize;
    let height = bottom_y + 224;
    let net_icon = icons.resolve("network");
    let coins_icon = icons.resolve("coins");
    let alert_icon = icons.resolve("shield-alert");
    let ok_icon = icons.resolve("check-circle");

    let mut svg = String::new();
    let score_color = if report.health_score >= 80 {
        "#34d399"
    } else if report.health_score >= 50 {
        "#fbbf24"
    } else {
        "#f87171"
    };
    let clipped_badge: String = token_badge.chars().take(44).collect();
    svg.push_str(&format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
<defs>
  <linearGradient id="bg-grad" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0%" stop-color="#141414"/>
    <stop offset="100%" stop-color="#141414"/>
  </linearGradient>
  <marker id="arrow-ok" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
    <path d="M 0 1 L 10 5 L 0 9 z" fill="#38bdf8"/>
  </marker>
  <marker id="arrow-dip" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
    <path d="M 0 1 L 10 5 L 0 9 z" fill="#34d399"/>
  </marker>
  <marker id="arrow-viol" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse">
    <path d="M 0 1 L 10 5 L 0 9 z" fill="#f87171"/>
  </marker>
</defs>
<rect width="{width}" height="{height}" fill="url(#bg-grad)" rx="16"/>
<rect x="24" y="18" width="1232" height="76" fill="#1b1b1b" stroke="#2c2c2c" stroke-width="1.2" rx="12"/>"##
    ));

    svg.push_str(&format!(
        r##"<g transform="translate(42,38) scale(1.15)" stroke="#38bdf8" fill="none" stroke-width="2">{}</g>
<text x="82" y="49" fill="#e8e8e8" font-family="system-ui, -apple-system, sans-serif" font-size="18" font-weight="700">Nexa /arch — C/C++ Clean Architecture Graph</text>
<rect x="520" y="30" width="124" height="26" fill="#222222" stroke="{score_color}" stroke-width="1.2" rx="13"/>
<text x="582" y="47" text-anchor="middle" fill="{score_color}" font-family="monospace" font-size="12" font-weight="bold">Score {}/100</text>
<text x="82" y="75" fill="#888888" font-family="monospace" font-size="12">Files: {} · Modules: {} · DIP Interfaces: {} · Violations: {} · {:.1} ms</text>
<rect x="850" y="32" width="388" height="46" fill="#1c1c1c" stroke="#f59e0b" stroke-opacity="0.7" rx="10"/>
<g transform="translate(864,43) scale(0.9)" stroke="#fbbf24" fill="none" stroke-width="2">{}</g>
<text x="894" y="60" fill="#fde68a" font-family="monospace" font-size="11.5">{}</text>"##,
        strip_svg_wrapper(&net_icon.svg_markup),
        report.health_score,
        report.scanned_cpp_files,
        report.modules.len(),
        report.consumer_interface_count,
        report.violations.len(),
        report.elapsed_ms,
        strip_svg_wrapper(&coins_icon.svg_markup),
        escape_xml(&clipped_badge),
    ));

    // 4 Clean Architecture Swimlanes (Domain -> App/Port -> Adapter/BSP -> Composition/External)
    let lanes: [(&str, usize, &str); 4] = [
        ("RING 0 · DOMAIN (CORE)", 24, "#38bdf8"),
        ("RING 1 · APP & PORTS", 336, "#a78bfa"),
        ("RING 2 · ADAPTERS / BSP", 648, "#fbbf24"),
        ("RING 3 · MAIN & VENDOR", 960, "#888888"),
    ];
    for (title, lx, color) in lanes {
        svg.push_str(&format!(
            r##"<rect x="{lx}" y="110" width="296" height="{lane_height}" fill="#1b1b1b" stroke="#2c2c2c" rx="12"/>
<rect x="{lx}" y="110" width="296" height="32" fill="#1c1c1c" stroke="{color}" stroke-opacity="0.6" rx="12"/>
<text x="{}" y="131" fill="{color}" font-family="monospace" font-size="11.5" font-weight="bold">{}</text>"##,
            lx + 14,
            escape_xml(title),
        ));
    }

    // Place module boxes inside swimlanes and remember centers for edges.
    let mut lane_y = [154usize; 4];
    let mut node_pos: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new(); // (x, y, w, h)

    for m in &report.modules {
        let lane_idx = match m.layer {
            ArchLayer::Domain => 0,
            ArchLayer::Application | ArchLayer::Port => 1,
            ArchLayer::Adapter => 2,
            ArchLayer::CompositionRoot | ArchLayer::External => 3,
        };
        let x = lanes[lane_idx].1 + 18;
        let y = lane_y[lane_idx];
        lane_y[lane_idx] += 86;
        let w = 260usize;
        let h = 68usize;
        node_pos.insert(m.id.clone(), (x, y, w, h));

        let stroke = if m.violation_count > 0 {
            "#f85149"
        } else if !m.consumer_interfaces.is_empty() {
            "#3fb950"
        } else {
            m.layer.color_hex()
        };
        let badge_icon = if m.violation_count > 0 {
            strip_svg_wrapper(&alert_icon.svg_markup)
        } else {
            strip_svg_wrapper(&ok_icon.svg_markup)
        };
        let subtitle = if !m.consumer_interfaces.is_empty() {
            format!("DIP: {}", m.consumer_interfaces.join(", "))
        } else {
            format!("{} files · {} viol", m.file_count, m.violation_count)
        };
        let clipped_sub: String = subtitle.chars().take(34).collect();
        let clipped_id: String = m.id.chars().take(24).collect();

        svg.push_str(&format!(
            r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#0d1117" stroke="{stroke}" stroke-width="{}" rx="8"/>
<g transform="translate({},{}) scale(0.8)" stroke="{stroke}" fill="none" stroke-width="2">{badge_icon}</g>
<text x="{}" y="{}" fill="#f0f6fc" font-family="monospace" font-size="13" font-weight="bold">{}</text>
<text x="{}" y="{}" fill="#888888" font-family="monospace" font-size="11">{}</text>"##,
            if m.violation_count > 0 { 2.5 } else { 1.5 },
            x + 10,
            y + 12,
            x + 36,
            y + 28,
            escape_xml(&clipped_id),
            x + 14,
            y + 52,
            escape_xml(&clipped_sub),
        ));
    }

    // Draw dependency arrows (compliant first, DIP second, red violations on top!).
    let mut ordered_edges: Vec<&ArchDependencyEdge> = report.edges.iter().collect();
    ordered_edges.sort_by_key(|e| match e.kind {
        EdgeKind::Compliant => 0,
        EdgeKind::ConsumerInterfaceImpl => 1,
        EdgeKind::Violation => 2,
    });

    let violation_edge_count = ordered_edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Violation)
        .count();
    let show_edge_labels = violation_edge_count <= 8;
    for (idx, e) in ordered_edges.iter().enumerate() {
        let (Some(&(sx, sy, sw, sh)), Some(&(tx, ty, tw, th))) =
            (node_pos.get(&e.from_module), node_pos.get(&e.to_module))
        else {
            continue;
        };
        let (x1, y1, x2, y2) = if sx < tx {
            (sx + sw, sy + sh / 2, tx, ty + th / 2)
        } else if sx > tx {
            (sx, sy + sh / 2, tx + tw, ty + th / 2)
        } else {
            (sx + sw / 2, sy + sh, tx + tw / 2, ty)
        };
        let bend = ((idx % 4) as i32 - 1) * 18;
        let cx = ((x1 + x2) / 2) as i32;
        let cy = ((y1 + y2) / 2) as i32 + bend;

        let (color, width_px, dash, marker) = match e.kind {
            EdgeKind::Compliant => ("#e8e8e8", "1.6", "", "url(#arrow-ok)"),
            EdgeKind::ConsumerInterfaceImpl => ("#3fb950", "2.2", "6,4", "url(#arrow-dip)"),
            EdgeKind::Violation => ("#f85149", "3.2", "", "url(#arrow-viol)"),
        };

        svg.push_str(&format!(
            r##"<path d="M {x1} {y1} Q {cx} {cy} {x2} {y2}" fill="none" stroke="{color}" stroke-width="{width_px}" stroke-dasharray="{dash}" marker-end="{marker}"/>"##
        ));

        if e.kind == EdgeKind::Violation && show_edge_labels {
            let label = e.rule_id.as_deref().unwrap_or("VIOLATION");
            svg.push_str(&format!(
                r##"<rect x="{}" y="{}" width="142" height="20" fill="#450a0a" stroke="#f87171" rx="5"/>
<text x="{}" y="{}" fill="#fecaca" font-family="monospace" font-size="10" font-weight="bold">! {}</text>"##,
                cx - 71,
                cy - 12,
                cx - 63,
                cy + 2,
                escape_xml(label)
            ));
        } else if e.kind == EdgeKind::ConsumerInterfaceImpl && show_edge_labels {
            svg.push_str(&format!(
                r##"<rect x="{}" y="{}" width="92" height="18" fill="#0f2d1a" stroke="#3fb950" rx="4"/>
<text x="{}" y="{}" fill="#aff5b4" font-family="monospace" font-size="10">DIP impl</text>"##,
                cx - 46,
                cy - 10,
                cx - 34,
                cy + 3
            ));
        }
    }

    // Bottom panel: Red Violations & DIP Fix Hints
    svg.push_str(&format!(
        r##"<rect x="24" y="{bottom_y}" width="1232" height="208" fill="#161b22" stroke="#30363d" rx="10"/>
<text x="42" y="{}" fill="#f85149" font-family="sans-serif" font-size="15" font-weight="bold">Highlighted Dependency Violations &amp; Consumer-Driven Interface (DIP) Fixes</text>
<text x="720" y="{}" fill="#888888" font-family="monospace" font-size="11">Legend: [Red Thick]=Violation · [Green Dashed]=DIP *_ops_t Impl · [Blue]=Compliant</text>"##,
        bottom_y + 26,
        bottom_y + 26,
    ));

    if report.violations.is_empty() {
        svg.push_str(&format!(
            r##"<text x="42" y="{}" fill="#3fb950" font-family="monospace" font-size="13">Zero Clean Architecture / DDD dependency violations detected.</text>"##,
            bottom_y + 64
        ));
    } else {
        let mut vy = bottom_y + 54;
        for v in report.violations.iter().take(5) {
            let line_txt = format!(
                "[{}] {}:{} | {} -> {} | {}",
                v.rule_id, v.file, v.line, v.from_module, v.to_module, v.message
            );
            let clipped: String = line_txt.chars().take(122).collect();
            svg.push_str(&format!(
                r##"<text x="42" y="{vy}" fill="#ffdcd7" font-family="monospace" font-size="11">{}</text>"##,
                escape_xml(&clipped)
            ));
            vy += 28;
        }
    }

    svg.push_str("</svg>");
    svg
}

fn collect_cpp_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<String>,
    depth: usize,
    max_files: usize,
) {
    if depth > 7 || out.len() >= max_files {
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
                "target" | "build" | "dist" | "node_modules" | "third_party" | "vendor" | "out"
            )
        {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_cpp_files(root, &path, out, depth + 1, max_files);
        } else if ft.is_file() && is_cpp_file(&name_str) {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn is_cpp_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hh", ".hxx"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn is_header(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    [".h", ".hpp", ".hh", ".hxx"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn infer_cpp_module(rel: &str) -> String {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() == 1 {
        return "root".into();
    }
    if matches!(parts[0], "src" | "include" | "components" | "modules" | "lib") && parts.len() >= 3 {
        return format!("{}/{}", parts[0], parts[1]);
    }
    if parts.len() >= 3 && matches!(parts[1], "internal" | "private" | "inc" | "src") {
        return parts[0].to_string();
    }
    parts[0].to_string()
}

fn parse_include_directive(trimmed: &str) -> Option<(String, bool)> {
    let after_hash = trimmed.strip_prefix('#')?.trim_start();
    let rest = after_hash.strip_prefix("include")?.trim();
    if let Some(inner) = rest.strip_prefix('"') {
        let end = inner.find('"')?;
        Some((inner[..end].to_string(), false))
    } else if let Some(inner) = rest.strip_prefix('<') {
        let end = inner.find('>')?;
        Some((inner[..end].to_string(), true))
    } else {
        None
    }
}

fn resolve_include_path(
    src_rel: &str,
    inc_target: &str,
    file_to_module: &BTreeMap<String, String>,
    basename_to_paths: &BTreeMap<String, Vec<String>>,
) -> Option<String> {
    let norm = inc_target.replace('\\', "/");
    if file_to_module.contains_key(&norm) {
        return Some(norm);
    }
    // Try relative to current file directory.
    if let Some(parent) = Path::new(src_rel).parent() {
        let candidate = normalize_rel_path(&parent.join(&norm).to_string_lossy().replace('\\', "/"));
        if file_to_module.contains_key(&candidate) {
            return Some(candidate);
        }
    }
    // Suffix match across known repo paths.
    for path in file_to_module.keys() {
        if path.ends_with(&format!("/{norm}")) || path == &norm {
            return Some(path.clone());
        }
    }
    // Basename fallback if unambiguous.
    if let Some(base) = Path::new(&norm).file_name().and_then(|n| n.to_str()) {
        if let Some(candidates) = basename_to_paths.get(base) {
            if candidates.len() == 1 {
                return Some(candidates[0].clone());
            }
        }
    }
    None
}

fn normalize_rel_path(path: &str) -> String {
    let mut stack: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            s => stack.push(s),
        }
    }
    stack.join("/")
}

fn detect_consumer_interfaces(header_text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in header_text.lines() {
        let t = line.trim();
        if t.contains("_ops_t") || t.contains("_vtable_t") || t.contains("_if_t") {
            for tok in t.split(|c: char| !c.is_alphanumeric() && c != '_') {
                if tok.ends_with("_ops_t") || tok.ends_with("_vtable_t") || tok.ends_with("_if_t") {
                    found.push(tok.to_string());
                }
            }
        }
        if t.starts_with("virtual ") && t.contains("= 0;") {
            found.push("C++ pure-virtual".into());
        }
    }
    found.sort();
    found.dedup();
    found
}

fn check_six_walls_purity(
    rel: &str,
    src_mod: &str,
    content: &str,
    violations: &mut Vec<ArchViolation>,
) {
    let lower_rel = rel.to_ascii_lowercase();
    if lower_rel.contains("_test.") || lower_rel.contains("/test/") {
        return;
    }

    if is_header(rel) {
        let mut in_struct = false;
        let mut has_fn_ptr = false;
        let mut struct_line = 0usize;
        let mut struct_name = String::new();
        for (idx, line) in content.lines().enumerate() {
            let t = line.trim();
            if t.starts_with("//") || t.contains("arch-ignore:") {
                continue;
            }
            if (t.starts_with("typedef struct ") || t.starts_with("struct ")) && t.contains('{') {
                in_struct = true;
                has_fn_ptr = t.contains("(*");
                struct_line = idx + 1;
                struct_name = t
                    .split_whitespace()
                    .nth(if t.starts_with("typedef") { 2 } else { 1 })
                    .unwrap_or("struct")
                    .trim_end_matches('{')
                    .to_string();
            } else if in_struct && t.contains("(*") {
                has_fn_ptr = true;
            }
            if in_struct && t.contains('}') {
                let tail = t.trim_end_matches(';').trim();
                let alias = tail.rsplit('}').next().unwrap_or("").trim();
                let display_name = if !struct_name.is_empty() && struct_name != "{" {
                    struct_name.as_str()
                } else if !alias.is_empty() {
                    alias
                } else {
                    "<anonymous>"
                };
                let exempt = is_exempt_value_type(display_name) || is_exempt_value_type(tail) || has_fn_ptr;
                if !exempt {
                    violations.push(ArchViolation {
                        rule_id: "ENCAPSULATION_OR_ALLOC".into(),
                        severity: "WARN".into(),
                        from_module: src_mod.to_string(),
                        to_module: src_mod.to_string(),
                        file: rel.to_string(),
                        line: struct_line,
                        message: format!(
                            "Core header `{rel}` exposes mutable struct `{display_name}` body (not Opaque Pointer)"
                        ),
                        fix_hint: "Expose only `typedef struct foo_ctx foo_ctx_t;` in `.h` and move fields into `.c` (or suffix value types with `_cfg_t` / `_ops_t`).".into(),
                    });
                }
                in_struct = false;
                has_fn_ptr = false;
            }
        }
    } else {
        let mut flagged_heap = false;
        let mut flagged_static = false;
        for (idx, line) in content.lines().enumerate() {
            let t = line.trim();
            if t.starts_with("//") || t.starts_with("/*") || t.contains("arch-ignore:") {
                continue;
            }
            if !flagged_heap
                && (t.contains("malloc(") || t.contains("calloc(") || t.contains("realloc(") || t.contains(" new "))
            {
                flagged_heap = true;
                violations.push(ArchViolation {
                    rule_id: "ENCAPSULATION_OR_ALLOC".into(),
                    severity: "WARN".into(),
                    from_module: src_mod.to_string(),
                    to_module: "heap".into(),
                    file: rel.to_string(),
                    line: idx + 1,
                    message: format!("Core module `{src_mod}` performs implicit heap allocation (`{}`)", truncate_short(t, 48)),
                    fix_hint: "Apply User-Alloc wall: accept caller-owned buffer or explicit allocator ops from Composition Root.".into(),
                });
            }
            // Detect non-const file-scope or function-local mutable static state (breaks multi-instance reentrancy).
            if !flagged_static
                && t.starts_with("static ")
                && !t.contains(" const ")
                && !t.starts_with("static const ")
                && !t.contains('(')
                && t.ends_with(';')
            {
                flagged_static = true;
                violations.push(ArchViolation {
                    rule_id: "ENCAPSULATION_OR_ALLOC".into(),
                    severity: "WARN".into(),
                    from_module: src_mod.to_string(),
                    to_module: "global-static".into(),
                    file: rel.to_string(),
                    line: idx + 1,
                    message: format!("Core module `{src_mod}` declares mutable static state (`{}`)", truncate_short(t, 48)),
                    fix_hint: "Move mutable state into a caller-allocated instance struct (`ctx_t`) for 100% reentrancy.".into(),
                });
            }
        }
    }
}

fn is_exempt_value_type(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["_cfg", "config", "_ops", "vtable", "_if", "event", "snapshot", "result", "dto"]
        .iter()
        .any(|pat| lower.contains(pat))
}

fn vendor_bucket_name(inc: &str) -> String {
    inc.split('/').next().unwrap_or(inc).to_string()
}

fn detect_module_cycles(adj: &BTreeMap<String, BTreeSet<String>>) -> Vec<Vec<String>> {
    let mut state: BTreeMap<String, u8> = BTreeMap::new(); // 0=unvisited, 1=visiting, 2=done
    let mut stack: Vec<String> = Vec::new();
    let mut seen_sigs: BTreeSet<String> = BTreeSet::new();
    let mut cycles: Vec<Vec<String>> = Vec::new();

    fn dfs(
        u: &str,
        adj: &BTreeMap<String, BTreeSet<String>>,
        state: &mut BTreeMap<String, u8>,
        stack: &mut Vec<String>,
        seen_sigs: &mut BTreeSet<String>,
        cycles: &mut Vec<Vec<String>>,
    ) {
        state.insert(u.to_string(), 1);
        stack.push(u.to_string());
        if let Some(neighbors) = adj.get(u) {
            for v in neighbors {
                match state.get(v).copied().unwrap_or(0) {
                    0 => dfs(v, adj, state, stack, seen_sigs, cycles),
                    1 => {
                        if let Some(pos) = stack.iter().position(|n| n == v) {
                            let mut cyc: Vec<String> = stack[pos..].to_vec();
                            // Canonicalize cycle rotation for deduplication.
                            if let Some((min_idx, _)) = cyc.iter().enumerate().min_by(|a, b| a.1.cmp(b.1)) {
                                cyc.rotate_left(min_idx);
                            }
                            let sig = cyc.join("->");
                            if seen_sigs.insert(sig) {
                                if let Some(first) = cyc.first().cloned() {
                                    cyc.push(first);
                                }
                                cycles.push(cyc);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        state.insert(u.to_string(), 2);
    }

    for node in adj.keys() {
        if state.get(node).copied().unwrap_or(0) == 0 {
            dfs(node, adj, &mut state, &mut stack, &mut seen_sigs, &mut cycles);
        }
    }
    cycles
}

fn strip_svg_wrapper(markup: &str) -> &str {
    let inner = markup.find('>').map(|i| &markup[i + 1..]).unwrap_or(markup);
    inner.strip_suffix("</svg>").unwrap_or(inner)
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn truncate_short(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cpp_ddd_clean_arch_violations_dip_edges_and_renders_svg() {
        let dir = std::env::temp_dir().join(format!("nexa_cpp_arch_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("domain")).unwrap();
        fs::create_dir_all(dir.join("adapter")).unwrap();
        fs::create_dir_all(dir.join("main")).unwrap();

        // Consumer-driven interface in domain + intentional violation (includes hal_uart.h & adapter)
        fs::write(
            dir.join("domain/meter.h"),
            "typedef struct meter_transport_ops {\n    int (*send)(const unsigned char* buf, int len);\n} meter_transport_ops_t;\n\ntypedef struct meter_ctx meter_ctx_t;\n",
        )
        .unwrap();
        fs::write(
            dir.join("domain/meter.c"),
            "#include \"meter.h\"\n#include \"hal_uart.h\"\n#include \"../adapter/uart_adapter.h\"\nvoid* leak(void) { return malloc(64); }\n",
        )
        .unwrap();
        // Adapter implementing consumer-driven interface (valid DIP!)
        fs::write(
            dir.join("adapter/uart_adapter.h"),
            "#include \"../domain/meter.h\"\nextern const meter_transport_ops_t UART_OPS;\n",
        )
        .unwrap();
        fs::write(
            dir.join("main/main.c"),
            "#include \"../domain/meter.h\"\n#include \"../adapter/uart_adapter.h\"\nint main(void) { return 0; }\n",
        )
        .unwrap();

        let rep = analyze_cpp_architecture(&dir).unwrap();
        assert_eq!(rep.scanned_cpp_files, 4);
        assert!(rep.consumer_interface_count >= 1);

        let rules: BTreeSet<&str> = rep.violations.iter().map(|v| v.rule_id.as_str()).collect();
        assert!(rules.contains("LAYER_INVERSION"), "expected LAYER_INVERSION, got {rules:?}");
        assert!(rules.contains("DIP_CONCRETE_VENDOR"), "expected DIP_CONCRETE_VENDOR, got {rules:?}");
        assert!(rules.contains("INCLUDE_CYCLE"), "expected INCLUDE_CYCLE, got {rules:?}");
        assert!(rules.contains("ENCAPSULATION_OR_ALLOC"), "expected ENCAPSULATION_OR_ALLOC, got {rules:?}");

        let icons = IconRegistry::with_builtin_icons();
        let svg = render_arch_graph_svg(&rep, &icons, "🪙 0 tok · LOCAL INSTANT");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("#f85149")); // red violation arrows
        assert!(svg.contains("LAYER_INVERSION"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_3_node_cycle_spaced_include_mutable_static_and_dynamic_svg_height() {
        let dir = std::env::temp_dir().join(format!("nexa_cpp_cycle3_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for m in ["alpha", "beta", "gamma"] {
            fs::create_dir_all(dir.join(m)).unwrap();
        }
        fs::create_dir_all(dir.join("domain")).unwrap();
        fs::write(dir.join("alpha/a.h"), "#  include \"../beta/b.h\"\n").unwrap();
        fs::write(dir.join("beta/b.h"), "#include \"../gamma/c.h\"\n").unwrap();
        fs::write(dir.join("gamma/c.h"), "#include \"../alpha/a.h\"\n").unwrap();
        fs::write(
            dir.join("domain/core.c"),
            "/* #include \"stm32f4xx.h\" */\nstatic int g_counter = 0;\n",
        )
        .unwrap();

        let rep = analyze_cpp_architecture(&dir).unwrap();
        assert!(
            !rep.violations.iter().any(|v| v.rule_id == "DIP_CONCRETE_VENDOR"),
            "commented-out include should not trigger violation"
        );
        assert!(
            rep.violations.iter().any(|v| v.rule_id == "INCLUDE_CYCLE" && v.file.contains("alpha -> beta -> gamma -> alpha")),
            "expected 3-node cycle, got {:?}",
            rep.violations
        );
        assert!(
            rep.violations.iter().any(|v| v.rule_id == "ENCAPSULATION_OR_ALLOC" && v.to_module == "global-static"),
            "expected mutable static violation"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exported_svg_has_no_unescaped_ampersands() {
        let rep = ArchGraphReport {
            repo_path: "repo & docs".into(),
            elapsed_ms: 1.2,
            custom_config_loaded: false,
            scanned_cpp_files: 3,
            health_score: 92,
            modules: vec![],
            edges: vec![],
            violations: vec![],
            consumer_interface_count: 1,
            violation_counts_by_rule: vec![],
            pruned_context_tokens: 0,
            pruned_context: String::new(),
        };
        let icons = IconRegistry::with_builtin_icons();
        let svg = render_arch_graph_svg(&rep, &icons, "0 tok & 100% saved <fast>");
        assert!(svg.contains("RING 1 · APP &amp; PORTS"));
        assert!(svg.contains("RING 3 · MAIN &amp; VENDOR"));
        let bytes = svg.as_bytes();
        for i in 0..bytes.len() {
            if bytes[i] == b'&' {
                let tail = &svg[i..];
                assert!(
                    tail.starts_with("&amp;")
                        || tail.starts_with("&lt;")
                        || tail.starts_with("&gt;")
                        || tail.starts_with("&quot;")
                        || tail.starts_with("&apos;")
                        || tail.starts_with("&#"),
                    "found unescaped ampersand near: {}",
                    &tail[..tail.len().min(32)]
                );
            }
        }
    }
}
