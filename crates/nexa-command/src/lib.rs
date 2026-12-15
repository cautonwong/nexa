#![forbid(unsafe_code)]
pub mod frecency;
pub use frecency::{CommandUsageStats, FrecencyPaletteRanker, PaletteSearchHit, fuzzy_subsequence_match};
pub mod keymap;
pub use keymap::{ContextKeymap, KeymapAction, KeymapConflict, ContextKeymapLayer, KeymapRule};

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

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

pub type CommandHandler =
    Arc<dyn Fn(&serde_json::Value) -> anyhow::Result<serde_json::Value> + Send + Sync>;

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
        handler(args)
            .map_err(|e| CommandError::ExecutionFailed(command_id.to_string(), e.to_string()))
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

/// Reversible transaction contract for application-wide Undo/Redo support.
pub trait UndoableAction: Send + Sync + 'static {
    fn label(&self) -> &str;
    fn apply(&self) -> anyhow::Result<()>;
    fn revert(&self) -> anyhow::Result<()>;
}

struct UndoInner {
    undo_stack: Vec<Arc<dyn UndoableAction>>,
    redo_stack: Vec<Arc<dyn UndoableAction>>,
    max_depth: usize,
}

/// Thread-safe, bounded Undo/Redo transaction stack.
pub struct UndoStack {
    op_lock: Mutex<()>,
    inner: Mutex<UndoInner>,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::with_max_depth(100)
    }
}

