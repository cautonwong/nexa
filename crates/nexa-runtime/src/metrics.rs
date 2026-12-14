use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

/// Point-in-time runtime observability snapshot suitable for `/health` and diagnostics JSON.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MetricsSnapshot {
    pub completed_ops: u64,
    pub failed_ops: u64,
    pub in_flight_ops: u64,
    pub sample_count: usize,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
}

/// Thread-safe runtime telemetry collector with atomic counters and bounded sliding-window latency percentiles.
pub struct RuntimeMetrics {
    completed_ops: AtomicU64,
    failed_ops: AtomicU64,
    in_flight_ops: AtomicU64,
    window_cap: usize,
    samples_us: Mutex<VecDeque<u64>>,
}

impl RuntimeMetrics {
    pub fn new(window_cap: usize) -> Self {
        Self {
            completed_ops: AtomicU64::new(0),
            failed_ops: AtomicU64::new(0),
            in_flight_ops: AtomicU64::new(0),
            window_cap: window_cap.max(16),
            samples_us: Mutex::new(VecDeque::with_capacity(window_cap.max(16))),
        }
    }

    pub fn op_started(&self) {
        self.in_flight_ops.fetch_add(1, Ordering::Relaxed);
    }

    pub fn op_finished(&self, elapsed_us: u64, success: bool) {
        let mut cur = self.in_flight_ops.load(Ordering::Relaxed);
        while cur > 0 {
            match self.in_flight_ops.compare_exchange_weak(
                cur,
                cur - 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(next) => cur = next,
            }
        }
        if success {
            self.completed_ops.fetch_add(1, Ordering::Relaxed);
        } else {
            self.failed_ops.fetch_add(1, Ordering::Relaxed);
        }
        let mut guard = self.samples_us.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= self.window_cap {
            guard.pop_front();
        }
        guard.push_back(elapsed_us);
    }

    pub fn snapshot(&self) -> MetricsSnapshot {
        let mut sorted: Vec<u64> = self.samples_us.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
        sorted.sort_unstable();
        let n = sorted.len();
        let pct = |p: usize| -> u64 {
            if n == 0 {
                0
            } else {
                let idx = ((n - 1) * p) / 100;
                sorted[idx]
            }
        };
        MetricsSnapshot {
            completed_ops: self.completed_ops.load(Ordering::Relaxed),
            failed_ops: self.failed_ops.load(Ordering::Relaxed),
            in_flight_ops: self.in_flight_ops.load(Ordering::Relaxed),
            sample_count: n,
            p50_us: pct(50),
            p95_us: pct(95),
            p99_us: pct(99),
            max_us: sorted.last().copied().unwrap_or(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_latency_percentiles_and_tracks_atomic_op_counters() {
        let m = RuntimeMetrics::new(100);
        for i in 1..=100u64 {
            m.op_started();
            m.op_finished(i * 10, i != 100);
        }
        let snap = m.snapshot();
        assert_eq!(snap.completed_ops, 99);
        assert_eq!(snap.failed_ops, 1);
        assert_eq!(snap.in_flight_ops, 0);
        assert_eq!(snap.sample_count, 100);
        assert_eq!(snap.p50_us, 500);
        assert_eq!(snap.p95_us, 950);
        assert_eq!(snap.p99_us, 990);
        assert_eq!(snap.max_us, 1000);
    }
}
