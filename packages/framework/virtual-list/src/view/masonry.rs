//! Headless, unstyled [`VirtualMasonry`] reactive waterfall view component backed by
//! [`crate::MasonryLayout`].

use crate::layout::MasonryPlacement;
use crate::view::controller::VirtualListController;
use crate::view::multi_column::{MultiColumnKind, define_multi_column_component};

/// `Copy` reactive controller handle for [`VirtualMasonry`].
///
/// Reuses [`VirtualListController`] directly (construct via [`VirtualListController::for_masonry`]
/// or [`VirtualListController::with_layout`] with a [`crate::MasonryLayout`]).
pub type VirtualMasonryController = VirtualListController;

define_multi_column_component! {
    /// Headless waterfall/masonry virtualized feed component backed by [`crate::MasonryLayout`].
    ///
    /// Uses [`crate::PositioningMode::PositionedCanvas`] with shortest-column or sequential
    /// placement, multi-column spans, dynamic item height measurement via `.on_resize(...)`,
    /// bounded chunked dirty recomputation for large feeds, lazy placeholders, and 2D spatial
    /// keyboard navigation.
    pub fn VirtualMasonry,
    controller_ty = VirtualMasonryController,
    default_estimate = 160.0f32,
    kind = MultiColumnKind::Masonry {
        placement,
        recompute_chunk_size,
    },
    extra_props = {
        /// Column placement algorithm (`ShortestColumn` default or `Sequential`).
        #[prop(default)]
        placement: MasonryPlacement,
        /// Maximum items recomputed per dirty-flush chunk (`2048` default, `0` = unbounded).
        #[prop(default = 2048usize)]
        recompute_chunk_size: usize,
    }
}
