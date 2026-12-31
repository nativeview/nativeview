//! How wide a collection is, and what follows from that.

use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_reactive::{Signal, create_effect, untrack};

/// Below this width in logical pixels, a collection is a list unless its view says something else, and a board shows one
/// stage at a time.
pub const LIST_BELOW: f32 = 560.0;

/// The width of a view in logical pixels.
///
/// It is that of the window as long as the view has none of its own. Few views have less room than their window, so a
/// phone builds at once what it shows. When people come back to a page, its views begin with the width that they had,
/// unless the window has got another one meanwhile.
#[derive(Clone, Copy)]
pub struct Width {
    /// That of the view and that of its window. 0 as long as it is not known.
    known: Signal<(f32, f32)>,
}

impl Width {
    /// The width of a view that is not on the screen yet. Its `on_resize` calls [`set`](Self::set).
    #[track_caller]
    #[must_use]
    #[expect(clippy::new_without_default, reason = "it is the state of the view that calls this")]
    pub fn new() -> Self {
        let known = Signal::new((0.0, 0.0));
        let window = || Some(use_trait::<ContainerSize>().width).filter(|width| *width > 0.0);
        if let Some(window) = untrack(window).filter(|window| *window != known.peek().1) {
            known.set((0.0, window));
        }
        create_effect(move || {
            if let Some(window) = window() {
                known.set_if_changed((known.peek().0, window));
            }
        });
        Self { known }
    }

    /// Notes how wide the view is. While it is hidden it has no width, and is as wide as before when it is back.
    pub fn set(self, width: f32) {
        if width > 0.0 {
            self.known.set_if_changed((width, self.known.peek().1));
        }
    }

    /// How wide the view is, or its window. 0 if nobody knows. The caller runs again when that changes.
    #[must_use]
    pub fn get(self) -> f32 {
        let (own, window) = self.known.get();
        if own > 0.0 { own } else { window }
    }

    /// Whether it is known that there is less room than this. The caller runs again when the width changes.
    #[must_use]
    pub fn is_below(self, limit: f32) -> bool {
        let width = self.get();
        width > 0.0 && width < limit
    }
}
