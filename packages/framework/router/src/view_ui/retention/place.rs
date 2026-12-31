//! Where a screen stands beside others: [`ScreenPlace`].

use std::cell::Cell;

use nativeview_interop::traits::SafeAreaEdges;
use nativeview_reactive::{LocalSignal, Memo, ScopeId, provide_context_in_scope, try_use_context};
use nativeview_view::override_traits_in_scope;

use super::SPLIT_BREAKPOINT_PX;
use super::slide::Slide;
use super::style::SlotDisplayMode;
use crate::view_ui::insets::{side, without};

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

    /// The edges of the window that the screen beside it has.
    const fn taken(self, is_rtl: bool) -> SafeAreaEdges {
        match self {
            Self::Primary => side(is_rtl),
            Self::Detail => side(!is_rtl),
            Self::Compact | Self::Alone => SafeAreaEdges::NONE,
        }
    }
}

/// The place of the screen around, for what is in it.
#[derive(Clone, Copy)]
pub(super) struct CurrentPlace(Memo<ScreenPlace>);

impl CurrentPlace {
    /// Tells the screen in `scope` where it stands, and what is left of the safe area there. `parent` is around that scope.
    pub(super) fn provide(parent: ScopeId, scope: ScopeId, mode: LocalSignal<SlotDisplayMode>, slide: Slide) {
        let last = Cell::new(ScreenPlace::Compact);
        let place = Memo::new_in_scope(parent, move || {
            let place = match mode.get() {
                SlotDisplayMode::SplitPrimary { .. } => ScreenPlace::Primary,
                SlotDisplayMode::SplitDetail { .. } => ScreenPlace::Detail,
                SlotDisplayMode::Active | SlotDisplayMode::CardActive { .. }
                    if slide.width() >= SPLIT_BREAKPOINT_PX =>
                {
                    ScreenPlace::Alone
                }
                SlotDisplayMode::Active | SlotDisplayMode::CardActive { .. } => {
                    ScreenPlace::Compact
                }
                // While it leaves or waits, nothing in it changes.
                _ => last.get(),
            };
            last.set(place);
            place
        });
        provide_context_in_scope(scope, Self(place));
        override_traits_in_scope(parent, scope, move || without(place.get().taken(slide.gesture.config.get().rtl)));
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
