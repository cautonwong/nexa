//! Out-of-process JSON-RPC plugin host providing true OS process crash isolation,
//! capability enforcement, and audit logging.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Capability, MultiPluginManager, PluginError};

const MAX_RPC_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Serialize)]
struct RpcRequest<'a> {
    id: u64,
    method: &'a str,
    params: &'a Value,
}

#[derive(Debug, Deserialize)]
struct RpcResponse {
    id: u64,
    result: Option<Value>,
    error: Option<String>,
}

struct RunningPluginProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Drop for RunningPluginProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    let mut limited = reader.take((max_bytes as u64).saturating_add(1));
    let n = limited
        .read_until(b'\n', &mut buf)
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes {
        return Err(format!(
            "plugin JSON-RPC response exceeded {max_bytes} byte limit"
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| format!("invalid UTF-8 in plugin JSON-RPC response: {e}"))
}

/// Manages isolated OS child processes for out-of-process plugins (JSON-RPC over stdio).
pub struct ProcessPluginHost {
    manager: Arc<MultiPluginManager>,
    procs: Mutex<HashMap<String, Arc<Mutex<RunningPluginProcess>>>>,
}

impl ProcessPluginHost {
    pub fn new(manager: Arc<MultiPluginManager>) -> Self {
        Self {
            manager,
            procs: Mutex::new(HashMap::new()),
        }
    }

    fn remove_if_same(&self, plugin_id: &str, proc_arc: &Arc<Mutex<RunningPluginProcess>>) {
        let mut procs = self.procs.lock().expect("procs lock poisoned");
        if procs.get(plugin_id).is_some_and(|p| Arc::ptr_eq(p, proc_arc)) {
            procs.remove(plugin_id);
        }
    }

    /// Spawns a plugin subprocess for an already-installed & activated plugin.
    pub fn spawn_process(
        &self,
        plugin_id: &str,
        program: &str,
        args: &[&str],
    ) -> anyhow::Result<()> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;

        let stdin = match child.stdin.take() {
            Some(s) => s,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(anyhow::anyhow!("failed to open plugin stdin"));
            }
        };
        let stdout = match child.stdout.take() {
            Some(s) => BufReader::new(s),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(anyhow::anyhow!("failed to open plugin stdout"));
            }
        };

        let entry = Arc::new(Mutex::new(RunningPluginProcess {
            child,
            stdin,
            stdout,
            next_id: 1,
        }));
        let replaced = self
            .procs
            .lock()
            .expect("procs lock poisoned")
            .insert(plugin_id.to_string(), entry);
        if let Some(old_arc) = replaced {
            let mut old = old_arc.lock().expect("plugin process lock poisoned");
            let _ = old.child.kill();
            let _ = old.child.wait();
        }
        Ok(())
    }

    /// Invokes a JSON-RPC method on the isolated plugin process after checking capabilities.
    /// If the plugin process crashes or returns malformed data, marks the plugin faulted
    /// without crashing the host application.
    pub fn call(
        &self,
        plugin_id: &str,
        required_capability: Capability,
        method: &str,
        params: &Value,
    ) -> Result<Value, PluginError> {
        self.manager
            .check_capability(plugin_id, &required_capability)?;

        let proc_arc = {
            let procs = self.procs.lock().expect("procs lock poisoned");
            procs
                .get(plugin_id)
                .cloned()
                .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?
        };

        let mut proc_entry = proc_arc.lock().expect("plugin process lock poisoned");

        let req = RpcRequest {
            id: proc_entry.next_id,
            method,
            params,
        };
        proc_entry.next_id = proc_entry.next_id.wrapping_add(1);

        let line = serde_json::to_string(&req)
            .map_err(|e| PluginError::InvalidManifest(format!("failed to serialize request: {e}")))?;
        if writeln!(proc_entry.stdin, "{line}").is_err() || proc_entry.stdin.flush().is_err() {
            let _ = proc_entry.child.kill();
            let _ = proc_entry.child.wait();
            drop(proc_entry);
            self.remove_if_same(plugin_id, &proc_arc);
            let _ = self
                .manager
                .mark_faulted(plugin_id, "plugin process stdin closed unexpectedly");
            return Err(PluginError::InvalidManifest(
                "plugin process crashed during write".into(),
            ));
        }

        let response_line = match read_bounded_line(&mut proc_entry.stdout, MAX_RPC_RESPONSE_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => {
                let _ = proc_entry.child.kill();
                let _ = proc_entry.child.wait();
                drop(proc_entry);
                self.remove_if_same(plugin_id, &proc_arc);
                let _ = self
                    .manager
                    .mark_faulted(plugin_id, "plugin process exited without response");
                return Err(PluginError::InvalidManifest(
                    "plugin process crashed before responding".into(),
                ));
            }
            Err(err_msg) => {
                let _ = proc_entry.child.kill();
                let _ = proc_entry.child.wait();
                drop(proc_entry);
                self.remove_if_same(plugin_id, &proc_arc);
                let _ = self.manager.mark_faulted(plugin_id, err_msg.clone());
                return Err(PluginError::InvalidManifest(err_msg));
            }
        };

        let parsed: RpcResponse = match serde_json::from_str(response_line.trim()) {
            Ok(resp) => resp,
            Err(e) => {
                let _ = proc_entry.child.kill();
                let _ = proc_entry.child.wait();
                drop(proc_entry);
                self.remove_if_same(plugin_id, &proc_arc);
                let _ = self
                    .manager
                    .mark_faulted(plugin_id, format!("malformed JSON-RPC response: {e}"));
                return Err(PluginError::InvalidManifest(format!(
                    "malformed plugin JSON-RPC response: {e}"
                )));
            }
        };

        if parsed.id != req.id {
            let _ = proc_entry.child.kill();
            let _ = proc_entry.child.wait();
            drop(proc_entry);
            self.remove_if_same(plugin_id, &proc_arc);
            let msg = format!(
                "JSON-RPC response id mismatch: expected {}, got {}",
                req.id, parsed.id
            );
            let _ = self.manager.mark_faulted(plugin_id, msg.clone());
            return Err(PluginError::InvalidManifest(msg));
        }

        if let Some(err_msg) = parsed.error {
            return Err(PluginError::InvalidManifest(err_msg));
        }

        Ok(parsed.result.unwrap_or(Value::Null))
    }

    pub fn stop_all(&self) {
        let drained: Vec<Arc<Mutex<RunningPluginProcess>>> = {
            let mut procs = self.procs.lock().expect("procs lock poisoned");
            procs.drain().map(|(_, p)| p).collect()
        };
        for proc_arc in drained {
            let mut proc_entry = proc_arc.lock().expect("plugin process lock poisoned");
            let _ = proc_entry.child.kill();
            let _ = proc_entry.child.wait();
        }
    }
}

