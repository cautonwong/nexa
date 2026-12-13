//! Native-Feel Desktop UX Ship-Readiness Auditor & WCAG 2.2 Focus-Not-Obscured (2.4.12) Gate.
//!
//! Grounded in industry desktop UX standards (Raycast 2.0 native-feel ship audit,
//! Evil Martians 2026 devtool guidelines, RAIL latency budgets, and WCAG 2.2 SC 2.4.12):
//! - Catches the exact anti-patterns that make desktop apps feel web-y or sluggish:
//!   `cursor: pointer` on list rows, blocking modal popups for transient status,
//!   sluggish page fade transitions, ignoring OS system accent colors, missing
//!   `tabular-nums` in high-density engineering tables, and exceeding `<150ms` cold-start
//!   or `<100ms` input-to-paint P75 budgets.
//! - Geometrically verifies **WCAG 2.2 SC 2.4.12 (Focus Not Obscured)** so keyboard-focused
//!   controls are never hidden beneath sticky headers, toolbars, or floating overlays.

use serde::{Deserialize, Serialize};

use crate::verify::UiRect;

/// Severity of a desktop UX ship-readiness finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UxFindingSeverity {
    Blocker,
    Warning,
}

/// Single actionable finding from the native-feel or focus-visibility audit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UxAuditFinding {
    pub code: String,
    pub severity: UxFindingSeverity,
    pub message: String,
    pub remediation: String,
}

/// Measurable UI/UX & performance properties of a desktop application build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeFeelSpec {
    pub app_name: String,
    /// True if list/table rows incorrectly use web-style hand (`pointer`) cursors.
    pub pointer_cursor_on_rows: bool,
    /// Duration of page/tab fade transitions in ms (`0` = instant native switch).
    pub page_fade_transition_ms: u32,
    /// True if transient status/errors interrupt flow with blocking modal dialogs.
    pub blocking_modal_for_status: bool,
    /// True if the theme respects the OS system accent color & dark/light appearance.
    pub respects_system_accent: bool,
    /// True if numeric columns (voltages, prices, timestamps, addresses) use `tabular-nums`.
    pub tabular_nums_in_data_grids: bool,
    /// Cold-start launch time in milliseconds (native GPUI target: <= 150ms).
    pub cold_start_ms: u32,
    /// Steady-state idle resident memory in MiB (native GPUI target: <= 150 MiB).
    pub idle_rss_mb: u32,
    /// P75 Interaction-to-Next-Paint latency in milliseconds (RAIL target: <= 100ms).
    pub input_to_paint_p75_ms: u32,
}

/// Complete ship-readiness UX report scored 0..=100.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UxAuditReport {
    pub app_name: String,
    pub score: u8,
    pub passed: bool,
    pub findings: Vec<UxAuditFinding>,
}

/// Audits a desktop app's native-feel ergonomics and RAIL responsiveness budgets.
pub fn audit_native_feel(spec: &NativeFeelSpec) -> UxAuditReport {
    let mut findings = Vec::new();
    let mut score: i32 = 100;

    if spec.pointer_cursor_on_rows {
        score -= 10;
        findings.push(UxAuditFinding {
            code: "NATIVE-01".into(),
            severity: UxFindingSeverity::Warning,
            message: "list/table rows use web-style pointer cursor instead of native selection highlight".into(),
            remediation: "use default arrow cursor with subtle hover/selection surface highlight".into(),
        });
    }

    if spec.page_fade_transition_ms > 0 {
        score -= 10;
        findings.push(UxAuditFinding {
            code: "NATIVE-02".into(),
            severity: UxFindingSeverity::Warning,
            message: format!(
                "view switching adds {}ms fade transition, hurting perceived snappiness",
                spec.page_fade_transition_ms
            ),
            remediation: "switch desktop views instantaneously (0ms fade) like Zed/Linear/Raycast".into(),
        });
    }

    if spec.blocking_modal_for_status {
        score -= 15;
        findings.push(UxAuditFinding {
            code: "NATIVE-03".into(),
            severity: UxFindingSeverity::Blocker,
            message: "transient status or recoverable errors use blocking modal dialogs".into(),
            remediation: "route non-destructive feedback to non-blocking status bar or inline banner (Blender pattern)".into(),
        });
    }

    if !spec.respects_system_accent {
        score -= 8;
        findings.push(UxAuditFinding {
            code: "NATIVE-04".into(),
            severity: UxFindingSeverity::Warning,
            message: "hardcoded brand accent ignores OS system accent / dark-mode appearance".into(),
            remediation: "bind primary focus ring and selection tokens to OS accent preference".into(),
        });
    }

    if !spec.tabular_nums_in_data_grids {
        score -= 12;
        findings.push(UxAuditFinding {
            code: "DENSITY-01".into(),
            severity: UxFindingSeverity::Warning,
            message: "data grids lack tabular-nums alignment, causing jitter during live telemetry updates".into(),
            remediation: "enable monospace / tabular-nums font features for numeric register, price, and timestamp columns".into(),
        });
    }

    if spec.cold_start_ms > 150 {
        score -= 15;
        findings.push(UxAuditFinding {
            code: "PERF-01".into(),
            severity: UxFindingSeverity::Blocker,
            message: format!("cold-start {}ms exceeds 150ms native desktop target", spec.cold_start_ms),
            remediation: "lazy-load non-active panels and defer plugin initialization off the startup path".into(),
        });
    }

    if spec.idle_rss_mb > 150 {
        score -= 10;
        findings.push(UxAuditFinding {
            code: "PERF-02".into(),
            severity: UxFindingSeverity::Warning,
            message: format!("idle RSS {} MiB exceeds 150 MiB native GPUI budget", spec.idle_rss_mb),
            remediation: "tear down hidden secondary WebViews and cap glyph/image cache size".into(),
        });
    }

    if spec.input_to_paint_p75_ms > 100 {
        score -= 20;
        findings.push(UxAuditFinding {
            code: "RAIL-01".into(),
            severity: UxFindingSeverity::Blocker,
            message: format!(
                "input-to-paint P75 {}ms exceeds 100ms RAIL responsiveness budget",
                spec.input_to_paint_p75_ms
            ),
            remediation: "move blocking I/O to nexa-runtime and apply optimistic local UI updates in <50ms".into(),
        });
    }

    let has_blocker = findings
        .iter()
        .any(|f| f.severity == UxFindingSeverity::Blocker);
    UxAuditReport {
        app_name: spec.app_name.clone(),
        score: score.clamp(0, 100) as u8,
        passed: !has_blocker && score >= 80,
        findings,
    }
}

