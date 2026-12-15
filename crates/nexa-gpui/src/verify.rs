//! Automated UI Layout Audit, Pixel-Parity Oracle, and PNG Artifact Verification (v2.2).
//!
//! Turns headless Wayland/Lavapipe visual checks into deterministic, CI-enforceable
//! quality gates:
//! - `LayoutAudit`: guarantees zero panel overlap and zero viewport clipping
//! - `PixelParityOracle`: compares CPU/reference vs GPU frames within `<= 1/255` tolerance
//! - `verify_png_artifact`: validates PNG magic signature, IHDR dimensions, and IEND footer

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VerifyError {
    #[error("I/O error reading artifact: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid PNG signature or truncated header")]
    InvalidPngHeader,
    #[error("PNG dimensions {actual_w}x{actual_h} smaller than minimum {min_w}x{min_h}")]
    DimensionsTooSmall {
        actual_w: u32,
        actual_h: u32,
        min_w: u32,
        min_h: u32,
    },
    #[error("PNG missing IEND chunk")]
    MissingIend,
    #[error("frame dimension mismatch: expected {exp_w}x{exp_h}, got {act_w}x{act_h}")]
    FrameDimensionMismatch {
        exp_w: u32,
        exp_h: u32,
        act_w: u32,
        act_h: u32,
    },
    #[error("frame buffer truncated: expected at least {expected_bytes} bytes, got {actual_bytes}")]
    TruncatedFrameBuffer {
        expected_bytes: usize,
        actual_bytes: usize,
    },
}

/// Axis-aligned UI bounding rectangle in logical pixels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiRect {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl UiRect {
    pub fn new(id: impl Into<String>, x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            id: id.into(),
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub fn intersection_area(&self, other: &Self) -> i32 {
        let overlap_w = (self.right().min(other.right()) - self.x.max(other.x)).max(0);
        let overlap_h = (self.bottom().min(other.bottom()) - self.y.max(other.y)).max(0);
        overlap_w * overlap_h
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayoutViolation {
    ZeroSized {
        id: String,
    },
    OutOfViewport {
        id: String,
        viewport_w: i32,
        viewport_h: i32,
    },
    Overlap {
        a: String,
        b: String,
        area: i32,
    },
}

/// Deterministic layout geometry checker for GPUI split panes and panels.
pub struct LayoutAudit;

impl LayoutAudit {
    pub fn audit(
        viewport_w: i32,
        viewport_h: i32,
        rects: &[UiRect],
    ) -> Result<(), Vec<LayoutViolation>> {
        let mut violations = Vec::new();
        for rect in rects {
            if rect.width <= 0 || rect.height <= 0 {
                violations.push(LayoutViolation::ZeroSized {
                    id: rect.id.clone(),
                });
            }
            if rect.x < 0 || rect.y < 0 || rect.right() > viewport_w || rect.bottom() > viewport_h {
                violations.push(LayoutViolation::OutOfViewport {
                    id: rect.id.clone(),
                    viewport_w,
                    viewport_h,
                });
            }
        }
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let area = rects[i].intersection_area(&rects[j]);
                if area > 0 {
                    violations.push(LayoutViolation::Overlap {
                        a: rects[i].id.clone(),
                        b: rects[j].id.clone(),
                        area,
                    });
                }
            }
        }
        if violations.is_empty() {
            Ok(())
        } else {
            Err(violations)
        }
    }
}

