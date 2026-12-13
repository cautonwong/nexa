//! Linear-Style Sub-50ms Optimistic UI Engine & Slow-Job Progress/ETA Streamer.
//!
//! Grounded in Linear's local-first optimistic UX and Evil Martians' 2026 slow-job UX rules:
//! - [`OptimisticStore`]: applies mutations locally immediately (`<1ms`) so clicks and
//!   keystrokes never stall behind network/serial round-trips; tracks pending mutations,
//!   commits on server `ack`, and deterministically replays surviving edits on `reject`
//!   (automatic rollback without losing subsequent user actions).
//! - [`SlowJobTracker`]: turns long-running operations (firmware flash, full-table queries,
//!   LLM/MCP chains) into trustworthy UX with partial result streaming, honest throughput-based
//!   ETA estimation, and cheap cooperative cancellation.

use serde::{Deserialize, Serialize};

/// A single in-flight optimistic mutation awaiting authoritative confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingMutation<M> {
    pub id: u64,
    pub mutation: M,
}

/// Outcome of rejecting an optimistic mutation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackOutcome {
    pub rejected_id: u64,
    pub replayed_pending_count: usize,
    pub reason: String,
}

/// Deterministic local-first optimistic state container with rebase-on-reject rollback.
#[derive(Debug, Clone)]
pub struct OptimisticStore<S, M> {
    confirmed_state: S,
    optimistic_state: S,
    pending: Vec<PendingMutation<M>>,
    next_id: u64,
}

impl<S: Clone, M: Clone> OptimisticStore<S, M> {
    pub fn new(initial: S) -> Self {
        Self {
            confirmed_state: initial.clone(),
            optimistic_state: initial,
            pending: Vec::new(),
            next_id: 1,
        }
    }

    /// Returns the immediate UI view (includes all unconfirmed optimistic edits).
    pub fn ui_state(&self) -> &S {
        &self.optimistic_state
    }

    /// Returns the last server/hardware-confirmed authoritative state.
    pub fn confirmed_state(&self) -> &S {
        &self.confirmed_state
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Applies a mutation optimistically to the UI state immediately and returns its mutation ID.
    pub fn apply_optimistic<F>(&mut self, mutation: M, reducer: F) -> u64
    where
        F: Fn(&S, &M) -> S,
    {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.optimistic_state = reducer(&self.optimistic_state, &mutation);
        self.pending.push(PendingMutation { id, mutation });
        id
    }

    /// Confirms a pending mutation and advances the authoritative confirmed state.
    pub fn ack<F>(&mut self, mutation_id: u64, reducer: F) -> bool
    where
        F: Fn(&S, &M) -> S,
    {
        let Some(pos) = self.pending.iter().position(|p| p.id == mutation_id) else {
            return false;
        };
        let committed = self.pending.remove(pos);
        self.confirmed_state = reducer(&self.confirmed_state, &committed.mutation);
        self.rebuild_optimistic(reducer);
        true
    }

    /// Rejects a failed mutation, rolls back to `confirmed_state`, and replays all other
    /// surviving pending mutations cleanly so the user's subsequent edits are preserved.
    pub fn reject<F>(
        &mut self,
        mutation_id: u64,
        reason: impl Into<String>,
        reducer: F,
    ) -> Option<RollbackOutcome>
    where
        F: Fn(&S, &M) -> S,
    {
        let pos = self.pending.iter().position(|p| p.id == mutation_id)?;
        self.pending.remove(pos);
        self.rebuild_optimistic(reducer);
        Some(RollbackOutcome {
            rejected_id: mutation_id,
            replayed_pending_count: self.pending.len(),
            reason: reason.into(),
        })
    }

    fn rebuild_optimistic<F>(&mut self, reducer: F)
    where
        F: Fn(&S, &M) -> S,
    {
        let mut state = self.confirmed_state.clone();
        for p in &self.pending {
            state = reducer(&state, &p.mutation);
        }
        self.optimistic_state = state;
    }
}

/// Snapshot of a slow background job for non-blocking UI progress bars and partial streaming.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlowJobSnapshot {
    pub job_id: String,
    pub completed_units: u64,
    pub total_units: u64,
    pub progress_ratio: f64,
    pub elapsed_ms: u64,
    pub eta_ms: Option<u64>,
    pub cancelled: bool,
    pub partial_results_count: usize,
}

