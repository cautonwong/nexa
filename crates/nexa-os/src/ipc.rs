//! Real single-instance IPC over Unix domain sockets (forwarding deep links & CLI args
//! from secondary launches to the already-running primary desktop instance).

use std::fs;
#[cfg(unix)]
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(unix)]
use std::thread;
use std::thread::JoinHandle;
#[cfg(unix)]
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::OsError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcActivationPayload {
    pub args: Vec<String>,
    pub deep_link: Option<String>,
}

/// Active primary-instance IPC listener. Dropping stops the listener and removes the socket.
pub struct SingleInstanceIpcServer {
    socket_path: PathBuf,
    running: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl SingleInstanceIpcServer {
    pub fn socket_path(dir: &Path, app_id: &str) -> PathBuf {
        let candidate = dir.join(format!("{app_id}.ipc.sock"));
        // macOS `sockaddr_un.sun_path` has a hard 104-byte limit (including NUL).
        // When `dir` lives under `/var/folders/...` or `~/Library/Application Support/...`,
        // fall back to a deterministic short path under `/tmp` so both primary and secondary
        // instances resolve the exact same socket without failing `UnixListener::bind`.
        #[cfg(unix)]
        {
            if candidate.as_os_str().len() > 96 {
                let mut hash: u64 = 0xcbf29ce484222325;
                for b in candidate.to_string_lossy().as_bytes() {
                    hash ^= u64::from(*b);
                    hash = hash.wrapping_mul(0x100000001b3);
                }
                return PathBuf::from(format!("/tmp/nexa-{hash:016x}.sock"));
            }
        }
        candidate
    }

    #[cfg(unix)]
    pub fn bind<F>(dir: &Path, app_id: &str, on_activate: F) -> Result<Self, OsError>
    where
        F: Fn(IpcActivationPayload) + Send + Sync + 'static,
    {
        use std::os::unix::net::UnixListener;

        let socket_path = Self::socket_path(dir, app_id);
        if let Some(parent) = socket_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        if socket_path.exists() {
            // Check if an active instance is listening; if stale, clean up.
            if std::os::unix::net::UnixStream::connect(&socket_path).is_ok() {
                return Err(OsError::AlreadyRunning(app_id.to_string()));
            }
            let _ = fs::remove_file(&socket_path);
        }

        let listener = UnixListener::bind(&socket_path)
            .map_err(|_| OsError::AlreadyRunning(app_id.to_string()))?;
        let _ = listener.set_nonblocking(true);

        let running = Arc::new(AtomicBool::new(true));
        let flag = Arc::clone(&running);
        let callback = Arc::new(on_activate);

        let handle = thread::spawn(move || {
            while flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // On macOS/BSD, accepted sockets inherit O_NONBLOCK from the listener;
                        // switch back to blocking with a bounded timeout so `read_line` does not
                        // immediately fail with WouldBlock and close the peer with EPIPE.
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        if reader.read_line(&mut line).is_ok() {
                            if let Ok(payload) =
                                serde_json::from_str::<IpcActivationPayload>(line.trim())
                            {
                                callback(payload);
                            }
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            socket_path,
            running,
            handle: Some(handle),
        })
    }

    #[cfg(not(unix))]
    pub fn bind<F>(dir: &Path, app_id: &str, _on_activate: F) -> Result<Self, OsError>
    where
        F: Fn(IpcActivationPayload) + Send + Sync + 'static,
    {
        let _ = fs::create_dir_all(dir);
        Ok(Self {
            socket_path: Self::socket_path(dir, app_id),
            running: Arc::new(AtomicBool::new(false)),
            handle: None,
        })
    }

    /// Forward an activation payload (e.g., deep link) to an already-running primary instance.
    #[cfg(unix)]
    pub fn forward_to_primary(
        dir: &Path,
        app_id: &str,
        payload: &IpcActivationPayload,
    ) -> anyhow::Result<()> {
        use std::os::unix::net::UnixStream;

        let socket_path = Self::socket_path(dir, app_id);
        let mut stream = UnixStream::connect(&socket_path)?;
        let encoded = serde_json::to_string(payload)?;
        writeln!(stream, "{encoded}")?;
        stream.flush()?;
        Ok(())
    }

    #[cfg(not(unix))]
    pub fn forward_to_primary(
        _dir: &Path,
        _app_id: &str,
        _payload: &IpcActivationPayload,
    ) -> anyhow::Result<()> {
        Ok(())
    }
}

impl Drop for SingleInstanceIpcServer {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.socket_path);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn ipc_forwards_deep_link_to_running_primary_instance() {
        let dir = std::env::temp_dir().join(format!(
            "nexa-ipc-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let received = Arc::new(Mutex::new(Vec::<IpcActivationPayload>::new()));
        let rx = Arc::clone(&received);

        let _server = SingleInstanceIpcServer::bind(&dir, "com.nexa.test", move |payload| {
            rx.lock().unwrap().push(payload);
        })
        .unwrap();

        // Second bind must fail with AlreadyRunning
        assert!(SingleInstanceIpcServer::bind(&dir, "com.nexa.test", |_| {}).is_err());

        // Forward deep link from secondary instance
        SingleInstanceIpcServer::forward_to_primary(
            &dir,
            "com.nexa.test",
            &IpcActivationPayload {
                args: vec!["--open".into()],
                deep_link: Some("nexa://approval/detail?ticket=PO-2026-0091".into()),
            },
        )
        .unwrap();

        for _ in 0..40 {
            if !received.lock().unwrap().is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }

        let items = received.lock().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].deep_link.as_deref(),
            Some("nexa://approval/detail?ticket=PO-2026-0091")
        );
        drop(_server);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ipc_socket_path_falls_back_to_short_tmp_path_when_exceeding_unix_limit() {
        let long_dir = PathBuf::from(
            "/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T/nexa-ipc-test-1797143521293064000",
        );
        let resolved = SingleInstanceIpcServer::socket_path(&long_dir, "com.nexa.test");
        assert!(resolved.as_os_str().len() <= 96);
        assert!(resolved.starts_with("/tmp"));
        // Deterministic across primary and secondary launches
        assert_eq!(
            resolved,
            SingleInstanceIpcServer::socket_path(&long_dir, "com.nexa.test")
        );
    }
}
