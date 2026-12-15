//! Safe-polygon cascading submenu hover state machine for `nativeview-context-menu-web`.
//!
//! Pure-Rust (shared between host unit tests and `wasm32` live popovers), backed by
//! [`nativeview_layout::overlay::point_in_buffered_safe_polygon`].

use nativeview_layout::overlay::{point_in_buffered_safe_polygon, Point, Rect};

const WEB_CORRIDOR_BUFFER_PX: f32 = 2.0;

/// Decision emitted by [`CascadeHoverState`] on row hover or click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CascadeHoverAction {
    /// Keep the currently open cascading submenu alive (pointer is inside safe polygon).
    Hold,
    /// Open (or switch to) the cascading submenu with this ID.
    Open(u32),
    /// Close any open cascading submenu (hovered a non-submenu row outside corridor).
    Close,
    /// No state change.
    None,
}

/// Tracks the open cascading submenu and safe-polygon anchor for desktop Web context menus.
#[derive(Debug, Clone, Copy, Default)]
pub struct CascadeHoverState {
    open_submenu_id: Option<u32>,
    anchor: Option<Point>,
}

impl CascadeHoverState {
    /// Returns the currently open cascading submenu ID, if any.
    #[inline]
    pub const fn open_submenu_id(&self) -> Option<u32> {
        self.open_submenu_id
    }

    /// Clears all cascading submenu state (e.g. on menu close or keyboard preemption).
    #[inline]
    pub fn reset(&mut self) {
        self.open_submenu_id = None;
        self.anchor = None;
    }

    /// Pointer entered the open cascading submenu panel; clears the corridor anchor.
    #[inline]
    pub fn on_enter_submenu_panel(&mut self) {
        self.anchor = None;
    }

    /// Handles hovering a parent-panel row (`hovered_sub_id = Some(id)` for submenu triggers,
    /// `None` for leaf actions) at `cursor` with the currently open submenu's `open_sub_rect`.
    pub fn on_row_hover(
        &mut self,
        hovered_sub_id: Option<u32>,
        cursor: Point,
        open_sub_rect: Option<Rect>,
    ) -> CascadeHoverAction {
        if hovered_sub_id == self.open_submenu_id {
            if self.open_submenu_id.is_some() {
                self.anchor = Some(cursor);
            }
            return CascadeHoverAction::None;
        }

        if let (Some(_open_id), Some(anchor), Some(rect)) =
            (self.open_submenu_id, self.anchor, open_sub_rect)
            && point_in_buffered_safe_polygon(cursor, anchor, rect, WEB_CORRIDOR_BUFFER_PX)
            && dist_to_rect(cursor, rect) <= dist_to_rect(anchor, rect) + WEB_CORRIDOR_BUFFER_PX
        {
            if dist_to_rect(cursor, rect) < dist_to_rect(anchor, rect) {
                self.anchor = Some(cursor);
            }
            return CascadeHoverAction::Hold;
        }

        self.open_submenu_id = hovered_sub_id;
        self.anchor = hovered_sub_id.map(|_| cursor);
        match hovered_sub_id {
            Some(id) => CascadeHoverAction::Open(id),
            None => CascadeHoverAction::Close,
        }
    }

    /// Click priority: immediately switches to or closes the cascading submenu regardless of
    /// whether the pointer is inside an active safe polygon.
    pub fn on_row_click(&mut self, clicked_sub_id: Option<u32>) -> CascadeHoverAction {
        self.open_submenu_id = clicked_sub_id;
        self.anchor = None;
        match clicked_sub_id {
            Some(id) => CascadeHoverAction::Open(id),
            None => CascadeHoverAction::Close,
        }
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
