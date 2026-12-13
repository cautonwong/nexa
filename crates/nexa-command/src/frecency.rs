//! Frecency-Ranked Context-Aware Command Palette & Inline Shortcut Trainer.
//!
//! Grounded in Raycast ("the hotkey, the rank order, the verbs are the app") and
//! Linear / Evil Martians 2026 developer-tool UX patterns:
//! - Combines **fuzzy subsequence matching** (returning exact matched character indices
//!   for UI highlighting) with **exponential-decay Frecency** (frequency × recency half-life)
//!   and **active-context boosting** (commands matching the active workspace/panel rank first).
//! - Attaches inline shortcut hints so every palette invocation teaches muscle memory
//!   as a side effect, and tracks palette vs. direct-shortcut adoption.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::CommandSpec;

/// Usage statistics recorded per command ID for frecency ranking and shortcut learning.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandUsageStats {
    pub total_runs: u64,
    pub runs_via_shortcut: u64,
    pub last_used_ms: u64,
}

/// Ranked search result returned to the Command Palette UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaletteSearchHit {
    pub command: CommandSpec,
    pub score: f64,
    /// Character indices in `command.title` matched by the fuzzy query (for bold highlighting).
    pub title_match_indices: Vec<usize>,
    /// True if `command.when` matches the currently active workspace/panel context.
    pub context_matched: bool,
    /// Inline shortcut badge to teach keyboard muscle memory.
    pub shortcut_hint: Option<String>,
}

/// Persistent frecency ledger & contextual fuzzy ranker for the global Command Palette.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrecencyPaletteRanker {
    /// Half-life in milliseconds for recency decay (default: 72 hours).
    pub half_life_ms: f64,
    stats: BTreeMap<String, CommandUsageStats>,
}

impl Default for FrecencyPaletteRanker {
    fn default() -> Self {
        Self {
            half_life_ms: 72.0 * 3_600.0 * 1_000.0,
            stats: BTreeMap::new(),
        }
    }
}

impl FrecencyPaletteRanker {
    pub fn new(half_life_ms: f64) -> Self {
        Self {
            half_life_ms: half_life_ms.max(1.0),
            stats: BTreeMap::new(),
        }
    }

    /// Records a command execution from either the Command Palette or a direct keybinding.
    pub fn record_execution(&mut self, command_id: &str, now_ms: u64, via_shortcut: bool) {
        let entry = self.stats.entry(command_id.to_string()).or_default();
        entry.total_runs = entry.total_runs.saturating_add(1);
        if via_shortcut {
            entry.runs_via_shortcut = entry.runs_via_shortcut.saturating_add(1);
        }
        entry.last_used_ms = now_ms;
    }

    /// Returns shortcut mastery ratio (`0.0..=1.0`) for telemetry / discoverability diagnostics.
    pub fn shortcut_adoption_rate(&self, command_id: &str) -> f64 {
        let Some(s) = self.stats.get(command_id) else {
            return 0.0;
        };
        if s.total_runs == 0 {
            0.0
        } else {
            s.runs_via_shortcut as f64 / s.total_runs as f64
        }
    }

    /// Computes exponential-decay frecency score for a command at `now_ms`.
    pub fn frecency_score(&self, command_id: &str, now_ms: u64) -> f64 {
        let Some(s) = self.stats.get(command_id) else {
            return 0.0;
        };
        if s.total_runs == 0 {
            return 0.0;
        }
        let age_ms = now_ms.saturating_sub(s.last_used_ms) as f64;
        let decay = 0.5_f64.powf(age_ms / self.half_life_ms);
        (1.0 + (s.total_runs as f64).ln_1p()) * decay * 40.0
    }

    /// Ranks candidate commands by fuzzy match quality + active context boost + frecency.
    pub fn rank(
        &self,
        commands: &[CommandSpec],
        query: &str,
        active_context: Option<&str>,
        now_ms: u64,
    ) -> Vec<PaletteSearchHit> {
        let q = query.trim();
        let mut hits = Vec::new();

        for cmd in commands {
            let context_matched = match (&cmd.when, active_context) {
                (Some(when), Some(ctx)) => when == ctx,
                _ => false,
            };

            let (fuzzy_score, indices) = if q.is_empty() {
                (10.0, Vec::new())
            } else if let Some((s, idx)) = fuzzy_subsequence_match(&cmd.title, q) {
                (s, idx)
            } else if let Some((s, _)) = fuzzy_subsequence_match(&cmd.category, q) {
                (s * 0.7, Vec::new())
            } else if let Some((s, _)) = fuzzy_subsequence_match(&cmd.id, q) {
                (s * 0.6, Vec::new())
            } else {
                continue;
            };

            let context_boost = if context_matched { 35.0 } else { 0.0 };
            let frecency = self.frecency_score(&cmd.id, now_ms);
            let total_score = fuzzy_score + context_boost + frecency;

            hits.push(PaletteSearchHit {
                shortcut_hint: cmd.default_keystroke.clone(),
                command: cmd.clone(),
                score: total_score,
                title_match_indices: indices,
                context_matched,
            });
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.command.title.cmp(&b.command.title))
        });
        hits
    }
}

