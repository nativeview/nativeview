//! Records as cards, below each other in the stages of a board, or next to each other in a gallery: what people hold in
//! their hand, and the menu that every card has.

pub(super) mod drag;
pub(super) mod hand;
pub(super) mod menu;

use nativeview_abi::ColorRgba;
use nativeview_reactive::Memo;

pub(super) use self::drag::Drag;
pub(super) use self::menu::Menus;
use super::gallery::Columns;

/// What makes the records of a list cards.
#[derive(Clone, Copy)]
pub(super) struct Cards {
    pub(super) drag: Drag,
    pub(super) menus: Menus,
    /// The surface that they lie on.
    pub(super) ground: Memo<ColorRgba>,
    /// They stand next to each other, and not only below each other.
    pub(super) columns: Option<Columns>,
    /// Room at the left and at the right of the lines, where the scrollbar has its place.
    pub(super) gutter: Memo<(f32, f32)>,
}

impl Cards {
    /// Whether something else has the keys: a menu, or a drag that has to end first.
    pub(super) fn is_busy(self) -> bool {
        self.menus.is_open() || self.drag.coord.is_dragging()
    }
}