/// Tracks a long-running job with honest ETA estimation, partial results, and instant cancel.
#[derive(Debug, Clone)]
pub struct SlowJobTracker<R> {
    job_id: String,
    started_ms: u64,
    completed_units: u64,
    total_units: u64,
    cancelled: bool,
    partial_results: Vec<R>,
}

impl<R> SlowJobTracker<R> {
    pub fn start(job_id: impl Into<String>, total_units: u64, started_ms: u64) -> Self {
        Self {
            job_id: job_id.into(),
            started_ms,
            completed_units: 0,
            total_units: total_units.max(1),
            cancelled: false,
            partial_results: Vec::new(),
        }
    }

    /// Streams a partial result and advances completed units.
    pub fn push_partial(&mut self, units_done: u64, item: R) {
        if !self.cancelled {
            self.completed_units = (self.completed_units + units_done).min(self.total_units);
            self.partial_results.push(item);
        }
    }

    /// Cancels the slow job cooperatively without blocking the UI thread.
    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub fn partial_results(&self) -> &[R] {
        &self.partial_results
    }

    /// Produces a live progress + throughput-based ETA snapshot at `now_ms`.
    pub fn snapshot(&self, now_ms: u64) -> SlowJobSnapshot {
        let elapsed_ms = now_ms.saturating_sub(self.started_ms);
        let ratio = (self.completed_units as f64 / self.total_units as f64).clamp(0.0, 1.0);
        let eta_ms = if self.cancelled || self.completed_units == 0 {
            None
        } else if self.completed_units >= self.total_units {
            Some(0)
        } else {
            let remaining = self.total_units - self.completed_units;
            let ms_per_unit = elapsed_ms as f64 / self.completed_units as f64;
            Some((remaining as f64 * ms_per_unit).round() as u64)
        };

        SlowJobSnapshot {
            job_id: self.job_id.clone(),
            completed_units: self.completed_units,
            total_units: self.total_units,
            progress_ratio: ratio,
            elapsed_ms,
            eta_ms,
            cancelled: self.cancelled,
            partial_results_count: self.partial_results.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optimistic_store_applies_instantly_and_rebases_cleanly_on_reject() {
        let reducer = |state: &Vec<String>, op: &String| {
            let mut next = state.clone();
            next.push(op.clone());
            next
        };

        let mut store = OptimisticStore::new(vec!["init".to_string()]);
        let m1 = store.apply_optimistic("edit-a".into(), reducer);
        let m2 = store.apply_optimistic("edit-b".into(), reducer);

        // UI reflects both immediately while confirmed state stays at ["init"].
        assert_eq!(store.ui_state(), &vec!["init", "edit-a", "edit-b"]);
        assert_eq!(store.confirmed_state(), &vec!["init"]);

        // Server rejects m1 -> rolls back m1 while preserving user's subsequent m2!
        let rb = store.reject(m1, "conflict 409", reducer).unwrap();
        assert_eq!(rb.rejected_id, m1);
        assert_eq!(rb.replayed_pending_count, 1);
        assert_eq!(store.ui_state(), &vec!["init", "edit-b"]);

        // Server acks m2 -> confirmed state catches up cleanly.
        assert!(store.ack(m2, reducer));
        assert_eq!(store.pending_count(), 0);
        assert_eq!(store.confirmed_state(), &vec!["init", "edit-b"]);
    }

    #[test]
    fn slow_job_tracker_streams_partial_results_computes_eta_and_cancels() {
        let mut job = SlowJobTracker::start("dlms-full-scan", 100, 1_000);
        job.push_partial(25, "0.0.1.0.0.255=ok".to_string());
        let snap = job.snapshot(3_000); // 2_000ms elapsed for 25/100 -> 6_000ms ETA
        assert_eq!(snap.elapsed_ms, 2_000);
        assert_eq!(snap.eta_ms, Some(6_000));
        assert_eq!(snap.partial_results_count, 1);
        assert!((snap.progress_ratio - 0.25).abs() < 1e-6);

        job.cancel();
        job.push_partial(25, "ignored-after-cancel".to_string());
        assert_eq!(job.partial_results().len(), 1);
        assert!(job.snapshot(4_000).cancelled);
        assert_eq!(job.snapshot(4_000).eta_ms, None);
    }
}