/// Case-insensitive fuzzy subsequence matcher favoring word-boundary and consecutive hits.
pub fn fuzzy_subsequence_match(haystack: &str, needle: &str) -> Option<(f64, Vec<usize>)> {
    let h_chars: Vec<char> = haystack.chars().collect();
    let n_chars: Vec<char> = needle.chars().flat_map(|c| c.to_lowercase()).collect();
    if n_chars.is_empty() {
        return Some((0.0, Vec::new()));
    }

    // Pass 1: try matching word-start initials first (Raycast / VS Code style: "pmr" -> Poll Meter Registers).
    let is_word_start = |idx: usize| -> bool {
        if idx == 0 {
            return true;
        }
        matches!(h_chars[idx - 1], ' ' | '-' | '_' | '.' | ':')
    };
    let mut matched = Vec::with_capacity(n_chars.len());
    let mut ni = 0usize;
    for (hi, ch) in h_chars.iter().enumerate() {
        if is_word_start(hi) && ch.to_lowercase().next().unwrap_or(*ch) == n_chars[ni] {
            matched.push(hi);
            ni += 1;
            if ni == n_chars.len() {
                break;
            }
        }
    }
    // Pass 2: fallback to standard greedy subsequence matching.
    if ni != n_chars.len() {
        matched.clear();
        ni = 0;
        for (hi, ch) in h_chars.iter().enumerate() {
            let lower = ch.to_lowercase().next().unwrap_or(*ch);
            if lower == n_chars[ni] {
                matched.push(hi);
                ni += 1;
                if ni == n_chars.len() {
                    break;
                }
            }
        }
        if ni != n_chars.len() {
            return None;
        }
    }

    let mut score = 50.0;
    for (pos, &idx) in matched.iter().enumerate() {
        if idx == 0 {
            score += 15.0; // Prefix match bonus
        } else {
            let prev = h_chars[idx - 1];
            if prev == ' ' || prev == '-' || prev == '_' || prev == '.' || prev == ':' {
                score += 10.0; // Word-boundary bonus
            }
        }
        if pos > 0 && idx == matched[pos - 1] + 1 {
            score += 8.0; // Consecutive char bonus
        }
    }
    // Slight penalty for long titles so tight matches win.
    score -= (h_chars.len() as f64) * 0.2;
    Some((score.max(1.0), matched))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_commands() -> Vec<CommandSpec> {
        vec![
            CommandSpec {
                id: "meter.poll_now".into(),
                title: "Poll Meter Registers".into(),
                category: "Meter".into(),
                default_keystroke: Some("Ctrl+Shift+P".into()),
                when: Some("hardware-console".into()),
            },
            CommandSpec {
                id: "workspace.split_right".into(),
                title: "Split Panel Right".into(),
                category: "Workspace".into(),
                default_keystroke: Some("Ctrl+\\".into()),
                when: None,
            },
            CommandSpec {
                id: "data.explain_plan".into(),
                title: "Explain SQL Query Plan".into(),
                category: "Data".into(),
                default_keystroke: Some("Ctrl+Shift+E".into()),
                when: Some("data-studio".into()),
            },
        ]
    }

    #[test]
    fn ranks_by_context_frecency_and_returns_fuzzy_highlight_indices() {
        let cmds = sample_commands();
        let mut ranker = FrecencyPaletteRanker::default();
        let t0 = 1_700_000_000_000u64;

        // User frequently runs `workspace.split_right` via shortcut.
        ranker.record_execution("workspace.split_right", t0, true);
        ranker.record_execution("workspace.split_right", t0 + 1_000, true);
        ranker.record_execution("workspace.split_right", t0 + 2_000, false);
        assert!((ranker.shortcut_adoption_rate("workspace.split_right") - (2.0 / 3.0)).abs() < 1e-6);

        // With empty query in `hardware-console` context, `meter.poll_now` gets context boost,
        // while `workspace.split_right` has strong frecency; both appear with shortcut hints.
        let hits = ranker.rank(&cmds, "", Some("hardware-console"), t0 + 3_000);
        assert_eq!(hits.len(), 3);
        assert!(hits.iter().any(|h| h.command.id == "meter.poll_now" && h.context_matched));

        // Fuzzy query "pmr" matches "Poll Meter Registers" at word boundaries [0, 5, 11].
        let fuzzy = ranker.rank(&cmds, "pmr", Some("hardware-console"), t0 + 3_000);
        assert_eq!(fuzzy.len(), 1);
        assert_eq!(fuzzy[0].command.id, "meter.poll_now");
        assert_eq!(fuzzy[0].title_match_indices, vec![0, 5, 11]);
        assert_eq!(fuzzy[0].shortcut_hint.as_deref(), Some("Ctrl+Shift+P"));
    }
}
