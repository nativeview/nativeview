//! How wide a collection is, and what follows from that.

use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_reactive::Signal;

/// Below this width in logical pixels, a collection is a list unless its view says something else, and a board shows one
/// stage at a time.
pub const LIST_BELOW: f32 = 560.0;

/// The width of a view in logical pixels.
///
/// It is that of the window as long as the view has none of its own. Few views have less room than their window, so a
/// phone builds at once what it shows. When people come back to a page, its views begin with the width that they had.
#[derive(Clone, Copy)]
pub struct Width(Signal<f32>);

impl Width {
    /// The width of a view that is not on the screen yet. Its `on_resize` calls [`set`](Self::set).
    #[track_caller]
    #[must_use]
    #[expect(clippy::new_without_default, reason = "it is the state of the view that calls this")]
    pub fn new() -> Self {
        Self(Signal::new(0.0))
    }

    /// Notes how wide the view is.
    pub fn set(self, width: f32) {
        self.0.set_if_changed(width);
    }

    /// How wide the view is, or its window. 0 if nobody knows. The caller runs again when that changes.
    #[must_use]
    pub fn get(self) -> f32 {
        let own = self.0.get();
        if own > 0.0 { own } else { use_trait::<ContainerSize>().width }
    }

    /// Whether it is known that there is less room than this. The caller runs again when the width changes.
    #[must_use]
    pub fn is_below(self, limit: f32) -> bool {
        let width = self.get();
        width > 0.0 && width < limit
    }
}
