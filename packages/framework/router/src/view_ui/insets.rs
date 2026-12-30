//! The safe area of what has something beside it. Only what reaches an edge of the window keeps away from the notch there.

use nativeview_interop::traits::{SafeAreaEdges, SafeAreaInsets, TraitOverrides, use_trait};
use nativeview_view::TraitScope;

/// The edge at the left, or the one at the right.
pub(super) const fn side(is_left: bool) -> SafeAreaEdges {
    if is_left { SafeAreaEdges::LEFT } else { SafeAreaEdges::RIGHT }
}

/// What is left of the safe area where something else has these edges.
pub(super) fn without(taken: SafeAreaEdges) -> TraitOverrides {
    TraitOverrides::new().with::<SafeAreaInsets>(use_trait::<SafeAreaInsets>().consuming(taken))
}

/// `view` beside something that has these edges.
#[track_caller]
pub(super) fn beside<V: nativeview_view::View>(taken: impl Fn() -> SafeAreaEdges + 'static, view: V) -> TraitScope<V> {
    TraitScope::new(move || without(taken()), view)
}
