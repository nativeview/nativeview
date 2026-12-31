//! How wide a collection is, and what follows from that.

use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_reactive::{Memo, Signal};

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
    /// That of the view, and that of its window at the time. 0 as long as it is not known.
    own: Signal<(f32, f32)>,
    window: Memo<f32>,
}

impl Width {
    /// The width of a view that is not on the screen yet. Its `on_resize` calls [`set`](Self::set).
    #[track_caller]
    #[must_use]
    #[expect(clippy::new_without_default, reason = "it is the state of the view that calls this")]
    pub fn new() -> Self {
        let own = Signal::new((0.0, 0.0));
        let window = Memo::new(|| use_trait::<ContainerSize>().width);
        if window.peek() > 0.0 && window.peek() != own.peek().1 {
            own.set_if_changed((0.0, 0.0));
        }
        Self { own, window }
    }

    /// Notes how wide the view is. While it is hidden it has no width, and is as wide as before when it is back.
    pub fn set(self, width: f32) {
        if width.is_finite() && width > 0.0 {
            self.own.set_if_changed((width, self.window.peek()));
        }
    }

    /// How wide the view is, or its window. 0 if nobody knows. The caller runs again when that changes.
    #[must_use]
    pub fn get(self) -> f32 {
        let (own, _) = self.own.get();
        if own > 0.0 { own } else { self.window.get() }
    }

    /// Whether it is known that there is less room than this. The caller runs again when the width changes.
    #[must_use]
    pub fn is_below(self, limit: f32) -> bool {
        let width = self.get();
        width > 0.0 && width < limit
    }
}
