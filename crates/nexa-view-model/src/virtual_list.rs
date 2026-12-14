//! High-performance fixed-height O(1) and variable-height O(log N) virtualized list engine.
//!
//! Inspired by `opencode-rune`'s virtualized code/diff/list scrolling: renders only the
//! visible viewport slice plus a small overscan margin, keeping layout and memory O(viewport)
//! even for 100,000+ rows (mailboxes, logs, diffs, or telemetry streams).

use serde::{Deserialize, Serialize};

/// Computed viewport slice returned by [`VirtualList::visible_range`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VirtualViewport {
    /// Inclusive first row index to render.
    pub start_index: usize,
    /// Exclusive last row index to render (`start_index..end_index`).
    pub end_index: usize,
    /// Total item count in the backing list.
    pub total_items: usize,
    /// Total scrollable content height in logical pixels.
    pub total_height_px: f32,
    /// Spacer height above `start_index` in logical pixels.
    pub top_spacer_px: f32,
    /// Spacer height below `end_index` in logical pixels.
    pub bottom_spacer_px: f32,
}

impl VirtualViewport {
    pub fn rendered_count(&self) -> usize {
        self.end_index.saturating_sub(self.start_index)
    }

    pub fn is_empty(&self) -> bool {
        self.start_index >= self.end_index
    }
}

#[derive(Debug, Clone)]
enum SizingMode {
    Fixed {
        total_items: usize,
        row_height_px: f32,
    },
    /// Prefix sums of row heights: `prefix[0] = 0.0`, `prefix[i + 1] = prefix[i] + height[i]`.
    Variable {
        prefix_px: Vec<f32>,
    },
}

/// Framework-independent virtualized list viewport calculator.
#[derive(Debug, Clone)]
pub struct VirtualList {
    mode: SizingMode,
    overscan: usize,
}

impl VirtualList {
    /// Creates an O(1) fixed-row-height virtual list.
    pub fn fixed(total_items: usize, row_height_px: f32, overscan: usize) -> Self {
        let clamped_height = if row_height_px.is_finite() && row_height_px > 0.0 {
            row_height_px
        } else {
            1.0
        };
        Self {
            mode: SizingMode::Fixed {
                total_items,
                row_height_px: clamped_height,
            },
            overscan,
        }
    }

    /// Creates an O(log N) variable-row-height virtual list using prefix sums.
    pub fn variable(row_heights_px: &[f32], overscan: usize) -> Self {
        let mut prefix_px = Vec::with_capacity(row_heights_px.len() + 1);
        prefix_px.push(0.0);
        let mut acc = 0.0_f32;
        for &h in row_heights_px {
            let safe_h = if h.is_finite() && h > 0.0 { h } else { 1.0 };
            acc += safe_h;
            prefix_px.push(acc);
        }
        Self {
            mode: SizingMode::Variable { prefix_px },
            overscan,
        }
    }