/// Result of checking WCAG 2.2 SC 2.4.12 (Focus Not Obscured) for a keyboard-focused widget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FocusVisibilityCheck {
    pub focused_id: String,
    pub obscured_by: Vec<String>,
    pub occluded_area_ratio: f32,
    pub wcag_2_4_12_passed: bool,
}

/// Geometrically verifies that a keyboard-focused rectangle is not obscured by sticky
/// headers, floating toolbars, drawers, or toast overlays (WCAG 2.2 SC 2.4.12).
pub fn audit_focus_not_obscured(
    focused_id: impl Into<String>,
    focused: &UiRect,
    sticky_occluders: &[(&str, UiRect)],
) -> FocusVisibilityCheck {
    let focused_area = (focused.width.max(0) as i64) * (focused.height.max(0) as i64);
    let mut obscured_by = Vec::new();
    let mut occluded_area = 0_i64;

    for (name, occ) in sticky_occluders {
        let x_overlap =
            (focused.right().min(occ.right()) - focused.x.max(occ.x)).max(0) as i64;
        let y_overlap =
            (focused.bottom().min(occ.bottom()) - focused.y.max(occ.y)).max(0) as i64;
        let area = x_overlap * y_overlap;
        if area > 0 {
            obscured_by.push((*name).to_string());
            occluded_area += area;
        }
    }

    let ratio = if focused_area <= 0 {
        0.0_f32
    } else {
        (occluded_area as f32 / focused_area as f32).min(1.0)
    };

    FocusVisibilityCheck {
        focused_id: focused_id.into(),
        obscured_by,
        occluded_area_ratio: ratio,
        // WCAG 2.2 AAA / strict desktop engineering bar: zero occlusion of focused target.
        wcag_2_4_12_passed: ratio == 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_feel_audit_passes_gpui_grade_app_and_flags_web_antipatterns() {
        let good = NativeFeelSpec {
            app_name: "nexa-meter-studio".into(),
            pointer_cursor_on_rows: false,
            page_fade_transition_ms: 0,
            blocking_modal_for_status: false,
            respects_system_accent: true,
            tabular_nums_in_data_grids: true,
            cold_start_ms: 65,
            idle_rss_mb: 88,
            input_to_paint_p75_ms: 16,
        };
        let r_good = audit_native_feel(&good);
        assert!(r_good.passed);
        assert_eq!(r_good.score, 100);
        assert!(r_good.findings.is_empty());

        let weby = NativeFeelSpec {
            app_name: "sluggish-wrapper".into(),
            pointer_cursor_on_rows: true,
            page_fade_transition_ms: 250,
            blocking_modal_for_status: true,
            respects_system_accent: false,
            tabular_nums_in_data_grids: false,
            cold_start_ms: 950,
            idle_rss_mb: 420,
            input_to_paint_p75_ms: 180,
        };
        let r_bad = audit_native_feel(&weby);
        assert!(!r_bad.passed);
        assert_eq!(r_bad.score, 0);
        assert_eq!(r_bad.findings.len(), 8);
    }

    #[test]
    fn wcag_focus_not_obscured_catches_sticky_header_covering_focused_control() {
        let focused = UiRect {
            id: "focused".into(),
            x: 100,
            y: 30,
            width: 200,
            height: 40,
        };
        let sticky_header = UiRect {
            id: "sticky-toolbar".into(),
            x: 0,
            y: 0,
            width: 1280,
            height: 50,
        };
        let check = audit_focus_not_obscured(
            "register-input",
            &focused,
            &[("sticky-toolbar", sticky_header.clone())],
        );
        assert!(!check.wcag_2_4_12_passed);
        assert_eq!(check.obscured_by, vec!["sticky-toolbar".to_string()]);
        assert!((check.occluded_area_ratio - 0.5).abs() < 1e-5);

        let clear = UiRect {
            id: "clear".into(),
            x: 100,
            y: 80,
            width: 200,
            height: 40,
        };
        let ok = audit_focus_not_obscured(
            "register-input",
            &clear,
            &[("sticky-toolbar", sticky_header)],
        );
        assert!(ok.wcag_2_4_12_passed);
        assert!(ok.obscured_by.is_empty());
    }
}
