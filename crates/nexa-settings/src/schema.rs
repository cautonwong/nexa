use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone)]
pub enum SettingConstraint {
    Bool,
    Integer { min: i64, max: i64 },
    Float { min: f64, max: f64 },
    Text { non_empty: bool },
    OneOf(Vec<String>),
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SchemaValidationIssue {
    pub key: String,
    pub severity: &'static str,
    pub message: String,
}

/// Validates user/workspace JSON settings against typed rules and bounds.
#[derive(Debug, Default)]
pub struct SettingsSchemaValidator {
    rules: HashMap<String, SettingConstraint>,
}

impl SettingsSchemaValidator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, key: impl Into<String>, constraint: SettingConstraint) {
        self.rules.insert(key.into(), constraint);
    }

    pub fn validate(&self, settings: &Map<String, Value>) -> Vec<SchemaValidationIssue> {
        let mut issues = Vec::new();
        for (key, val) in settings {
            if key == "schema_version" {
                continue;
            }
            let Some(rule) = self.rules.get(key) else {
                issues.push(SchemaValidationIssue {
                    key: key.clone(),
                    severity: "warning",
                    message: format!("unknown setting key `{key}`"),
                });
                continue;
            };
            match rule {
                SettingConstraint::Bool => {
                    if !val.is_boolean() {
                        issues.push(SchemaValidationIssue {
                            key: key.clone(),
                            severity: "error",
                            message: format!("expected boolean for `{key}`"),
                        });
                    }
                }
                SettingConstraint::Integer { min, max } => match val.as_i64() {
                    Some(v) if v >= *min && v <= *max => {}
                    Some(v) => issues.push(SchemaValidationIssue {
                        key: key.clone(),
                        severity: "error",
                        message: format!("value {v} out of range [{min}..={max}]"),
                    }),
                    None => issues.push(SchemaValidationIssue {
                        key: key.clone(),
                        severity: "error",
                        message: format!("expected integer for `{key}`"),
                    }),
                },
                SettingConstraint::Float { min, max } => match val.as_f64() {
                    Some(v) if v >= *min && v <= *max => {}
                    Some(v) => issues.push(SchemaValidationIssue {
                        key: key.clone(),
                        severity: "error",
                        message: format!("value {v} out of range [{min}..={max}]"),
                    }),
                    None => issues.push(SchemaValidationIssue {
                        key: key.clone(),
                        severity: "error",
                        message: format!("expected number for `{key}`"),
                    }),
                },
                SettingConstraint::Text { non_empty } => match val.as_str() {
                    Some(s) if !*non_empty || !s.trim().is_empty() => {}
                    Some(_) => issues.push(SchemaValidationIssue {
                        key: key.clone(),
                        severity: "error",
                        message: format!("setting `{key}` cannot be empty"),
                    }),
                    None => issues.push(SchemaValidationIssue {
                        key: key.clone(),
                        severity: "error",
                        message: format!("expected string for `{key}`"),
                    }),
                },
                SettingConstraint::OneOf(allowed) => match val.as_str() {
                    Some(s) if allowed.iter().any(|a| a == s) => {}
                    _ => issues.push(SchemaValidationIssue {
                        key: key.clone(),
                        severity: "error",
                        message: format!("expected one of {allowed:?} for `{key}`"),
                    }),
                },
            }
        }
        issues
    }
}

type MigrationFn = Box<dyn Fn(&mut Map<String, Value>) + Send + Sync>;

/// Versioned, idempotent settings migrator for safe major-version desktop upgrades.
#[derive(Default)]
pub struct SettingsMigrator {
    steps: Vec<(u32, u32, MigrationFn)>,
}

impl SettingsMigrator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_step<F>(&mut self, from_version: u32, to_version: u32, f: F)
    where
        F: Fn(&mut Map<String, Value>) + Send + Sync + 'static,
    {
        self.steps.push((from_version, to_version, Box::new(f)));
        self.steps.sort_by_key(|(from, _, _)| *from);
    }

    /// Runs all applicable migration steps starting from `settings["schema_version"]` (default 1)
    /// and returns the final schema version.
    pub fn migrate(&self, settings: &mut Map<String, Value>) -> u32 {
        let mut ver = settings
            .get("schema_version")
            .and_then(|v| v.as_u64())
            .unwrap_or(1) as u32;

        loop {
            let Some((_, next_ver, step_fn)) = self.steps.iter().find(|(from, _, _)| *from == ver) else {
                break;
            };
            step_fn(settings);
            ver = *next_ver;
            settings.insert("schema_version".into(), Value::from(ver));
        }
        ver
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_typed_bounds_and_migrates_legacy_settings_idempotently() {
        let mut migrator = SettingsMigrator::new();
        migrator.add_step(1, 2, |map| {
            if let Some(old) = map.remove("ui.fontSize") {
                map.insert("ui.font_size".into(), old);
            }
        });
        migrator.add_step(2, 3, |map| {
            map.entry("theme.mode").or_insert_with(|| json!("dark"));
        });

        let mut cfg: Map<String, Value> = serde_json::from_value(json!({
            "schema_version": 1,
            "ui.fontSize": 14,
            "telemetry.poll_ms": 50000
        }))
        .unwrap();

        assert_eq!(migrator.migrate(&mut cfg), 3);
        // Running migrate again is strictly idempotent
        assert_eq!(migrator.migrate(&mut cfg), 3);
        assert_eq!(cfg["ui.font_size"], 14);
        assert_eq!(cfg["theme.mode"], "dark");

        let mut validator = SettingsSchemaValidator::new();
        validator.register("ui.font_size", SettingConstraint::Integer { min: 10, max: 32 });
        validator.register("theme.mode", SettingConstraint::OneOf(vec!["dark".into(), "light".into()]));
        validator.register("telemetry.poll_ms", SettingConstraint::Integer { min: 50, max: 10_000 });

        let issues = validator.validate(&cfg);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].key, "telemetry.poll_ms");
        assert_eq!(issues[0].severity, "error");
    }
}
