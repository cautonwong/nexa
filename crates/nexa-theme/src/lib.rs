#![forbid(unsafe_code)]
pub mod dtcg;
pub use dtcg::{DtcgThemePackage, TypographyScale, derive_from_system_accent, export_dtcg_json, import_dtcg_json};

use std::collections::HashMap;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    /// High information density for financial terminals and hardware consoles.
    Compact,
    /// Balanced density for IDEs, AI workspaces, and office apps.
    Comfortable,
}

/// Semantic color tokens aligned with gpui-kit's `.theme-schema.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeTokens {
    pub name: String,
    pub mode: ThemeMode,
    pub background: String,
    pub foreground: String,
    pub primary: String,
    pub primary_foreground: String,
    pub muted: String,
    pub border: String,
    pub selection_background: String,
}

impl ThemeTokens {
    pub fn default_dark() -> Self {
        Self {
            name: "Nexa Dark".into(),
            mode: ThemeMode::Dark,
            background: "#0f1117".into(),
            foreground: "#e6edf3".into(),
            primary: "#3b82f6".into(),
            primary_foreground: "#ffffff".into(),
            muted: "#1c212b".into(),
            border: "#2b3240".into(),
            selection_background: "#3b82f644".into(),
        }
    }

    pub fn default_light() -> Self {
        Self {
            name: "Nexa Light".into(),
            mode: ThemeMode::Light,
            background: "#ffffff".into(),
            foreground: "#111827".into(),
            primary: "#2563eb".into(),
            primary_foreground: "#ffffff".into(),
            muted: "#f3f4f6".into(),
            border: "#e5e7eb".into(),
            selection_background: "#2563eb33".into(),
        }
    }
}

pub struct ThemeRegistry {
    active_theme: RwLock<String>,
    density: RwLock<Density>,
    themes: RwLock<HashMap<String, ThemeTokens>>,
}

impl Default for ThemeRegistry {
    fn default() -> Self {
        let mut themes = HashMap::new();
        let dark = ThemeTokens::default_dark();
        let light = ThemeTokens::default_light();
        themes.insert(dark.name.clone(), dark);
        themes.insert(light.name.clone(), light);
        Self {
            active_theme: RwLock::new("Nexa Dark".into()),
            density: RwLock::new(Density::Comfortable),
            themes: RwLock::new(themes),
        }
    }
}

impl ThemeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, tokens: ThemeTokens) {
        self.themes
            .write()
            .expect("theme lock poisoned")
            .insert(tokens.name.clone(), tokens);
    }

    pub fn set_active(&self, name: &str) -> bool {
        let exists = self
            .themes
            .read()
            .expect("theme lock poisoned")
            .contains_key(name);
        if exists {
            *self.active_theme.write().expect("theme lock poisoned") = name.to_string();
        }
        exists
    }

    pub fn active(&self) -> ThemeTokens {
        let name = self.active_theme.read().expect("theme lock poisoned").clone();
        self.themes
            .read()
            .expect("theme lock poisoned")
            .get(&name)
            .cloned()
            .unwrap_or_else(ThemeTokens::default_dark)
    }

    pub fn set_density(&self, density: Density) {
        *self.density.write().expect("density lock poisoned") = density;
    }

    pub fn density(&self) -> Density {
        *self.density.read().expect("density lock poisoned")
    }
}

/// Namespaced i18n message catalog supporting runtime locale switching.
pub struct I18nRegistry {
    active_locale: RwLock<String>,
    fallback_locale: String,
    catalogs: RwLock<HashMap<String, HashMap<String, String>>>,
}

impl Default for I18nRegistry {
    fn default() -> Self {
        Self {
            active_locale: RwLock::new("zh-CN".into()),
            fallback_locale: "en-US".into(),
            catalogs: RwLock::new(HashMap::new()),
        }
    }
}

impl I18nRegistry {
    pub fn new(default_locale: impl Into<String>, fallback_locale: impl Into<String>) -> Self {
        Self {
            active_locale: RwLock::new(default_locale.into()),
            fallback_locale: fallback_locale.into(),
            catalogs: RwLock::new(HashMap::new()),
        }
    }

    pub fn insert_messages(&self, locale: impl Into<String>, entries: HashMap<String, String>) {
        let mut catalogs = self.catalogs.write().expect("i18n lock poisoned");
        catalogs.entry(locale.into()).or_default().extend(entries);
    }

    pub fn set_locale(&self, locale: impl Into<String>) {
        *self.active_locale.write().expect("i18n lock poisoned") = locale.into();
    }

    pub fn t(&self, key: &str) -> String {
        let locale = self.active_locale.read().expect("i18n lock poisoned").clone();
        let catalogs = self.catalogs.read().expect("i18n lock poisoned");
        catalogs
            .get(&locale)
            .and_then(|m| m.get(key))
            .or_else(|| catalogs.get(&self.fallback_locale).and_then(|m| m.get(key)))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_switching_and_density() {
        let reg = ThemeRegistry::new();
        assert_eq!(reg.active().mode, ThemeMode::Dark);
        assert!(reg.set_active("Nexa Light"));
        assert_eq!(reg.active().mode, ThemeMode::Light);
        reg.set_density(Density::Compact);
        assert_eq!(reg.density(), Density::Compact);
    }

    #[test]
    fn i18n_fallback_resolution() {
        let i18n = I18nRegistry::new("zh-CN", "en-US");
        i18n.insert_messages(
            "en-US",
            HashMap::from([
                ("app.title".into(), "Nexa Workbench".into()),
                ("menu.file".into(), "File".into()),
            ]),
        );
        i18n.insert_messages(
            "zh-CN",
            HashMap::from([("menu.file".into(), "文件".into())]),
        );
        assert_eq!(i18n.t("menu.file"), "文件");
        assert_eq!(i18n.t("app.title"), "Nexa Workbench");
        assert_eq!(i18n.t("missing.key"), "missing.key");
    }
}