/// Uncompressed RGBA8 frame buffer for pixel-parity comparison.
#[derive(Debug, Clone)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaFrame {
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let count = (width as usize) * (height as usize);
        let mut pixels = Vec::with_capacity(count * 4);
        for _ in 0..count {
            pixels.extend_from_slice(&rgba);
        }
        Self {
            width,
            height,
            pixels,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParityReport {
    pub total_pixels: usize,
    pub differing_pixels: usize,
    pub max_channel_diff: u8,
    pub mean_abs_error: f64,
    pub passed: bool,
}

/// Compares a reference (CPU oracle) frame against a rendered (GPU) frame.
pub struct PixelParityOracle;

impl PixelParityOracle {
    /// Checks pixel parity with per-channel tolerance (e.g., `1` for `<= 1/255`).
    pub fn compare(
        expected: &RgbaFrame,
        actual: &RgbaFrame,
        max_channel_tolerance: u8,
    ) -> Result<ParityReport, VerifyError> {
        if expected.width != actual.width || expected.height != actual.height {
            return Err(VerifyError::FrameDimensionMismatch {
                exp_w: expected.width,
                exp_h: expected.height,
                act_w: actual.width,
                act_h: actual.height,
            });
        }
        let total_pixels = (expected.width as usize)
            .checked_mul(expected.height as usize)
            .ok_or(VerifyError::TruncatedFrameBuffer {
                expected_bytes: usize::MAX,
                actual_bytes: expected.pixels.len().min(actual.pixels.len()),
            })?;
        let expected_bytes = total_pixels
            .checked_mul(4)
            .ok_or(VerifyError::TruncatedFrameBuffer {
                expected_bytes: usize::MAX,
                actual_bytes: expected.pixels.len().min(actual.pixels.len()),
            })?;
        if expected.pixels.len() < expected_bytes {
            return Err(VerifyError::TruncatedFrameBuffer {
                expected_bytes,
                actual_bytes: expected.pixels.len(),
            });
        }
        if actual.pixels.len() < expected_bytes {
            return Err(VerifyError::TruncatedFrameBuffer {
                expected_bytes,
                actual_bytes: actual.pixels.len(),
            });
        }
        let mut differing_pixels = 0usize;
        let mut max_channel_diff = 0u8;
        let mut total_abs_diff = 0u64;

        for idx in 0..total_pixels {
            let base = idx * 4;
            let mut pixel_exceeds = false;
            for c in 0..4 {
                let d = expected.pixels[base + c].abs_diff(actual.pixels[base + c]);
                if d > max_channel_diff {
                    max_channel_diff = d;
                }
                if d > max_channel_tolerance {
                    pixel_exceeds = true;
                }
                total_abs_diff += d as u64;
            }
            if pixel_exceeds {
                differing_pixels += 1;
            }
        }

        let mean_abs_error = if total_pixels == 0 {
            0.0
        } else {
            total_abs_diff as f64 / (total_pixels as f64 * 4.0)
        };

        Ok(ParityReport {
            total_pixels,
            differing_pixels,
            max_channel_diff,
            mean_abs_error,
            passed: differing_pixels == 0,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PngArtifactInfo {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: u8,
    pub file_bytes: usize,
}

/// Validates a rendered PNG screenshot artifact on disk (magic, IHDR dimensions, IEND).
pub fn verify_png_artifact(
    path: impl AsRef<Path>,
    min_width: u32,
    min_height: u32,
) -> Result<PngArtifactInfo, VerifyError> {
    const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let bytes = fs::read(path)?;
    if bytes.len() < 33 || bytes[..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return Err(VerifyError::InvalidPngHeader);
    }

    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let bit_depth = bytes[24];
    let color_type = bytes[25];

    if width < min_width || height < min_height {
        return Err(VerifyError::DimensionsTooSmall {
            actual_w: width,
            actual_h: height,
            min_w: min_width,
            min_h: min_height,
        });
    }

    let has_iend = bytes.windows(4).any(|w| w == b"IEND");
    if !has_iend {
        return Err(VerifyError::MissingIend);
    }

    Ok(PngArtifactInfo {
        width,
        height,
        bit_depth,
        color_type,
        file_bytes: bytes.len(),
    })
}


fn srgb_channel_luminance(channel: u8) -> f64 {
    let s = (channel as f64) / 255.0;
    if s <= 0.03928 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Computes WCAG 2.1 relative luminance in `[0.0, 1.0]` for a `0xRRGGBB` color.
pub fn relative_luminance(rgb_hex: u32) -> f64 {
    let r = ((rgb_hex >> 16) & 0xFF) as u8;
    let g = ((rgb_hex >> 8) & 0xFF) as u8;
    let b = (rgb_hex & 0xFF) as u8;
    0.2126 * srgb_channel_luminance(r)
        + 0.7152 * srgb_channel_luminance(g)
        + 0.0722 * srgb_channel_luminance(b)
}

/// Computes the exact WCAG 2.1 contrast ratio in `[1.0, 21.0]` between two `0xRRGGBB` colors.
pub fn wcag_contrast_ratio(fg_hex: u32, bg_hex: u32) -> f64 {
    let l1 = relative_luminance(fg_hex);
    let l2 = relative_luminance(bg_hex);
    let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (lighter + 0.05) / (darker + 0.05)
}

/// Audits whether `(fg_hex, bg_hex)` meets a minimum WCAG contrast threshold (e.g. `4.5` for AA normal text).
pub fn audit_theme_contrast(fg_hex: u32, bg_hex: u32, min_ratio: f64) -> Result<f64, String> {
    let ratio = wcag_contrast_ratio(fg_hex, bg_hex);
    if ratio >= min_ratio {
        Ok(ratio)
    } else {
        Err(format!(
            "WCAG contrast failure: fg=#{fg_hex:06X} on bg=#{bg_hex:06X} has ratio {ratio:.2}:1 (required >= {min_ratio:.2}:1)"
        ))
    }
}

/// Audit report catching cached-view paint reuse dropping window-control hitboxes
/// (`zed-industries/gpui` cached-view hitbox bug) or zero-area titlebar buttons.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowControlHitboxAudit {
    pub passed: bool,
    pub missing_controls: Vec<String>,
    pub zero_area_controls: Vec<String>,
}

/// Verifies that close/minimize/maximize window control hitboxes remain present with non-zero
/// hit area after cached-view paint reuse.
pub fn audit_window_control_hitboxes(
    controls: &[(&str, UiRect)],
) -> WindowControlHitboxAudit {
    let required = ["window.close", "window.minimize", "window.maximize"];
    let mut missing = Vec::new();
    let mut zero_area = Vec::new();
    for req in required {
        match controls.iter().find(|(id, _)| *id == req) {
            None => missing.push(req.to_string()),
            Some((_, rect)) if rect.width <= 0 || rect.height <= 0 => {
                zero_area.push(req.to_string());
            }
            Some(_) => {}
        }
    }
    WindowControlHitboxAudit {
        passed: missing.is_empty() && zero_area.is_empty(),
        missing_controls: missing,
        zero_area_controls: zero_area,
    }
}

/// Guards against `zed-industries/gpui#241` (light-on-dark contrast variables regressing):
/// asserts BOTH dark and light theme foreground/background pairs pass WCAG AA (>= 4.5:1).
pub fn audit_dark_light_contrast_pair(
    dark_fg: u32,
    dark_bg: u32,
    light_fg: u32,
    light_bg: u32,
) -> bool {
    audit_theme_contrast(dark_fg, dark_bg, 4.5).is_ok()
        && audit_theme_contrast(light_fg, light_bg, 4.5).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_audit_passes_clean_split_and_catches_overlap_or_clipping() {
        let clean = vec![
            UiRect::new("sidebar", 0, 0, 220, 800),
            UiRect::new("center", 220, 0, 780, 800),
            UiRect::new("inspector", 1000, 0, 280, 800),
        ];
        assert!(LayoutAudit::audit(1280, 800, &clean).is_ok());

        let broken = vec![
            UiRect::new("sidebar", 0, 0, 240, 800),
            UiRect::new("center", 220, 0, 1100, 800), // overlaps sidebar & clips viewport
        ];
        let errs = LayoutAudit::audit(1280, 800, &broken).unwrap_err();
        assert!(errs.iter().any(|e| matches!(e, LayoutViolation::Overlap { .. })));
        assert!(errs.iter().any(|e| matches!(e, LayoutViolation::OutOfViewport { .. })));
    }

    #[test]
    fn pixel_parity_oracle_enforces_one_over_255_tolerance() {
        let cpu = RgbaFrame::solid(16, 16, [15, 17, 23, 255]);
        let mut gpu_ok = cpu.clone();
        gpu_ok.pixels[0] = 16; // diff of 1/255
        let report_ok = PixelParityOracle::compare(&cpu, &gpu_ok, 1).unwrap();
        assert!(report_ok.passed);
        assert_eq!(report_ok.max_channel_diff, 1);

        let mut gpu_bad = cpu.clone();
        gpu_bad.pixels[0] = 25; // diff of 10/255
        let report_bad = PixelParityOracle::compare(&cpu, &gpu_bad, 1).unwrap();
        assert!(!report_bad.passed);
        assert_eq!(report_bad.differing_pixels, 1);

        let truncated = RgbaFrame {
            width: 16,
            height: 16,
            pixels: vec![0u8; 10],
        };
        assert!(matches!(
            PixelParityOracle::compare(&cpu, &truncated, 1),
            Err(VerifyError::TruncatedFrameBuffer { .. })
        ));
    }

    #[test]
    fn verify_png_artifact_validates_real_captured_screenshot() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/screenshots/hardware-console-demo.png");
        if path.exists() {
            let info = verify_png_artifact(&path, 1280, 800).unwrap();
            assert!(info.width >= 1280);
            assert!(info.height >= 800);
            assert!(info.file_bytes > 10_000);
        }
    }

    #[test]
    fn wcag_contrast_audit_verifies_dark_light_and_rejects_low_contrast() {
        let dark_ratio = audit_theme_contrast(0xE2E8F0, 0x0F172A, 4.5).unwrap();
        assert!(dark_ratio > 13.0, "expected >13:1 for dark theme, got {dark_ratio:.2}");

        let light_ratio = audit_theme_contrast(0x0F172A, 0xFFFFFF, 4.5).unwrap();
        assert!(light_ratio > 17.0, "expected >17:1 for light theme, got {light_ratio:.2}");

        let bw_ratio = wcag_contrast_ratio(0xFFFFFF, 0x000000);
        assert!((bw_ratio - 21.0).abs() < 1e-6);

        let low = audit_theme_contrast(0x94A3B8, 0xCBD5E1, 4.5);
        assert!(low.is_err());
        assert!(low.unwrap_err().contains("WCAG contrast failure"));
    }

    #[test]
    fn window_control_hitbox_and_contrast_pair_audits_catch_gpui_regressions() {
        let ok = audit_window_control_hitboxes(&[
            ("window.close", UiRect { id: "window.close".into(), x: 100, y: 0, width: 28, height: 24 }),
            ("window.minimize", UiRect { id: "window.minimize".into(), x: 40, y: 0, width: 28, height: 24 }),
            ("window.maximize", UiRect { id: "window.maximize".into(), x: 70, y: 0, width: 28, height: 24 }),
        ]);
        assert!(ok.passed);
        let bad = audit_window_control_hitboxes(&[
            ("window.close", UiRect { id: "window.close".into(), x: 100, y: 0, width: 0, height: 24 }),
        ]);
        assert!(!bad.passed);
        assert_eq!(bad.zero_area_controls, vec!["window.close"]);
        assert_eq!(bad.missing_controls.len(), 2);
        assert!(audit_dark_light_contrast_pair(0xE2E8F0, 0x0F172A, 0x0F172A, 0xF8FAFC));
        assert!(!audit_dark_light_contrast_pair(0x222222, 0x111111, 0x0F172A, 0xF8FAFC));
    }
}