    pub fn len(&self) -> usize {
        match &self.mode {
            SizingMode::Fixed { total_items, .. } => *total_items,
            SizingMode::Variable { prefix_px } => prefix_px.len().saturating_sub(1),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn overscan(&self) -> usize {
        self.overscan
    }

    pub fn total_height_px(&self) -> f32 {
        match &self.mode {
            SizingMode::Fixed {
                total_items,
                row_height_px,
            } => (*total_items as f32) * *row_height_px,
            SizingMode::Variable { prefix_px } => *prefix_px.last().unwrap_or(&0.0),
        }
    }

    /// Top Y offset of `index` in logical pixels.
    pub fn row_offset_px(&self, index: usize) -> Option<f32> {
        if index >= self.len() {
            return None;
        }
        match &self.mode {
            SizingMode::Fixed { row_height_px, .. } => Some((index as f32) * *row_height_px),
            SizingMode::Variable { prefix_px } => prefix_px.get(index).copied(),
        }
    }

    /// Height of `index` in logical pixels.
    pub fn row_height_px(&self, index: usize) -> Option<f32> {
        if index >= self.len() {
            return None;
        }
        match &self.mode {
            SizingMode::Fixed { row_height_px, .. } => Some(*row_height_px),
            SizingMode::Variable { prefix_px } => {
                let start = *prefix_px.get(index)?;
                let end = *prefix_px.get(index + 1)?;
                Some((end - start).max(0.0))
            }
        }
    }

    /// Clamps a proposed scroll offset into `[0, max(0, total_height - viewport_height)]`.
    pub fn clamp_scroll(&self, scroll_offset_px: f32, viewport_height_px: f32) -> f32 {
        let vh = if viewport_height_px.is_finite() && viewport_height_px > 0.0 {
            viewport_height_px
        } else {
            0.0
        };
        let max_scroll = (self.total_height_px() - vh).max(0.0);
        if !scroll_offset_px.is_finite() {
            return 0.0;
        }
        scroll_offset_px.clamp(0.0, max_scroll)
    }

    /// Computes the visible `[start_index..end_index)` window plus top/bottom spacers.
    pub fn visible_range(&self, scroll_offset_px: f32, viewport_height_px: f32) -> VirtualViewport {
        let total_items = self.len();
        let total_height_px = self.total_height_px();
        if total_items == 0 || !viewport_height_px.is_finite() || viewport_height_px <= 0.0 {
            return VirtualViewport {
                start_index: 0,
                end_index: 0,
                total_items,
                total_height_px,
                top_spacer_px: 0.0,
                bottom_spacer_px: total_height_px,
            };
        }

        let scroll = self.clamp_scroll(scroll_offset_px, viewport_height_px);
        let bottom_edge = scroll + viewport_height_px;

        let (raw_start, raw_end) = match &self.mode {
            SizingMode::Fixed { row_height_px, .. } => {
                let first = (scroll / *row_height_px).floor().max(0.0) as usize;
                let last = (bottom_edge / *row_height_px).ceil().max(0.0) as usize;
                (first.min(total_items), last.min(total_items))
            }
            SizingMode::Variable { prefix_px } => {
                // First row whose bottom edge > scroll.
                let first = prefix_px.partition_point(|&y| y <= scroll).saturating_sub(1);
                // First row whose top edge >= bottom_edge.
                let last = prefix_px.partition_point(|&y| y < bottom_edge);
                (first.min(total_items), last.min(total_items))
            }
        };

        let start_index = raw_start.saturating_sub(self.overscan);
        let end_index = raw_end.saturating_add(self.overscan).min(total_items);

        let top_spacer_px = if start_index < total_items {
            self.row_offset_px(start_index).unwrap_or(0.0)
        } else {
            total_height_px
        };
        let end_offset_px = if end_index < total_items {
            self.row_offset_px(end_index).unwrap_or(total_height_px)
        } else {
            total_height_px
        };
        let bottom_spacer_px = (total_height_px - end_offset_px).max(0.0);

        VirtualViewport {
            start_index,
            end_index,
            total_items,
            total_height_px,
            top_spacer_px,
            bottom_spacer_px,
        }
    }

    /// Minimal scroll offset adjustment to ensure `index` is fully visible inside the viewport.
    pub fn scroll_offset_to_reveal(
        &self,
        index: usize,
        current_scroll_px: f32,
        viewport_height_px: f32,
    ) -> f32 {
        let Some(top) = self.row_offset_px(index) else {
            return self.clamp_scroll(current_scroll_px, viewport_height_px);
        };
        let height = self.row_height_px(index).unwrap_or(0.0);
        let bottom = top + height;
        let scroll = self.clamp_scroll(current_scroll_px, viewport_height_px);
        if top < scroll {
            self.clamp_scroll(top, viewport_height_px)
        } else if bottom > scroll + viewport_height_px {
            self.clamp_scroll(bottom - viewport_height_px, viewport_height_px)
        } else {
            scroll
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_virtual_list_windows_100k_rows_in_o1() {
        let list = VirtualList::fixed(100_000, 48.0, 4);
        assert_eq!(list.len(), 100_000);
        assert_eq!(list.total_height_px(), 4_800_000.0);

        // Scroll to row 50,000 (offset = 2,400,000 px), viewport = 480 px (10 rows).
        let vp = list.visible_range(2_400_000.0, 480.0);
        assert_eq!(vp.start_index, 49_996);
        assert_eq!(vp.end_index, 50_014);
        assert_eq!(vp.rendered_count(), 18);
        assert_eq!(vp.top_spacer_px, 49_996.0 * 48.0);
        assert_eq!(vp.bottom_spacer_px, (100_000 - 50_014) as f32 * 48.0);
    }

    #[test]
    fn variable_virtual_list_binary_searches_prefix_sums() {
        let heights = vec![40.0, 80.0, 120.0, 60.0, 100.0, 50.0];
        let list = VirtualList::variable(&heights, 1);
        assert_eq!(list.total_height_px(), 450.0);
        assert_eq!(list.row_offset_px(2), Some(120.0));
        assert_eq!(list.row_height_px(2), Some(120.0));

        // Viewport [130, 290] intersects row 2 (120..240) and row 3 (240..300); overscan=1 -> 1..5.
        let vp = list.visible_range(130.0, 160.0);
        assert_eq!(vp.start_index, 1);
        assert_eq!(vp.end_index, 5);
        assert_eq!(vp.top_spacer_px, 40.0);
        assert_eq!(vp.bottom_spacer_px, 50.0);
    }

    #[test]
    fn scroll_offset_to_reveal_keeps_visible_row_stable_and_scrolls_offscreen() {
        let list = VirtualList::fixed(50, 40.0, 2);
        // Viewport 200px (5 rows), currently at scroll=0 -> rows 0..5 visible.
        assert_eq!(list.scroll_offset_to_reveal(2, 0.0, 200.0), 0.0);
        // Row 10 occupies 400..440 -> scroll to 240.
        assert_eq!(list.scroll_offset_to_reveal(10, 0.0, 200.0), 240.0);
        // From scroll=400, reveal row 3 (120..160) -> scroll up to 120.
        assert_eq!(list.scroll_offset_to_reveal(3, 400.0, 200.0), 120.0);
    }

    #[test]
    fn empty_virtual_list_returns_empty_viewport() {
        let list = VirtualList::fixed(0, 48.0, 3);
        let vp = list.visible_range(100.0, 500.0);
        assert!(vp.is_empty());
        assert_eq!(vp.rendered_count(), 0);
        assert_eq!(vp.total_height_px, 0.0);
    }
}
