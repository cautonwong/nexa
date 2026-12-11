use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum KeymapLayer {
    PlatformDefault = 0,
    AppDefault = 1,
    Plugin = 2,
    UserOverride = 3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBinding {
    pub keystroke: String,
    pub command_id: String,
    pub when: Option<String>,
    pub layer: KeymapLayer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSpec {
    pub id: String,
    pub title: String,
    pub category: String,
    pub default_keystroke: Option<String>,
    pub when: Option<String>,
}

pub type CommandHandler = Arc<dyn Fn(&serde_json::Value) -> anyhow::Result<serde_json::Value> + Send + Sync>;

#[derive(Debug, Error)]
pub enum CommandError {
    #[error("command `{0}` is not registered")]
    NotFound(String),
    #[error("command `{0}` execution failed: {1}")]
    ExecutionFailed(String, String),
}

struct RegisteredCommand {
    spec: CommandSpec,
    handler: CommandHandler,
}

/// Unified command bus driving menus, toolbars, keymaps, Command Palette, and plugins.
#[derive(Default)]
pub struct CommandRegistry {
    commands: RwLock<HashMap<String, RegisteredCommand>>,
    keybindings: RwLock<Vec<KeyBinding>>,
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<F>(&self, spec: CommandSpec, handler: F)
    where
        F: Fn(&serde_json::Value) -> anyhow::Result<serde_json::Value> + Send + Sync + 'static,
    {
        if let Some(keystroke) = &spec.default_keystroke {
            self.bind_key(KeyBinding {
                keystroke: keystroke.clone(),
                command_id: spec.id.clone(),
                when: spec.when.clone(),
                layer: KeymapLayer::AppDefault,
            });
        }
        let mut cmds = self.commands.write().expect("command registry lock poisoned");
        cmds.insert(
            spec.id.clone(),
            RegisteredCommand {
                spec,
                handler: Arc::new(handler),
            },
        );
    }

    pub fn bind_key(&self, binding: KeyBinding) {
        let mut bindings = self.keybindings.write().expect("keymap lock poisoned");
        bindings.push(binding);
    }

    /// Resolve the winning command for a keystroke using layer precedence.
    pub fn resolve_keystroke(&self, keystroke: &str) -> Option<String> {
        let bindings = self.keybindings.read().expect("keymap lock poisoned");
        bindings
            .iter()
            .filter(|b| b.keystroke.eq_ignore_ascii_case(keystroke))
            .max_by_key(|b| b.layer)
            .map(|b| b.command_id.clone())
    }

    pub fn execute(
        &self,
        command_id: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, CommandError> {
        let handler = {
            let cmds = self.commands.read().expect("command registry lock poisoned");
            cmds.get(command_id)
                .map(|c| Arc::clone(&c.handler))
                .ok_or_else(|| CommandError::NotFound(command_id.to_string()))?
        };
        handler(args).map_err(|e| CommandError::ExecutionFailed(command_id.to_string(), e.to_string()))
    }

    /// Case-insensitive substring/category search for Command Palette (Cmd/Ctrl+K).
    pub fn search_palette(&self, query: &str) -> Vec<CommandSpec> {
        let q = query.trim().to_ascii_lowercase();
        let cmds = self.commands.read().expect("command registry lock poisoned");
        let mut results: Vec<CommandSpec> = cmds
            .values()
            .map(|c| c.spec.clone())
            .filter(|spec| {
                q.is_empty()
                    || spec.id.to_ascii_lowercase().contains(&q)
                    || spec.title.to_ascii_lowercase().contains(&q)
                    || spec.category.to_ascii_lowercase().contains(&q)
            })
            .collect();
        results.sort_by(|a, b| a.category.cmp(&b.category).then(a.title.cmp(&b.title)));
        results
    }

    pub fn list_all(&self) -> Vec<CommandSpec> {
        self.search_palette("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn register_search_and_execute_command() {
        let reg = CommandRegistry::new();
        reg.register(
            CommandSpec {
                id: "workspace.toggle_sidebar".into(),
                title: "Toggle Sidebar".into(),
                category: "View".into(),
                default_keystroke: Some("cmd-b".into()),
                when: None,
            },
            |args| Ok(json!({ "toggled": true, "echo": args })),
        );

        assert_eq!(reg.search_palette("sidebar").len(), 1);
        let res = reg
            .execute("workspace.toggle_sidebar", &json!({"force": true}))
            .unwrap();
        assert_eq!(res["toggled"], true);
    }

    #[test]
    fn user_keymap_override_wins_over_default() {
        let reg = CommandRegistry::new();
        reg.bind_key(KeyBinding {
            keystroke: "cmd-k".into(),
            command_id: "palette.open".into(),
            when: None,
            layer: KeymapLayer::PlatformDefault,
        });
        reg.bind_key(KeyBinding {
            keystroke: "cmd-k".into(),
            command_id: "custom.quick_jump".into(),
            when: None,
            layer: KeymapLayer::UserOverride,
        });
        assert_eq!(
            reg.resolve_keystroke("cmd-k").as_deref(),
            Some("custom.quick_jump")
        );
    }
}
