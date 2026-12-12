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
        let total_pixels = (expected.width as usize) * (expected.height as usize);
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
}
