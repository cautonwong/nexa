use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// A physical monitor's usable work-area rectangle in virtual desktop coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayRect {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
}

impl DisplayRect {
    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width as i32)
    }

    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height as i32)
    }

    /// Computes overlapping area in pixels between this display and a window rect.
    pub fn intersection_area(self, win: &WindowPlacement) -> u64 {
        let wx1 = win.x;
        let wy1 = win.y;
        let wx2 = win.x.saturating_add(win.width as i32);
        let wy2 = win.y.saturating_add(win.height as i32);

        let ix1 = self.x.max(wx1);
        let iy1 = self.y.max(wy1);
        let ix2 = self.right().min(wx2);
        let iy2 = self.bottom().min(wy2);

        if ix2 > ix1 && iy2 > iy1 {
            (ix2 - ix1) as u64 * (iy2 - iy1) as u64
        } else {
            0
        }
    }
}

/// Persisted native window geometry & state across sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    pub fullscreen: bool,
}

/// Clamps a restored `WindowPlacement` against the currently connected monitors so unplugged
/// external displays never strand a window off-screen ("ghost window" protection).
pub fn clamp_window_to_displays(
    saved: &WindowPlacement,
    displays: &[DisplayRect],
    min_width: u32,
    min_height: u32,
) -> WindowPlacement {
    let mut out = saved.clone();
    out.width = out.width.max(min_width);
    out.height = out.height.max(min_height);

    if displays.is_empty() {
        return out;
    }

    // Pick the display with maximum visible overlap, falling back to primary (or first) monitor.
    let target = displays
        .iter()
        .max_by_key(|d| d.intersection_area(&out))
        .filter(|d| d.intersection_area(&out) >= 64 * 64)
        .or_else(|| displays.iter().find(|d| d.is_primary))
        .unwrap_or(&displays[0]);

    out.width = out.width.min(target.width).max(min_width.min(target.width));
    out.height = out.height.min(target.height).max(min_height.min(target.height));

    let max_x = target.right().saturating_sub(out.width as i32);
    let max_y = target.bottom().saturating_sub(out.height as i32);

    if target.intersection_area(&out) < 64 * 64 {
        // Window was stranded on an unplugged monitor -> center cleanly on target display.
        out.x = target.x + ((target.width as i32 - out.width as i32) / 2);
        out.y = target.y + ((target.height as i32 - out.height as i32) / 2);
    } else {
        out.x = out.x.clamp(target.x, max_x.max(target.x));
        out.y = out.y.clamp(target.y, max_y.max(target.y));
    }
    out
}

/// Atomically persists window placement JSON via write-to-temp + rename.
pub fn save_window_placement(path: impl AsRef<Path>, placement: &WindowPlacement) -> anyhow::Result<()> {
    let p = path.as_ref();
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(placement)?)?;
    fs::rename(&tmp, p)?;
    Ok(())
}

pub fn load_window_placement(path: impl AsRef<Path>) -> anyhow::Result<WindowPlacement> {
    let raw = fs::read_to_string(path.as_ref())?;
    Ok(serde_json::from_str(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescues_offscreen_window_when_external_4k_monitor_is_unplugged() {
        let laptop = DisplayRect {
            id: 1,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            is_primary: true,
        };
        // Window was previously on a second 4K display to the right (x=2600, oversized 2400x1400)
        let saved = WindowPlacement {
            x: 2600,
            y: 200,
            width: 2400,
            height: 1400,
            maximized: false,
            fullscreen: false,
        };

        let clamped = clamp_window_to_displays(&saved, &[laptop], 800, 600);
        assert_eq!(clamped.width, 1920);
        assert_eq!(clamped.height, 1080);
        assert_eq!(clamped.x, 0);
        assert_eq!(clamped.y, 0);

        // Atomic JSON round-trip
        let file = std::env::temp_dir().join("nexa-window-state-test.json");
        let _ = fs::remove_file(&file);
        save_window_placement(&file, &clamped).unwrap();
        let loaded = load_window_placement(&file).unwrap();
        assert_eq!(loaded, clamped);
        let _ = fs::remove_file(&file);
    }
}
