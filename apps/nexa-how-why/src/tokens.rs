//! Token-saving context pruner and real-time token consumption ledger.
//!
//! Designed to minimize LLM token spend on `/how` and `/why` codebase queries:
//! - Strips comments, blank lines, and oversized bodies locally before sending context
//! - Caps prompt context strictly within `max_context_tokens`
//! - Tracks live per-query and cumulative session `prompt`, `completion`, `cached`, and
//!   `pruned_saved` token counts plus estimated USD cost.

use serde::{Deserialize, Serialize};

/// Configurable token-saving policy for `/how` and `/why` queries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenBudgetConfig {
    pub max_context_tokens: usize,
    pub max_output_tokens: usize,
    pub strip_comments_and_blanks: bool,
    pub enable_sqlite_cache: bool,
    /// Input cost per 1M tokens in USD (default $0.50 for fast models).
    pub input_usd_per_1m: f64,
    /// Output cost per 1M tokens in USD (default $1.50 for fast models).
    pub output_usd_per_1m: f64,
}

impl Default for TokenBudgetConfig {
    fn default() -> Self {
        Self {
            max_context_tokens: 2_000,
            max_output_tokens: 650,
            strip_comments_and_blanks: true,
            enable_sqlite_cache: true,
            input_usd_per_1m: 0.50,
            output_usd_per_1m: 1.50,
        }
    }
}

/// Real-time token consumption & savings telemetry rendered in the UI.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenUsageSnapshot {
    pub last_prompt_tokens: usize,
    pub last_completion_tokens: usize,
    pub last_cache_read_tokens: usize,
    pub last_saved_tokens: usize,
    pub last_from_cache: bool,
    pub last_local_only: bool,
    pub session_prompt_tokens: usize,
    pub session_completion_tokens: usize,
    pub total_tokens: usize,
    pub session_cache_read_tokens: usize,
    pub session_saved_tokens: usize,
    pub session_cache_hits: usize,
    pub session_queries: usize,
    pub estimated_cost_usd: f64,
}

impl TokenUsageSnapshot {
    pub fn session_total_tokens(&self) -> usize {
        self.session_prompt_tokens
            .saturating_add(self.session_completion_tokens)
    }

    /// Percentage of potential raw tokens avoided via local pruning + SQLite caching.
    pub fn savings_ratio_pct(&self) -> f64 {
        let total_potential = self
            .session_prompt_tokens
            .saturating_add(self.session_saved_tokens);
        if total_potential == 0 {
            100.0
        } else {
            (self.session_saved_tokens as f64 / total_potential as f64) * 100.0
        }
    }

    /// Compact real-time status bar badge.
    pub fn badge_text(&self) -> String {
        let total = self.session_total_tokens();
        let pct = self.savings_ratio_pct();
        if self.last_from_cache {
            format!("🪙 {total} tok · CACHE HIT (0 tok) · SAVED {pct:.0}%")
        } else if self.last_local_only {
            format!("🪙 {total} tok · LOCAL INSTANT (0 tok) · SAVED {pct:.0}%")
        } else if self.last_cache_read_tokens > 0 {
            format!(
                "🪙 {} in / {} out · CACHE READ {} · SAVED {pct:.0}% (${:.4})",
                self.last_prompt_tokens,
                self.last_completion_tokens,
                self.last_cache_read_tokens,
                self.estimated_cost_usd
            )
        } else {
            format!(
                "🪙 {} in / {} out · TOTAL {total} · SAVED {pct:.0}% (${:.4})",
                self.last_prompt_tokens, self.last_completion_tokens, self.estimated_cost_usd
            )
        }
    }
}

/// Fast CJK-aware token estimator (ASCII ~4 chars/token, CJK ~1.5 chars/token).
pub fn estimate_tokens(text: &str) -> usize {
    let mut ascii_chars = 0usize;
    let mut non_ascii_chars = 0usize;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii_chars += 1;
        } else {
            non_ascii_chars += 1;
        }
    }
    let a = ascii_chars.div_ceil(4);
    let c = (non_ascii_chars * 2).div_ceil(3);
    a.saturating_add(c)
}

/// Strips blank lines, comment-only lines, and trims code context to `max_tokens`,
/// returning `(pruned_text, saved_tokens)`.
pub fn prune_code_context(raw: &str, max_tokens: usize, strip_comments: bool) -> (String, usize) {
    let raw_tokens = estimate_tokens(raw);
    let mut kept = String::with_capacity(raw.len().min(max_tokens * 5));
    let mut current_tokens = 0usize;

    for line in raw.lines() {
        let trimmed = line.trim();
        if strip_comments
            && (trimmed.is_empty()
                || trimmed.starts_with("//")
                || trimmed.starts_with("# ")
                || trimmed.starts_with("/*")
                || trimmed.starts_with('*'))
        {
            continue;
        }
        let compact = if trimmed.len() > 140 {
            let cut: String = trimmed.chars().take(140).collect();
            format!("{cut}…")
        } else {
            trimmed.to_string()
        };
        let line_toks = estimate_tokens(&compact).max(1);
        if current_tokens.saturating_add(line_toks) > max_tokens {
            break;
        }
        if !kept.is_empty() {
            kept.push('\n');
        }
        kept.push_str(&compact);
        current_tokens = current_tokens.saturating_add(line_toks);
    }

    let final_tokens = estimate_tokens(&kept);
    let saved = raw_tokens.saturating_sub(final_tokens);
    (kept, saved)
}

