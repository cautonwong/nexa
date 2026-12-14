use std::collections::BTreeMap;

use serde::Serialize;

/// A semantic icon entry mapping a Nexa token (e.g. `"meter"`, `"shield"`) to a Lucide name and inline SVG.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct IconAsset {
    pub name: String,
    pub lucide_fallback: String,
    pub svg_markup: String,
}

/// Decoupled semantic icon registry for Nexa core, flagship apps, and third-party plugins.
#[derive(Debug, Clone)]
pub struct IconRegistry {
    icons: BTreeMap<String, IconAsset>,
}

impl Default for IconRegistry {
    fn default() -> Self {
        Self::with_builtin_icons()
    }
}

impl IconRegistry {
    pub fn with_builtin_icons() -> Self {
        let mut reg = Self {
            icons: BTreeMap::new(),
        };
        let builtins: &[(&str, &str, &str)] = &[
            ("meter", "gauge", r#"<svg viewBox="0 0 24 24"><path d="M12 14l4-4"/><path d="M3.34 19a10 10 0 1 1 17.32 0"/></svg>"#),
            ("serial", "cable", r#"<svg viewBox="0 0 24 24"><rect x="4" y="8" width="16" height="8" rx="2"/><path d="M8 12h.01M12 12h.01M16 12h.01"/></svg>"#),
            ("hex", "binary", r#"<svg viewBox="0 0 24 24"><rect x="6" y="4" width="4" height="6" rx="1"/><rect x="14" y="14" width="4" height="6" rx="1"/><path d="M14 4h2v6M6 14h2v6"/></svg>"#),
            ("database", "database", r#"<svg viewBox="0 0 24 24"><ellipse cx="12" cy="5" rx="9" ry="3"/><path d="M3 5v14a9 3 0 0 0 18 0V5"/></svg>"#),
            ("shield", "shield-check", r#"<svg viewBox="0 0 24 24"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>"#),
            ("alarm", "bell-ring", r#"<svg viewBox="0 0 24 24"><path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/></svg>"#),
            ("waveform", "activity", r#"<svg viewBox="0 0 24 24"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>"#),
            ("refresh", "refresh-cw", r#"<svg viewBox="0 0 24 24"><path d="M21 2v6h-6"/><path d="M3 12a9 9 0 0 1 15-6.7L21 8"/></svg>"#),
            ("export", "download", r#"<svg viewBox="0 0 24 24"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>"#),
            ("user", "user", r#"<svg viewBox="0 0 24 24"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>"#),
            ("lock", "lock", r#"<svg viewBox="0 0 24 24"><rect x="3" y="11" width="18" height="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>"#),
            ("puzzle", "puzzle", r#"<svg viewBox="0 0 24 24"><path d="M19 11h-2a2 2 0 1 1 0-4h2V5a2 2 0 0 0-2-2h-4v2a2 2 0 1 1-4 0V3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2z"/></svg>"#),
            ("globe", "globe", r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><line x1="2" y1="12" x2="22" y2="12"/></svg>"#),
            ("terminal", "terminal", r#"<svg viewBox="0 0 24 24"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>"#),
            ("search", "search", r#"<svg viewBox="0 0 24 24"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>"#),
            ("settings", "settings", r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3"/><circle cx="12" cy="12" r="9"/></svg>"#),
            ("compass", "compass", r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><polygon points="16.24 7.76 14.12 14.12 7.76 16.24 9.88 9.88 16.24 7.76"/></svg>"#),
            ("history", "history", r#"<svg viewBox="0 0 24 24"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/></svg>"#),
            ("git-branch", "git-branch", r#"<svg viewBox="0 0 24 24"><line x1="6" y1="3" x2="6" y2="15"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/></svg>"#),
            ("cpu", "cpu", r#"<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="2"/><rect x="9" y="9" width="6" height="6"/></svg>"#),
            ("coins", "coins", r#"<svg viewBox="0 0 24 24"><circle cx="8" cy="8" r="6"/><path d="M18.09 10.37A6 6 0 1 1 10.34 18"/></svg>"#),
            ("folder-open", "folder-open", r#"<svg viewBox="0 0 24 24"><path d="M2 6a2 2 0 0 1 2-2h5l2 2h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z"/></svg>"#),
            ("layers", "layers", r#"<svg viewBox="0 0 24 24"><polygon points="12 2 2 7 12 12 22 7 12 2"/><polyline points="2 17 12 22 22 17"/><polyline points="2 12 12 17 22 12"/></svg>"#),
            ("alert-triangle", "alert-triangle", r#"<svg viewBox="0 0 24 24"><path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>"#),
            ("check-circle", "check-circle", r#"<svg viewBox="0 0 24 24"><path d="M22 11.08V12a10 10 0 1 1-5.93-9.14"/><polyline points="22 4 12 14.01 9 11.01"/></svg>"#),
            ("radar", "radar", r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><circle cx="12" cy="12" r="6"/><circle cx="12" cy="12" r="2"/></svg>"#),
            ("sparkles", "sparkles", r#"<svg viewBox="0 0 24 24"><path d="M12 3l1.9 5.8L20 11l-6.1 2.2L12 19l-1.9-5.8L4 11l6.1-2.2z"/></svg>"#),
            ("network", "network", r#"<svg viewBox="0 0 24 24"><rect x="16" y="16" width="6" height="6" rx="1"/><rect x="2" y="16" width="6" height="6" rx="1"/><rect x="9" y="2" width="6" height="6" rx="1"/><path d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3"/><path d="M12 12V8"/></svg>"#),
            ("shield-alert", "shield-alert", r#"<svg viewBox="0 0 24 24"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/></svg>"#),
            ("git-pull-request", "git-pull-request", r#"<svg viewBox="0 0 24 24"><circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M13 6h3a2 2 0 0 1 2 2v7"/><line x1="6" y1="9" x2="6" y2="21"/></svg>"#),
        ];
        for &(name, lucide, svg) in builtins {
            reg.icons.insert(
                name.to_string(),
                IconAsset {
                    name: name.to_string(),
                    lucide_fallback: lucide.to_string(),
                    svg_markup: svg.to_string(),
                },
            );
        }
        reg
    }

    /// Registers a custom plugin SVG icon after sanitizing against embedded `<script` or event handlers.
    pub fn register_svg(
        &mut self,
        name: impl Into<String>,
        lucide_fallback: impl Into<String>,
        svg_markup: impl Into<String>,
    ) -> Result<(), String> {
        let svg = svg_markup.into();
        let lower = svg.to_ascii_lowercase();
        if !lower.trim_start().starts_with("<svg") || !lower.contains("</svg>") {
            return Err("icon markup must be a valid <svg>...</svg> element".into());
        }
        if lower.contains("<script") || lower.contains("onload=") || lower.contains("onerror=") || lower.contains("javascript:") {
            return Err("unsafe script or event handler detected in SVG icon".into());
        }
        let key = name.into();
        self.icons.insert(
            key.clone(),
            IconAsset {
                name: key,
                lucide_fallback: lucide_fallback.into(),
                svg_markup: svg,
            },
        );
        Ok(())
    }

    pub fn resolve(&self, name: &str) -> &IconAsset {
        self.icons
            .get(name)
            .or_else(|| self.icons.get("puzzle"))
            .expect("builtin puzzle fallback icon exists")
    }

    pub fn len(&self) -> usize {
        self.icons.len()
    }

    pub fn is_empty(&self) -> bool {
        self.icons.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_builtin_engineering_icons_and_blocks_xss_svg_registration() {
        let mut reg = IconRegistry::with_builtin_icons();
        assert!(reg.len() >= 16);
        assert_eq!(reg.resolve("meter").lucide_fallback, "gauge");
        assert_eq!(reg.resolve("unknown-token").name, "puzzle");

        assert!(reg
            .register_svg("custom-chip", "cpu", r#"<svg viewBox="0 0 24 24"><rect x="6" y="6" width="12" height="12"/></svg>"#)
            .is_ok());
        assert_eq!(reg.resolve("custom-chip").lucide_fallback, "cpu");

        assert!(reg
            .register_svg("evil", "alert", r#"<svg onload="alert(1)"></svg>"#)
            .is_err());
    }
}
