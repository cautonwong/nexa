//! MCP Gateway Resilience: Per-Tool Token-Bucket Rate Limiter & Circuit Breaker.
//!
//! Protects downstream tools and hardware/DB endpoints from runaway AI agent loops
//! and cascading upstream failures (aligned with Linux Foundation `agentgateway` patterns).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
struct BucketState {
    tokens: f64,
    last_refill_ms: u64,
}

/// Deterministic per-key Token-Bucket rate limiter (keyed by caller or `method:tool_name`).
#[derive(Debug, Clone)]
pub struct TokenBucketLimiter {
    capacity: f64,
    refill_per_sec: f64,
    buckets: BTreeMap<String, BucketState>,
}

impl TokenBucketLimiter {
    pub fn new(capacity: f64, refill_per_sec: f64) -> Self {
        Self {
            capacity: capacity.max(1.0),
            refill_per_sec: refill_per_sec.max(0.01),
            buckets: BTreeMap::new(),
        }
    }

    /// Attempts to consume `cost` tokens for `key` at `now_ms`.
    /// Returns `Ok(remaining_tokens)` if allowed, or `Err(retry_after_ms)` if rate-limited.
    pub fn try_acquire(&mut self, key: &str, cost: f64, now_ms: u64) -> Result<f64, u64> {
        let entry = self
            .buckets
            .entry(key.to_string())
            .or_insert_with(|| BucketState {
                tokens: self.capacity,
                last_refill_ms: now_ms,
            });

        if now_ms > entry.last_refill_ms {
            let elapsed_sec = (now_ms - entry.last_refill_ms) as f64 / 1000.0;
            entry.tokens = (entry.tokens + elapsed_sec * self.refill_per_sec).min(self.capacity);
            entry.last_refill_ms = now_ms;
        }

        if entry.tokens >= cost {
            entry.tokens -= cost;
            Ok(entry.tokens)
        } else {
            let deficit = cost - entry.tokens;
            let retry_after_ms = ((deficit / self.refill_per_sec) * 1000.0).ceil() as u64;
            Err(retry_after_ms.max(1))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

/// Three-state (`Closed -> Open -> HalfOpen -> Closed`) circuit breaker for MCP tool upstreams.
#[derive(Debug, Clone)]
pub struct CircuitBreaker {
    failure_threshold: u32,
    open_cooldown_ms: u64,
    consecutive_failures: u32,
    state: CircuitState,
    opened_at_ms: u64,
}

impl CircuitBreaker {
    pub fn new(failure_threshold: u32, open_cooldown_ms: u64) -> Self {
        Self {
            failure_threshold: failure_threshold.max(1),
            open_cooldown_ms: open_cooldown_ms.max(1),
            consecutive_failures: 0,
            state: CircuitState::Closed,
            opened_at_ms: 0,
        }
    }

    pub fn state(&self) -> CircuitState {
        self.state
    }

    /// Checks whether a call is permitted at `now_ms`, transitioning `Open -> HalfOpen` after cooldown.
    pub fn allow_request(&mut self, now_ms: u64) -> bool {
        match self.state {
            CircuitState::Closed | CircuitState::HalfOpen => true,
            CircuitState::Open => {
                if now_ms.saturating_sub(self.opened_at_ms) >= self.open_cooldown_ms {
                    self.state = CircuitState::HalfOpen;
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.state = CircuitState::Closed;
    }

    pub fn record_failure(&mut self, now_ms: u64) {
        self.consecutive_failures += 1;
        if self.state == CircuitState::HalfOpen || self.consecutive_failures >= self.failure_threshold {
            self.state = CircuitState::Open;
            self.opened_at_ms = now_ms;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_bucket_enforces_burst_limit_and_refills_over_time() {
        let mut limiter = TokenBucketLimiter::new(2.0, 1.0); // 2 burst, 1 req/s
        assert!(limiter.try_acquire("agent-1:meter_read", 1.0, 1_000).is_ok());
        assert!(limiter.try_acquire("agent-1:meter_read", 1.0, 1_000).is_ok());

        // 3rd immediate call rejected with ~1000ms retry-after
        let retry = limiter.try_acquire("agent-1:meter_read", 1.0, 1_000).unwrap_err();
        assert_eq!(retry, 1_000);

        // Isolated key still has full quota
        assert!(limiter.try_acquire("agent-2:meter_read", 1.0, 1_000).is_ok());

        // After 1000ms refill, agent-1 is allowed again
        assert!(limiter.try_acquire("agent-1:meter_read", 1.0, 2_000).is_ok());
    }

    #[test]
    fn circuit_breaker_opens_on_failures_and_recovers_after_cooldown() {
        let mut cb = CircuitBreaker::new(2, 5_000);
        assert_eq!(cb.state(), CircuitState::Closed);
        assert!(cb.allow_request(1_000));

        cb.record_failure(1_000);
        assert_eq!(cb.state(), CircuitState::Closed);
        cb.record_failure(1_100);
        assert_eq!(cb.state(), CircuitState::Open);

        // Blocked during cooldown
        assert!(!cb.allow_request(3_000));

        // Cooldown elapsed -> transitions to HalfOpen and allows probe
        assert!(cb.allow_request(6_100));
        assert_eq!(cb.state(), CircuitState::HalfOpen);

        // Probe succeeds -> back to Closed
        cb.record_success();
        assert_eq!(cb.state(), CircuitState::Closed);
    }
}