/// Stateful token consumption tracker for a `nexa-how-why` session.
#[derive(Debug, Clone, Default)]
pub struct TokenLedger {
    pub budget: TokenBudgetConfig,
    pub snapshot: TokenUsageSnapshot,
}

impl TokenLedger {
    pub fn new(budget: TokenBudgetConfig) -> Self {
        Self {
            budget,
            snapshot: TokenUsageSnapshot::default(),
        }
    }

    pub fn record_local_instant(&mut self, raw_context_tokens: usize) {
        self.snapshot.last_prompt_tokens = 0;
        self.snapshot.last_completion_tokens = 0;
        self.snapshot.last_saved_tokens = raw_context_tokens;
        self.snapshot.last_from_cache = false;
        self.snapshot.last_local_only = true;
        self.snapshot.session_saved_tokens = self
            .snapshot
            .session_saved_tokens
            .saturating_add(raw_context_tokens);
        self.snapshot.session_queries += 1;
    }

    pub fn record_cache_hit(&mut self, avoided_tokens: usize) {
        self.snapshot.last_prompt_tokens = 0;
        self.snapshot.last_completion_tokens = 0;
        self.snapshot.last_saved_tokens = avoided_tokens;
        self.snapshot.last_from_cache = true;
        self.snapshot.last_local_only = false;
        self.snapshot.session_cache_hits += 1;
        self.snapshot.session_saved_tokens = self
            .snapshot
            .session_saved_tokens
            .saturating_add(avoided_tokens);
        self.snapshot.session_queries += 1;
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn record_llm_call(
        &mut self,
        prompt_tokens: usize,
        completion_tokens: usize,
        pruned_saved_tokens: usize,
    ) {
        self.record_llm_call_with_cache(prompt_tokens, completion_tokens, pruned_saved_tokens, 0);
    }

    pub fn record_llm_call_with_cache(
        &mut self,
        prompt_tokens: usize,
        completion_tokens: usize,
        pruned_saved_tokens: usize,
        cache_read_tokens: usize,
    ) {
        self.snapshot.last_prompt_tokens = prompt_tokens;
        self.snapshot.last_completion_tokens = completion_tokens;
        self.snapshot.last_cache_read_tokens = cache_read_tokens;
        self.snapshot.last_saved_tokens = pruned_saved_tokens;
        self.snapshot.last_from_cache = false;
        self.snapshot.last_local_only = false;
        self.snapshot.session_prompt_tokens = self
            .snapshot
            .session_prompt_tokens
            .saturating_add(prompt_tokens);
        self.snapshot.session_completion_tokens = self
            .snapshot
            .session_completion_tokens
            .saturating_add(completion_tokens);
        self.snapshot.total_tokens = self.snapshot.session_total_tokens();
        self.snapshot.session_cache_read_tokens = self
            .snapshot
            .session_cache_read_tokens
            .saturating_add(cache_read_tokens);
        self.snapshot.session_saved_tokens = self
            .snapshot
            .session_saved_tokens
            .saturating_add(pruned_saved_tokens);
        self.snapshot.session_queries += 1;
        let in_cost = (prompt_tokens as f64 / 1_000_000.0) * self.budget.input_usd_per_1m;
        let out_cost = (completion_tokens as f64 / 1_000_000.0) * self.budget.output_usd_per_1m;
        self.snapshot.estimated_cost_usd += in_cost + out_cost;
    }

    pub fn reset(&mut self) {
        self.snapshot = TokenUsageSnapshot::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pruner_strips_noise_respects_budget_and_tracks_savings() {
        let raw = "// big license comment\n// another comment\n\n\npub fn handle_sync(x: u32) -> u32 {\n    // inline comment\n    x + 1\n}\n";
        let (pruned, saved) = prune_code_context(raw, 20, true);
        assert!(!pruned.contains("big license comment"));
        assert!(pruned.contains("pub fn handle_sync"));
        assert!(saved > 0);

        let mut ledger = TokenLedger::new(TokenBudgetConfig::default());
        ledger.record_llm_call(320, 140, 1280);
        assert_eq!(ledger.snapshot.session_total_tokens(), 460);
        assert!(ledger.snapshot.savings_ratio_pct() >= 75.0);
        assert!(ledger.snapshot.badge_text().contains("320 in / 140 out"));
    }

    #[test]
    fn records_cache_read_and_total_tokens_in_badge() {
        let mut ledger = TokenLedger::new(TokenBudgetConfig::default());
        ledger.record_llm_call_with_cache(1200, 350, 500, 900);
        assert_eq!(ledger.snapshot.total_tokens, 1550);
        assert_eq!(ledger.snapshot.last_cache_read_tokens, 900);
        assert_eq!(ledger.snapshot.session_cache_read_tokens, 900);
        let badge = ledger.snapshot.badge_text();
        assert!(badge.contains("CACHE READ 900"), "unexpected badge: {badge}");
    }
}
