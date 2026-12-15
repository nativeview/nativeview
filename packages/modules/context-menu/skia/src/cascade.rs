//! Side-by-side cascading submenu panel and safe-polygon hover corridor for
//! `nativeview-context-menu-skia`.

use nativeview_context_menu::policy::{
    menu_item_height, menu_max_width, menu_min_width, menu_padding_x, menu_padding_y,
    menu_separator_height,
};
use nativeview_layout::overlay::{point_in_buffered_safe_polygon, Point, Rect};

use crate::layout::{flatten_skia_level, SkiaMenuItem, SkiaMenuRow};

const CORRIDOR_BUFFER_PX: f32 = 2.0;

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
    pub fn build(
        submenu_id: u32,
        children: &[SkiaMenuItem],
        parent_x: f32,
        parent_w: f32,
        trigger_y: f32,
        view_w: f32,
        view_h: f32,
    ) -> Self {
        let mut rows = Vec::new();
        let mut y = menu_padding_y();
        let item_h = menu_item_height();
        let sep_h = menu_separator_height();
        let mut max_chars = 14usize;
        flatten_skia_level(children, &mut rows, &mut y, item_h, sep_h, &mut max_chars);
        y += menu_padding_y();

        let width = ((max_chars as f32) * 8.2 + menu_padding_x() * 2.0 + 36.0)
            .clamp(menu_min_width(), menu_max_width());
        let height = y.max(item_h);

        let margin = 8.0;
        let right_x = parent_x + parent_w - 2.0;
        let origin_x = if right_x + width + margin <= view_w {
            right_x
        } else {
            (parent_x - width + 2.0).max(margin)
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
        if x < self.origin_x
            || x > self.origin_x + self.width
            || y < self.origin_y
            || y > self.origin_y + self.height
        {
            return None;
        }
        let ly = y - self.origin_y;
        self.rows
            .iter()
            .position(|r| ly >= r.y && ly < r.y + r.height)
    }

    /// Returns `true` when moving from `anchor` to `cursor` stays inside this panel's buffered
    /// safe-polygon hover corridor (allowing diagonal travel across sibling rows).
    #[inline]
    pub fn holds_pointer(&self, cursor: Point, anchor: Point) -> bool {
        let r = self.rect();
        if !point_in_buffered_safe_polygon(cursor, anchor, r, CORRIDOR_BUFFER_PX) {
            return false;
        }
        // Directional intent: must not be moving meaningfully away from the panel.
        dist_to_rect(cursor, r) <= dist_to_rect(anchor, r) + CORRIDOR_BUFFER_PX
    }
}

#[inline]
fn dist_to_rect(p: Point, r: Rect) -> f32 {
    let dx = if p.x < r.x {
        r.x - p.x
    } else if p.x > r.right() {
        p.x - r.right()
    } else {
        0.0
    };
    let dy = if p.y < r.y {
        r.y - p.y
    } else if p.y > r.bottom() {
        p.y - r.bottom()
    } else {
        0.0
    };
    (dx * dx + dy * dy).sqrt()
}
