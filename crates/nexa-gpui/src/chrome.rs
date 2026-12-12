//! Wayland Client-Side Decorations (CSD), strict GPUI Bootstrap Guard, and
//! Frame-Budget / Retained-Subtree Profiler.
//!
//! Grounded in production GPUI & `gpui-kit` architecture insights:
//! - **Wayland CSD (`WindowChromeSpec`)**: Unlike X11, Wayland mandates client-side window
//!   decorations; without an explicit titlebar, button layout, and resize border hit-tester,
//!   GPUI windows on Wayland cannot be dragged, resized, or closed cleanly.
//! - **Strict Init Order (`BootstrapGuard`)**: Prevents the `gpui-kit` launch-time panic
//!   caused by spawning a window before the global theme singleton and component registry
//!   are mounted into the root context.
//! - **Retained-Subtree Frame Profiler (`FrameBudgetProfiler`)**: Tracks immediate-mode
//!   build/layout/paint latency against 60fps (`16.67ms`) and 120fps (`8.33ms`) budgets and
//!   measures unchanged-subtree cache hit ratio to catch scroll-time CPU regressions.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Target native graphics / display server backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayServer {
    Wayland,
    X11,
    MacOsMetal,
    WindowsDx12,
}

/// Interactive window chrome hit-test classification for pointer events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromeHitRegion {
    ResizeBorder,
    MinimizeButton,
    MaximizeButton,
    CloseButton,
    TitleBarDrag,
    ClientArea,
}

/// Cross-platform window chrome specification with automatic Wayland CSD support.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowChromeSpec {
    pub display_server: DisplayServer,
    pub client_side_decorations: bool,
    pub titlebar_height_px: f32,
    pub resize_border_px: f32,
    pub control_button_width_px: f32,
}

impl WindowChromeSpec {
    /// Builds a platform-appropriate chrome spec (Wayland automatically enables CSD).
    pub fn for_display_server(display_server: DisplayServer) -> Self {
        let csd = matches!(display_server, DisplayServer::Wayland);
        Self {
            display_server,
            client_side_decorations: csd,
            titlebar_height_px: if csd { 36.0 } else { 0.0 },
            resize_border_px: if csd { 6.0 } else { 0.0 },
            control_button_width_px: if csd { 36.0 } else { 0.0 },
        }
    }

    /// Classifies a window-local pointer coordinate `(x, y)` for CSD dragging,
    /// window control buttons (minimize/maximize/close on top-right), and edge resizing.
    pub fn hit_test(&self, x: f32, y: f32, win_width: f32, win_height: f32) -> ChromeHitRegion {
        if !self.client_side_decorations {
            return ChromeHitRegion::ClientArea;
        }
        let b = self.resize_border_px;
        if x < b || y < b || x >= (win_width - b) || y >= (win_height - b) {
            return ChromeHitRegion::ResizeBorder;
        }
        if y < self.titlebar_height_px {
            let bw = self.control_button_width_px;
            let right_edge = win_width - b;
            if x >= right_edge - bw {
                return ChromeHitRegion::CloseButton;
            }
            if x >= right_edge - 2.0 * bw {
                return ChromeHitRegion::MaximizeButton;
            }
            if x >= right_edge - 3.0 * bw {
                return ChromeHitRegion::MinimizeButton;
            }
            return ChromeHitRegion::TitleBarDrag;
        }
        ChromeHitRegion::ClientArea
    }
}

/// Errors raised when GPUI bootstrap invariants are violated.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum BootstrapError {
    #[error("global ThemeRegistry must be initialized in root context before spawning a window")]
    ThemeNotInitialized,
    #[error("component registry must be initialized in root context before spawning a window")]
    ComponentRegistryNotInitialized,
}

/// Enforces `gpui-kit`'s mandatory root-context initialization sequence before window spawn.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BootstrapGuard {
    theme_initialized: bool,
    component_registry_initialized: bool,
    spawned_windows: usize,
}

impl BootstrapGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mark_theme_initialized(&mut self) {
        self.theme_initialized = true;
    }

    pub fn mark_component_registry_initialized(&mut self) {
        self.component_registry_initialized = true;
    }

    /// Validates that theme and component registry are mounted before allowing a window spawn.
    pub fn begin_window_spawn(&mut self) -> Result<usize, BootstrapError> {
        if !self.theme_initialized {
            return Err(BootstrapError::ThemeNotInitialized);
        }
        if !self.component_registry_initialized {
            return Err(BootstrapError::ComponentRegistryNotInitialized);
        }
        self.spawned_windows += 1;
        Ok(self.spawned_windows)
    }
}

/// Single rendered frame timing and retained-subtree reuse metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameSample {
    pub build_us: u64,
    pub layout_us: u64,
    pub paint_us: u64,
    pub total_subtrees: u32,
    pub cached_subtrees: u32,
}

impl FrameSample {
    pub fn total_us(&self) -> u64 {
        self.build_us
            .saturating_add(self.layout_us)
            .saturating_add(self.paint_us)
    }
}

