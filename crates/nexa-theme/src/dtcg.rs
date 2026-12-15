//! Design Tokens Community Group (DTCG) Semantic Token Engine & OS System Accent Derivation.
//!
//! Implements the W3C Design Tokens Community Group (`$value` / `$type` / `$description`)
//! JSON interchange format for `ThemeTokens` and engineering typography scales (enforcing
//! `tabular-nums` alignment for live telemetry grids), plus automatic OS system-accent
//! derivation with optional high-contrast boosting.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{ThemeMode, ThemeTokens};

/// High-density engineering typography scale enforcing `tabular-nums` on numeric readouts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypographyScale {
    pub ui_font_family: String,
    pub mono_font_family: String,
    pub body_size_px: u16,
    pub compact_table_size_px: u16,
    pub code_size_px: u16,
    pub tabular_nums_enabled: bool,
}

impl Default for TypographyScale {
    fn default() -> Self {
        Self {
            ui_font_family: "Inter, -apple-system, Segoe UI, sans-serif".into(),
            mono_font_family: "JetBrains Mono, Cascadia Code, monospace".into(),
            body_size_px: 13,
            compact_table_size_px: 12,
            code_size_px: 12,
            tabular_nums_enabled: true,
        }
    }
}

/// Complete portable DTCG token package combining color tokens and engineering typography.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DtcgThemePackage {
    pub theme: ThemeTokens,
    pub typography: TypographyScale,
}

/// Exports a [`DtcgThemePackage`] into W3C DTCG JSON (`$value`, `$type`, `$description`).
pub fn export_dtcg_json(pkg: &DtcgThemePackage) -> Value {
    let mode_str = match pkg.theme.mode {
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
        ThemeMode::System => "system",
    };
    json!({
        "$schema": "https://tr.designtokens.org/format/2025.10/",
        "meta": {
            "name": { "$value": pkg.theme.name, "$type": "string" },
            "mode": { "$value": mode_str, "$type": "string" }
        },
        "color": {
            "background": { "$value": pkg.theme.background, "$type": "color", "$description": "Primary window surface" },
            "foreground": { "$value": pkg.theme.foreground, "$type": "color", "$description": "Primary readable text" },
            "primary": { "$value": pkg.theme.primary, "$type": "color", "$description": "OS/Brand accent color" },
            "primary_foreground": { "$value": pkg.theme.primary_foreground, "$type": "color" },
            "muted": { "$value": pkg.theme.muted, "$type": "color", "$description": "Secondary panel surface" },
            "border": { "$value": pkg.theme.border, "$type": "color", "$description": "Hairline divider" },
            "selection_background": { "$value": pkg.theme.selection_background, "$type": "color" }
        },
        "typography": {
            "ui_font_family": { "$value": pkg.typography.ui_font_family, "$type": "fontFamily" },
            "mono_font_family": { "$value": pkg.typography.mono_font_family, "$type": "fontFamily" },
            "body_size_px": { "$value": pkg.typography.body_size_px, "$type": "dimension" },
            "compact_table_size_px": { "$value": pkg.typography.compact_table_size_px, "$type": "dimension" },
            "code_size_px": { "$value": pkg.typography.code_size_px, "$type": "dimension" },
            "tabular_nums_enabled": { "$value": pkg.typography.tabular_nums_enabled, "$type": "boolean" }
        }
    })
}

fn read_str_token(root: &Value, group: &str, key: &str) -> Result<String, String> {
    root.get(group)
        .and_then(|g| g.get(key))
        .and_then(|t| t.get("$value"))
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| format!("missing DTCG string token `{group}.{key}.$value`"))
}

fn read_u16_token(root: &Value, group: &str, key: &str) -> Result<u16, String> {
    root.get(group)
        .and_then(|g| g.get(key))
        .and_then(|t| t.get("$value"))
        .and_then(Value::as_u64)
        .and_then(|v| u16::try_from(v).ok())
        .ok_or_else(|| format!("missing DTCG numeric token `{group}.{key}.$value`"))
}

