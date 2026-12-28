//! Side-by-side cascading submenu panel for `nativeview-context-menu-skia`.

use nativeview_context_menu::{MenuElementSize, MenuNode, flatten_menu_level_sized};
use nativeview_layout::overlay::Rect;

use crate::layout::{PanelMetrics, SkiaMenuRow, hit_row, layout_rows};

/// Side-by-side laid-out cascading submenu panel painted beside the parent popup on desktop.
#[derive(Debug, Clone)]
pub struct CascadePanel {
    /// Identifier of the submenu displayed in this panel.
    pub submenu_id: u32,
    /// Viewport-clamped panel origin X in logical px (auto-flipped left when near right edge).
    pub origin_x: f32,
    /// Viewport-clamped panel origin Y in logical px.
    pub origin_y: f32,
    /// Panel width in logical px.
    pub width: f32,
    /// Panel height in logical px.
    pub height: f32,
    /// Laid-out rows of the submenu.
    pub rows: Vec<SkiaMenuRow>,
    /// Currently hovered/focused row index in `rows`.
    pub active_row: Option<usize>,
}

impl CascadePanel {
    /// Builds a cascading submenu panel for `submenu_id` aligned to `trigger_y` beside
    /// `(parent_x, parent_w)` and clamped inside `(view_w, view_h)`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        submenu_id: u32,
        children: &[MenuNode],
        element_size: MenuElementSize,
        parent_x: f32,
        parent_w: f32,
        trigger_y: f32,
        view_w: f32,
        view_h: f32,
        metrics: PanelMetrics,
    ) -> Self {
        let item_h = metrics.item_height();
        let mut kinds = Vec::new();
        flatten_menu_level_sized(children, element_size, &mut kinds);
        let laid = layout_rows(kinds, view_w, metrics);
        let rows = laid.rows;
        let width = laid.width;
        let height = (laid.bottom + metrics.padding_y()).max(item_h);

        let margin = 8.0;
        let right_x = parent_x + parent_w - 2.0;
        let left_x = parent_x - width + 2.0;
        let origin_x = if metrics.is_rtl {
            if left_x >= margin {
                left_x
            } else {
                right_x.min((view_w - width - margin).max(margin))
            }
        } else if right_x + width + margin <= view_w {
            right_x
        } else {
            left_x.max(margin)
        };
        let origin_y = trigger_y
            .clamp(margin, (view_h - height - margin).max(margin));

        Self {
            submenu_id,
            origin_x,
            origin_y,
            width,
            height,
            rows,
            active_row: None,
        }
    }

    /// Bounding rectangle in surface logical coordinates.
    #[inline]
    pub const fn rect(&self) -> Rect {
        Rect::new(self.origin_x, self.origin_y, self.width, self.height)
    }

    /// Hit-tests `(x, y)` in surface logical px against this panel's rows.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        hit_row(&self.rows, self.rect(), x, y)
    }
}
