//! Bounded drop-oldest `SnapshotChannel<T>` decoupling background worker threads
//! (serial/Modbus/DL/T645/MCP/WASM parsers) from the 120 FPS GPUI UI thread.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};

/// Bounded thread-safe snapshot channel that drops oldest frames on backpressure
/// so background producers never block and the UI thread always renders fresh state.
#[derive(Clone)]
pub struct SnapshotChannel<T> {
    inner: Arc<SnapshotInner<T>>,
}

struct SnapshotInner<T> {
    capacity: usize,
    queue: Mutex<VecDeque<T>>,
    published: AtomicU64,
    dropped: AtomicU64,
}

impl<T> SnapshotChannel<T> {
    pub fn bounded(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Arc::new(SnapshotInner {
                capacity: cap,
                queue: Mutex::new(VecDeque::with_capacity(cap)),
                published: AtomicU64::new(0),
                dropped: AtomicU64::new(0),
            }),
        }
    }

    /// Publishes an immutable snapshot from a background worker without blocking.
    pub fn publish(&self, item: T) {
        let mut q = self.inner.queue.lock().expect("snapshot queue lock poisoned");
        if q.len() >= self.inner.capacity {
            q.pop_front();
            self.inner.dropped.fetch_add(1, Ordering::Relaxed);
        }
        q.push_back(item);
        self.inner.published.fetch_add(1, Ordering::Relaxed);
    }

    /// Drains all queued snapshots on the UI thread, returning them in arrival order.
    pub fn drain_all(&self) -> Vec<T> {
        let mut q = self.inner.queue.lock().expect("snapshot queue lock poisoned");
        q.drain(..).collect()
    }

    /// Drains the queue and returns only the most recent snapshot (ideal for 120 FPS gauges).
    pub fn drain_latest(&self) -> Option<T> {
        let mut q = self.inner.queue.lock().expect("snapshot queue lock poisoned");
        let latest = q.pop_back();
        q.clear();
        latest
    }

    pub fn published_count(&self) -> u64 {
        self.inner.published.load(Ordering::Relaxed)
    }

    pub fn dropped_count(&self) -> u64 {
        self.inner.dropped.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn snapshot_channel_handles_burst_backpressure_without_blocking_ui() {
        let ch = SnapshotChannel::bounded(4);
        let producer = ch.clone();

        let h = thread::spawn(move || {
            for i in 0..100u32 {
                producer.publish(i);
            }
        });
        h.join().unwrap();

        assert_eq!(ch.published_count(), 100);
        assert_eq!(ch.dropped_count(), 96);
        assert_eq!(ch.drain_latest(), Some(99));
        assert_eq!(ch.drain_latest(), None);
    }
}
