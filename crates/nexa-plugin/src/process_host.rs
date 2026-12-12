//! Out-of-process JSON-RPC plugin host providing true OS process crash isolation,
//! capability enforcement, and audit logging.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Capability, MultiPluginManager, PluginError};

#[derive(Debug, Serialize)]
struct RpcRequest<'a> {
    id: u64,
    method: &'a str,
    params: &'a Value,
}

#[derive(Debug, Deserialize)]
struct RpcResponse {
    #[allow(dead_code)]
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

/// Manages isolated OS child processes for out-of-process plugins (JSON-RPC over stdio).
pub struct ProcessPluginHost {
    manager: Arc<MultiPluginManager>,
    procs: Mutex<HashMap<String, RunningPluginProcess>>,
}

impl ProcessPluginHost {
    pub fn new(manager: Arc<MultiPluginManager>) -> Self {
        Self {
            manager,
            procs: Mutex::new(HashMap::new()),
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

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("failed to open plugin stdin"))?;
        let stdout = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| anyhow::anyhow!("failed to open plugin stdout"))?,
        );

        self.procs.lock().expect("procs lock poisoned").insert(
            plugin_id.to_string(),
            RunningPluginProcess {
                child,
                stdin,
                stdout,
                next_id: 1,
            },
        );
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

        let mut procs = self.procs.lock().expect("procs lock poisoned");
        let proc_entry = procs
            .get_mut(plugin_id)
            .ok_or_else(|| PluginError::NotFound(plugin_id.to_string()))?;

        let req = RpcRequest {
            id: proc_entry.next_id,
            method,
            params,
        };
        proc_entry.next_id += 1;

        let line = serde_json::to_string(&req).unwrap_or_default();
        if writeln!(proc_entry.stdin, "{line}").is_err() || proc_entry.stdin.flush().is_err() {
            let _ = proc_entry.child.kill();
            procs.remove(plugin_id);
            let _ = self
                .manager
                .mark_faulted(plugin_id, "plugin process stdin closed unexpectedly");
            return Err(PluginError::InvalidManifest(
                "plugin process crashed during write".into(),
            ));
        }

        let mut response_line = String::new();
        let read_bytes = proc_entry.stdout.read_line(&mut response_line).unwrap_or(0);
        if read_bytes == 0 {
            let _ = proc_entry.child.kill();
            procs.remove(plugin_id);
            let _ = self
                .manager
                .mark_faulted(plugin_id, "plugin process exited without response");
            return Err(PluginError::InvalidManifest(
                "plugin process crashed before responding".into(),
            ));
        }

        let parsed: RpcResponse = serde_json::from_str(response_line.trim()).map_err(|e| {
            let _ = self
                .manager
                .mark_faulted(plugin_id, format!("malformed JSON-RPC response: {e}"));
            PluginError::InvalidManifest(format!("malformed plugin JSON-RPC response: {e}"))
        })?;

        if let Some(err_msg) = parsed.error {
            return Err(PluginError::InvalidManifest(err_msg));
        }

        Ok(parsed.result.unwrap_or(Value::Null))
    }

    pub fn stop_all(&self) {
        let mut procs = self.procs.lock().expect("procs lock poisoned");
        for (_, mut proc_entry) in procs.drain() {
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