/// Imports and validates a W3C DTCG JSON document back into a [`DtcgThemePackage`].
pub fn import_dtcg_json(doc: &Value) -> Result<DtcgThemePackage, String> {
    let name = read_str_token(doc, "meta", "name")?;
    let mode = match read_str_token(doc, "meta", "mode")?.as_str() {
        "light" => ThemeMode::Light,
        "dark" => ThemeMode::Dark,
        "system" => ThemeMode::System,
        other => return Err(format!("invalid theme mode `{other}` in DTCG token file")),
    };

    let theme = ThemeTokens {
        name,
        mode,
        background: read_str_token(doc, "color", "background")?,
        foreground: read_str_token(doc, "color", "foreground")?,
        primary: read_str_token(doc, "color", "primary")?,
        primary_foreground: read_str_token(doc, "color", "primary_foreground")?,
        muted: read_str_token(doc, "color", "muted")?,
        border: read_str_token(doc, "color", "border")?,
        selection_background: read_str_token(doc, "color", "selection_background")?,
    };

    let tabular = doc
        .get("typography")
        .and_then(|g| g.get("tabular_nums_enabled"))
        .and_then(|t| t.get("$value"))
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let typography = TypographyScale {
        ui_font_family: read_str_token(doc, "typography", "ui_font_family")?,
        mono_font_family: read_str_token(doc, "typography", "mono_font_family")?,
        body_size_px: read_u16_token(doc, "typography", "body_size_px")?,
        compact_table_size_px: read_u16_token(doc, "typography", "compact_table_size_px")?,
        code_size_px: read_u16_token(doc, "typography", "code_size_px")?,
        tabular_nums_enabled: tabular,
    };

    Ok(DtcgThemePackage { theme, typography })
}

fn parse_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.trim().trim_start_matches('#');
    if !h.is_ascii() || h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some((r, g, b))
}

/// Derives an OS-accent-aligned theme from a base theme, computing readable `primary_foreground`
/// via relative luminance, translucent `selection_background`, and optional high-contrast borders.
pub fn derive_from_system_accent(
    base: &ThemeTokens,
    os_accent_hex: &str,
    high_contrast: bool,
) -> Result<ThemeTokens, String> {
    let (r, g, b) = parse_rgb(os_accent_hex)
        .ok_or_else(|| format!("invalid 6-digit hex OS accent `{os_accent_hex}`"))?;
    let clean_accent = format!("#{r:02x}{g:02x}{b:02x}");

    // Perceived luminance determines whether black or white text has higher contrast on accent.
    let luma = 0.2126 * (r as f64) + 0.7152 * (g as f64) + 0.0722 * (b as f64);
    let primary_fg = if luma > 160.0 { "#0b0f19" } else { "#ffffff" };
    let selection_alpha = if base.mode == ThemeMode::Dark {
        "44"
    } else {
        "33"
    };

    let mut derived = base.clone();
    derived.primary = clean_accent.clone();
    derived.primary_foreground = primary_fg.into();
    derived.selection_background = format!("{clean_accent}{selection_alpha}");

    if high_contrast {
        if derived.mode == ThemeMode::Dark {
            derived.background = "#000000".into();
            derived.foreground = "#ffffff".into();
            derived.border = "#6b7280".into();
        } else {
            derived.background = "#ffffff".into();
            derived.foreground = "#000000".into();
            derived.border = "#374151".into();
        }
    }

    Ok(derived)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dtcg_roundtrips_theme_and_derives_accessible_system_accent() {
        let base = ThemeTokens::default_dark();
        let derived = derive_from_system_accent(&base, "#facc15", true).unwrap();
        // Bright yellow accent -> dark foreground for WCAG contrast, pure black/white high-contrast mode.
        assert_eq!(derived.primary, "#facc15");
        assert_eq!(derived.primary_foreground, "#0b0f19");
        assert_eq!(derived.selection_background, "#facc1544");
        assert_eq!(derived.background, "#000000");
        assert_eq!(derived.foreground, "#ffffff");

        let pkg = DtcgThemePackage {
            theme: derived,
            typography: TypographyScale::default(),
        };
        let dtcg_json = export_dtcg_json(&pkg);
        assert_eq!(dtcg_json["color"]["primary"]["$type"], "color");
        assert_eq!(dtcg_json["typography"]["tabular_nums_enabled"]["$value"], true);

        let restored = import_dtcg_json(&dtcg_json).unwrap();
        assert_eq!(restored, pkg);
    }

    #[test]
    fn parse_rgb_rejects_non_ascii_hex_without_panicking() {
        assert_eq!(parse_rgb("#你好"), None);
        let base = ThemeTokens::default_dark();
        assert!(derive_from_system_accent(&base, "#你好", false).is_err());
    }
}
