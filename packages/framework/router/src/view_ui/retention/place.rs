//! Where a screen stands beside others: [`ScreenPlace`].

use std::cell::Cell;

use nativeview_reactive::{LocalSignal, Memo, try_use_context};

use super::SPLIT_BREAKPOINT_PX;
use super::slide::Slide;
use super::style::SlotDisplayMode;

/// Where a screen stands in its outlet, see [`use_screen_place`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenPlace {
    /// On its own, without room for another one.
    #[default]
    Compact,
    /// On its own, with room for another one.
    Alone,
    /// Beside the details that people opened from it.
    Primary,
    /// Beside the screen that people opened it from. Its route is a
    /// [`RoutePresentation::Split`](crate::RoutePresentation::Split).
    Detail,
}

impl ScreenPlace {
    /// Whether another screen stands beside it.
    #[must_use]
    pub const fn is_beside(self) -> bool {
        matches!(self, Self::Primary | Self::Detail)
    }
}

/// The place of the screen around, for what is in it.
#[derive(Clone, Copy)]
pub(super) struct CurrentPlace(Memo<ScreenPlace>);

impl CurrentPlace {
    pub(super) fn new(mode: LocalSignal<SlotDisplayMode>, slide: Slide) -> Self {
        let last = Cell::new(ScreenPlace::Compact);
        Self(Memo::new(move || {
            let place = match mode.get() {
                SlotDisplayMode::SplitPrimary { .. } => ScreenPlace::Primary,
                SlotDisplayMode::SplitDetail { .. } => ScreenPlace::Detail,
                SlotDisplayMode::Active if slide.width() >= SPLIT_BREAKPOINT_PX => ScreenPlace::Alone,
                SlotDisplayMode::Active => ScreenPlace::Compact,
                // While it leaves or waits, nothing in it changes.
                _ => last.get(),
            };
            last.set(place);
            place
        }))
    }
}

/// Where the enclosing screen stands: on its own, or beside another one because of
/// [`RoutePresentation::Split`](crate::RoutePresentation::Split). It changes with the size of the window, so a screen can
/// offer to close it beside a list, and to go back where it covers the list.
///
/// Outside of a router, this is [`ScreenPlace::Compact`].
///
/// ```rust
/// use nativeview_router::prelude::*;
/// use nativeview_view::{Show, Text, View};
///
/// fn close() -> impl View {
///     let place = use_screen_place();
///     Show::new(move || place.get() == ScreenPlace::Detail, || Text("Close"))
/// }
/// # nativeview_reactive::ReactiveRuntime::new().run(|| {
/// assert!(!use_screen_place().get().is_beside());
/// # });
/// # let _ = close;
/// ```
#[must_use]
pub fn use_screen_place() -> Memo<ScreenPlace> {
    try_use_context::<CurrentPlace>().map_or_else(|| Memo::new(ScreenPlace::default), |place| place.0)
}