impl UndoStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_max_depth(max_depth: usize) -> Self {
        Self {
            op_lock: Mutex::new(()),
            inner: Mutex::new(UndoInner {
                undo_stack: Vec::new(),
                redo_stack: Vec::new(),
                max_depth: max_depth.max(1),
            }),
        }
    }

    pub fn execute<A: UndoableAction>(&self, action: A) -> anyhow::Result<()> {
        let _op = self.op_lock.lock().expect("undo op lock poisoned");
        let action = Arc::new(action);
        action.apply()?;
        let mut guard = self.inner.lock().expect("undo stack lock poisoned");
        guard.redo_stack.clear();
        guard.undo_stack.push(action);
        if guard.undo_stack.len() > guard.max_depth {
            let overflow = guard.undo_stack.len() - guard.max_depth;
            guard.undo_stack.drain(0..overflow);
        }
        Ok(())
    }

    pub fn undo(&self) -> anyhow::Result<Option<String>> {
        let _op = self.op_lock.lock().expect("undo op lock poisoned");
        let action = {
            let mut guard = self.inner.lock().expect("undo stack lock poisoned");
            guard.undo_stack.pop()
        };
        let Some(action) = action else {
            return Ok(None);
        };
        if let Err(err) = action.revert() {
            self.inner
                .lock()
                .expect("undo stack lock poisoned")
                .undo_stack
                .push(action);
            return Err(err);
        }
        let label = action.label().to_string();
        self.inner
            .lock()
            .expect("undo stack lock poisoned")
            .redo_stack
            .push(action);
        Ok(Some(label))
    }

    pub fn redo(&self) -> anyhow::Result<Option<String>> {
        let _op = self.op_lock.lock().expect("undo op lock poisoned");
        let action = {
            let mut guard = self.inner.lock().expect("undo stack lock poisoned");
            guard.redo_stack.pop()
        };
        let Some(action) = action else {
            return Ok(None);
        };
        if let Err(err) = action.apply() {
            self.inner
                .lock()
                .expect("undo stack lock poisoned")
                .redo_stack
                .push(action);
            return Err(err);
        }
        let label = action.label().to_string();
        self.inner
            .lock()
            .expect("undo stack lock poisoned")
            .undo_stack
            .push(action);
        Ok(Some(label))
    }

    pub fn can_undo(&self) -> bool {
        !self
            .inner
            .lock()
            .expect("undo stack lock poisoned")
            .undo_stack
            .is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self
            .inner
            .lock()
            .expect("undo stack lock poisoned")
            .redo_stack
            .is_empty()
    }

    pub fn clear(&self) {
        let _op = self.op_lock.lock().expect("undo op lock poisoned");
        let mut guard = self.inner.lock().expect("undo stack lock poisoned");
        guard.undo_stack.clear();
        guard.redo_stack.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

    struct AddDelta {
        target: Arc<AtomicI64>,
        delta: i64,
    }

    impl UndoableAction for AddDelta {
        fn label(&self) -> &str {
            "add-delta"
        }

        fn apply(&self) -> anyhow::Result<()> {
            self.target.fetch_add(self.delta, Ordering::SeqCst);
            Ok(())
        }

        fn revert(&self) -> anyhow::Result<()> {
            self.target.fetch_sub(self.delta, Ordering::SeqCst);
            Ok(())
        }
    }

    struct FlakyAction {
        fail_apply: Arc<AtomicBool>,
        fail_revert: Arc<AtomicBool>,
    }

    impl UndoableAction for FlakyAction {
        fn label(&self) -> &str {
            "flaky-action"
        }

        fn apply(&self) -> anyhow::Result<()> {
            if self.fail_apply.load(Ordering::SeqCst) {
                return Err(anyhow::anyhow!("transient apply failure"));
            }
            Ok(())
        }

        fn revert(&self) -> anyhow::Result<()> {
            if self.fail_revert.load(Ordering::SeqCst) {
                return Err(anyhow::anyhow!("transient revert failure"));
            }
            Ok(())
        }
    }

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

    #[test]
    fn undo_redo_stack_executes_reverts_and_truncates_redo_branch() {
        let value = Arc::new(AtomicI64::new(10));
        let stack = UndoStack::with_max_depth(10);

        stack
            .execute(AddDelta {
                target: Arc::clone(&value),
                delta: 5,
            })
            .unwrap();
        stack
            .execute(AddDelta {
                target: Arc::clone(&value),
                delta: 3,
            })
            .unwrap();
        assert_eq!(value.load(Ordering::SeqCst), 18);

        assert_eq!(stack.undo().unwrap().as_deref(), Some("add-delta"));
        assert_eq!(value.load(Ordering::SeqCst), 15);
        assert!(stack.can_redo());

        // Executing a new action must clear the redo branch.
        stack
            .execute(AddDelta {
                target: Arc::clone(&value),
                delta: 20,
            })
            .unwrap();
        assert_eq!(value.load(Ordering::SeqCst), 35);
        assert!(!stack.can_redo());

        assert_eq!(stack.undo().unwrap().as_deref(), Some("add-delta"));
        assert_eq!(value.load(Ordering::SeqCst), 15);
        assert_eq!(stack.redo().unwrap().as_deref(), Some("add-delta"));
        assert_eq!(value.load(Ordering::SeqCst), 35);
    }

    #[test]
    fn undo_and_redo_preserve_action_on_failure() {
        let fail_apply = Arc::new(AtomicBool::new(false));
        let fail_revert = Arc::new(AtomicBool::new(true));
        let stack = UndoStack::with_max_depth(10);

        stack
            .execute(FlakyAction {
                fail_apply: Arc::clone(&fail_apply),
                fail_revert: Arc::clone(&fail_revert),
            })
            .unwrap();
        assert!(stack.can_undo());

        // Failing revert must preserve the action on the undo stack.
        assert!(stack.undo().is_err());
        assert!(stack.can_undo());
        assert!(!stack.can_redo());

        // Once revert succeeds, action moves to redo stack.
        fail_revert.store(false, Ordering::SeqCst);
        assert_eq!(stack.undo().unwrap().as_deref(), Some("flaky-action"));
        assert!(!stack.can_undo());
        assert!(stack.can_redo());

        // Failing redo must preserve the action on the redo stack.
        fail_apply.store(true, Ordering::SeqCst);
        assert!(stack.redo().is_err());
        assert!(!stack.can_undo());
        assert!(stack.can_redo());
    }
}