impl Drop for ProcessPluginHost {
    fn drop(&mut self) {
        self.stop_all();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{PluginManifest, PluginRuntimeKind, PluginState};
    use serde_json::json;

    #[test]
    fn process_plugin_host_executes_rpc_and_isolates_crashes() {
        let manager = Arc::new(MultiPluginManager::new());
        manager
            .install(
                PluginManifest {
                    id: "com.nexa.proc.echo".into(),
                    name: "Out-of-Process Echo".into(),
                    version: "1.0.0".into(),
                    runtime: PluginRuntimeKind::OutOfProcessRpc,
                    entrypoint: "sh".into(),
                    requested_capabilities: vec![Capability::CommandInvoke { prefix: "echo.".into() }],
                    contributed_panels: vec![],
                    contributed_commands: vec!["echo.ping".into()],
                },
                vec![Capability::CommandInvoke { prefix: "echo.".into() }],
            )
            .unwrap();
        manager.activate("com.nexa.proc.echo").unwrap();

        let host = ProcessPluginHost::new(Arc::clone(&manager));
        host.spawn_process(
            "com.nexa.proc.echo",
            "sh",
            &[
                "-c",
                r#"read line; echo '{"id":1,"result":{"pong":true,"source":"child-process"}}'"#,
            ],
        )
        .unwrap();

        let res = host
            .call(
                "com.nexa.proc.echo",
                Capability::CommandInvoke { prefix: "echo.".into() },
                "echo.ping",
                &json!({}),
            )
            .unwrap();
        assert_eq!(res["pong"], true);
        assert_eq!(res["source"], "child-process");

        let err = host.call(
            "com.nexa.proc.echo",
            Capability::CommandInvoke { prefix: "echo.".into() },
            "echo.ping",
            &json!({}),
        );
        assert!(err.is_err());

        let record = manager
            .list()
            .into_iter()
            .find(|r| r.manifest.id == "com.nexa.proc.echo")
            .unwrap();
        assert!(matches!(record.state, PluginState::Faulted));
    }
}