/// Aggregated frame-budget and retained-subtree diagnostic report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameBudgetReport {
    pub sample_count: usize,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub meets_60fps_budget: bool,
    pub meets_120fps_budget: bool,
    pub retained_cache_hit_rate: f64,
    /// True when immediate-mode UI rebuilds re-render >30% of subtrees per frame,
    /// warning of unnecessary scroll-time CPU overhead.
    pub scroll_rebuild_warning: bool,
}

/// Rolling frame-budget profiler for GPUI desktop surfaces.
#[derive(Debug, Clone)]
pub struct FrameBudgetProfiler {
    capacity: usize,
    samples: Vec<FrameSample>,
}

impl FrameBudgetProfiler {
    pub const BUDGET_60FPS_US: u64 = 16_667;
    pub const BUDGET_120FPS_US: u64 = 8_333;

    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            samples: Vec::new(),
        }
    }

    pub fn record(&mut self, sample: FrameSample) {
        if self.samples.len() >= self.capacity {
            self.samples.remove(0);
        }
        self.samples.push(sample);
    }

    pub fn report(&self) -> FrameBudgetReport {
        if self.samples.is_empty() {
            return FrameBudgetReport {
                sample_count: 0,
                p50_us: 0,
                p95_us: 0,
                p99_us: 0,
                meets_60fps_budget: true,
                meets_120fps_budget: true,
                retained_cache_hit_rate: 1.0,
                scroll_rebuild_warning: false,
            };
        }

        let mut totals: Vec<u64> = self.samples.iter().map(FrameSample::total_us).collect();
        totals.sort_unstable();

        let pct = |p: usize| -> u64 {
            let idx = ((totals.len() - 1) * p) / 100;
            totals[idx]
        };
        let p50 = pct(50);
        let p95 = pct(95);
        let p99 = pct(99);

        let sum_total: u64 = self.samples.iter().map(|s| s.total_subtrees as u64).sum();
        let sum_cached: u64 = self
            .samples
            .iter()
            .map(|s| s.cached_subtrees.min(s.total_subtrees) as u64)
            .sum();
        let hit_rate = if sum_total == 0 {
            1.0
        } else {
            sum_cached as f64 / sum_total as f64
        };

        FrameBudgetReport {
            sample_count: self.samples.len(),
            p50_us: p50,
            p95_us: p95,
            p99_us: p99,
            meets_60fps_budget: p95 <= Self::BUDGET_60FPS_US,
            meets_120fps_budget: p95 <= Self::BUDGET_120FPS_US,
            retained_cache_hit_rate: hit_rate,
            scroll_rebuild_warning: hit_rate < 0.70,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_csd_classifies_resize_buttons_drag_and_client_regions() {
        let spec = WindowChromeSpec::for_display_server(DisplayServer::Wayland);
        assert!(spec.client_side_decorations);

        let (w, h) = (1280.0, 800.0);
        assert_eq!(spec.hit_test(2.0, 200.0, w, h), ChromeHitRegion::ResizeBorder);
        assert_eq!(spec.hit_test(1276.0, 20.0, w, h), ChromeHitRegion::ResizeBorder);
        assert_eq!(spec.hit_test(1250.0, 18.0, w, h), ChromeHitRegion::CloseButton);
        assert_eq!(spec.hit_test(1215.0, 18.0, w, h), ChromeHitRegion::MaximizeButton);
        assert_eq!(spec.hit_test(1180.0, 18.0, w, h), ChromeHitRegion::MinimizeButton);
        assert_eq!(spec.hit_test(400.0, 18.0, w, h), ChromeHitRegion::TitleBarDrag);
        assert_eq!(spec.hit_test(400.0, 200.0, w, h), ChromeHitRegion::ClientArea);

        // macOS Metal uses native decorations -> entire interior is ClientArea.
        let mac = WindowChromeSpec::for_display_server(DisplayServer::MacOsMetal);
        assert!(!mac.client_side_decorations);
        assert_eq!(mac.hit_test(1250.0, 18.0, w, h), ChromeHitRegion::ClientArea);
    }

    #[test]
    fn bootstrap_guard_enforces_theme_and_registry_before_window_spawn() {
        let mut guard = BootstrapGuard::new();
        assert_eq!(
            guard.begin_window_spawn(),
            Err(BootstrapError::ThemeNotInitialized)
        );
        guard.mark_theme_initialized();
        assert_eq!(
            guard.begin_window_spawn(),
            Err(BootstrapError::ComponentRegistryNotInitialized)
        );
        guard.mark_component_registry_initialized();
        assert_eq!(guard.begin_window_spawn(), Ok(1));
    }

    #[test]
    fn frame_profiler_detects_120fps_budget_and_low_retained_subtree_cache_ratio() {
        let mut prof = FrameBudgetProfiler::new(64);
        for _ in 0..20 {
            prof.record(FrameSample {
                build_us: 2_500,
                layout_us: 1_800,
                paint_us: 1_200,
                total_subtrees: 100,
                cached_subtrees: 40, // 40% cache hit -> triggers scroll rebuild warning
            });
        }
        let r = prof.report();
        assert_eq!(r.p95_us, 5_500);
        assert!(r.meets_120fps_budget);
        assert!(r.meets_60fps_budget);
        assert!(r.scroll_rebuild_warning);
        assert!((r.retained_cache_hit_rate - 0.40).abs() < 1e-6);
    }
}
