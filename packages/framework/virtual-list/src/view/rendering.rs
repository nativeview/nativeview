//! What a virtualized view shows when a scroll is faster than its rows: [`RowContent`] and
//! [`ScrollEdge`].

/// What a row shows while its content is not mounted yet.
///
/// An item's content is mounted under its stable [`crate::ItemKey`] (never the raw index): it
/// stays mounted while the item is in the window, also across prepends and inserts, and is
/// unmounted when the item leaves. Presses, selection, and measured sizes always refer to the item
/// that is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowContent {
    /// Nothing: every row is mounted in the frame that scrolls to it, however long that takes. A
    /// wrong row never shows. The default outside the web.
    Exact,
    /// The view's placeholder, when a frame has no time for the row. Without a placeholder
    /// renderer, and with `render_recycled_item`, whose view stays mounted, this is
    /// [`Self::Stale`].
    Placeholder,
    /// The content of the item its place held before, when a frame has no time for the row. The
    /// default on the web, where mounting rows is what a fast scroll waits for.
    Stale,
}

impl RowContent {
    /// Whether a row may be shown before its content is mounted.
    #[inline]
    pub(crate) const fn may_wait(self) -> bool {
        !matches!(self, Self::Exact)
    }
}

impl Default for RowContent {
    fn default() -> Self {
        if nativeview_style::PlatformKind::runtime().is_web() {
            Self::Stale
        } else {
            Self::Exact
        }
    }
}

/// What happens when the scroll position leaves the rows that are placed. Only browsers can get
/// there: they scroll on their own thread, ahead of the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollEdge {
    /// The rows move with the scroll position, and the area past them is empty until the app
    /// places rows there.
    #[default]
    Free,
    /// The rows move with the scroll position up to their last one and then stay in view until the
    /// app places the next ones. The scroll position itself never stops.
    ///
    /// Beside frozen rows or columns, which move with the app's frames, the cells do so too: a row
    /// never appears next to the frozen cells of another one.
    Hold,
}
