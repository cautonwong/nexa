#![forbid(unsafe_code)]

//! Background task coordinator & cancellation bridge for Nexa apps.
//!
//! Keeps blocking IO, network streams, database queries, and hardware serial
//! loops off the GPUI UI thread, while reporting structured task status back
//! to the UI layer.

pub mod metrics;
pub mod optimistic;
pub use optimistic::{OptimisticStore, PendingMutation, RollbackOutcome, SlowJobSnapshot, SlowJobTracker};
pub mod snapshot;
pub mod tracing;
pub use tracing::{SpanCollector, SpanRecord, TraceContext, TraceContextError};
pub use metrics::{MetricsSnapshot, RuntimeMetrics};
pub use snapshot::SnapshotChannel;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: u64,
    pub label: String,
    pub status: TaskStatus,
    pub message: Option<String>,
}

#[derive(Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

pub struct TaskHandle {
    pub id: u64,
    pub token: CancellationToken,
    join: Option<thread::JoinHandle<()>>,
}

impl TaskHandle {
    pub fn cancel(&self) {
        self.token.cancel();
    }

    pub fn join(mut self) {
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

/// Manages named background jobs with cancellation and status tracking.
#[derive(Default)]
pub struct BackgroundRuntime {
    next_id: AtomicU64,
    records: Arc<RwLock<HashMap<u64, TaskRecord>>>,
}

impl BackgroundRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn<F>(&self, label: impl Into<String>, job: F) -> TaskHandle
    where
        F: FnOnce(CancellationToken) -> anyhow::Result<Option<String>> + Send + 'static,
    {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let label = label.into();
        let token = CancellationToken::new();
        let token_for_thread = token.clone();
        let records = Arc::clone(&self.records);

        records.write().expect("runtime lock poisoned").insert(
            id,
            TaskRecord {
                id,
                label: label.clone(),
                status: TaskStatus::Running,
                message: None,
            },
        );

        let join = thread::Builder::new()
            .name(format!("nexa-bg-{id}"))
            .spawn(move || {
                let outcome = job(token_for_thread.clone());
                let mut map = records.write().expect("runtime lock poisoned");
                if let Some(rec) = map.get_mut(&id) {
                    if token_for_thread.is_cancelled() {
                        rec.status = TaskStatus::Cancelled;
                        rec.message = Some("cancelled by caller".into());
                    } else {
                        match outcome {
                            Ok(msg) => {
                                rec.status = TaskStatus::Completed;
                                rec.message = msg;
                            }
                            Err(err) => {
                                rec.status = TaskStatus::Failed;
                                rec.message = Some(err.to_string());
                            }
                        }
                    }
                }
            })
            .expect("failed to spawn nexa background thread");

        TaskHandle {
            id,
            token,
            join: Some(join),
        }
    }

    pub fn status(&self, id: u64) -> Option<TaskRecord> {
        self.records
            .read()
            .expect("runtime lock poisoned")
            .get(&id)
            .cloned()
    }

    pub fn list(&self) -> Vec<TaskRecord> {
        let mut items: Vec<_> = self
            .records
            .read()
            .expect("runtime lock poisoned")
            .values()
            .cloned()
            .collect();
        items.sort_by_key(|r| r.id);
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawns_tracks_and_completes_background_job() {
        let rt = BackgroundRuntime::new();
        let handle = rt.spawn("index-workspace", |_token| Ok(Some("indexed 42 files".into())));
        let id = handle.id;
        handle.join();
        let rec = rt.status(id).unwrap();
        assert_eq!(rec.status, TaskStatus::Completed);
        assert_eq!(rec.message.as_deref(), Some("indexed 42 files"));
    }

    #[test]
    fn supports_cooperative_cancellation() {
        let rt = BackgroundRuntime::new();
        let handle = rt.spawn("long-poll", |token| {
            token.cancel();
            Ok(None)
        });
        let id = handle.id;
        handle.join();
        assert_eq!(rt.status(id).unwrap().status, TaskStatus::Cancelled);
    }
}
