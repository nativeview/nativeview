//! What [`ScrollMemory`](nativeview_view::ScrollMemory) asks a list when people come back to it.

use nativeview_view::ScrollPlace;

use crate::anchor::{AnchorSnapshot, RevealPhase, UserScrollState};
use crate::layout::Axis;

use super::{SliverController, VirtualGrid2DController, VirtualListController};

type Offsets = ((f64, f64), (f64, f64));

/// An offset and how far it can go, for a list along `axis`.
fn along(axis: Axis, offset: f64, limit: f64) -> Offsets {
    match axis {
        Axis::Vertical => ((0.0, offset), (0.0, limit)),
        Axis::Horizontal => ((offset, 0.0), (limit, 0.0)),
    }
}

/// The part of an offset along `axis`.
fn part(axis: Axis, x: f64, y: f64) -> f64 {
    match axis {
        Axis::Vertical => y,
        Axis::Horizontal => x,
    }
}

/// A list that goes back to the item that people saw there.
pub(super) struct ListPlace {
    pub list: VirtualListController,
    pub axis: Axis,
    pub seen: Option<AnchorSnapshot>,
}

impl ScrollPlace for ListPlace {
    fn read(&self) -> Option<Offsets> {
        let list = self.list;
        let (offset, room) = (list.scroll_offset().get(), f64::from(list.viewport_main().get()));
        let is_there = room > 0.0 && list.item_count().get() > 0;
        let limit = (list.total_extent().get() - room).max(0.0);
        (is_there && list.reveal_phase().get() == RevealPhase::Revealed).then(|| along(self.axis, offset, limit))
    }

    fn seek(&self, x: f64, y: f64) {
        self.list.scroll_to_offset(part(self.axis, x, y));
    }

    fn is_back(&self) -> bool {
        self.seen.is_some_and(|seen| self.list.has_item(seen))
    }

    fn is_scrolled(&self) -> bool {
        self.list.user_scroll_state() != UserScrollState::Idle
    }
}

impl ScrollPlace for VirtualGrid2DController {
    fn read(&self) -> Option<Offsets> {
        let (width, height) = (f64::from(self.viewport_width().get()), f64::from(self.viewport_height().get()));
        let limit = (self.total_width().get() - width, self.total_height().get() - height);
        let is_there = width > 0.0 && height > 0.0 && self.row_count().get() > 0 && self.col_count().get() > 0;
        is_there.then_some(((self.scroll_x().get(), self.scroll_y().get()), limit))
    }

    fn seek(&self, x: f64, y: f64) {
        self.scroll_to_offset(x, y);
    }

    fn is_scrolled(&self) -> bool {
        self.user_scroll_state() != UserScrollState::Idle
    }
}

/// Lists and other parts below each other.
pub(super) struct SliverPlace {
    pub list: SliverController,
    pub axis: Axis,
}

impl ScrollPlace for SliverPlace {
    fn read(&self) -> Option<Offsets> {
        let (offset, total) = (self.list.scroll_offset().get(), self.list.total_extent().get());
        let room = f64::from(self.list.viewport_main().get());
        (room > 0.0 && total > 0.0).then(|| along(self.axis, offset, (total - room).max(0.0)))
    }

    fn seek(&self, x: f64, y: f64) {
        self.list.scroll_to_offset(part(self.axis, x, y));
    }

    fn is_loading(&self) -> bool {
        self.list.has_empty_list()
    }

    fn is_scrolled(&self) -> bool {
        self.list.user_scroll_state() != UserScrollState::Idle
    }
}
