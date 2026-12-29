//! Headless, unstyled [`VirtualGrid`] reactive view component backed by [`crate::GridLayout`].

use crate::view::controller::VirtualListController;
use crate::view::multi_column::{MultiColumnKind, define_multi_column_component};

/// `Copy` reactive controller handle for [`VirtualGrid`].
///
/// Reuses [`VirtualListController`] directly (construct via [`VirtualListController::for_grid`] or
/// [`VirtualListController::with_layout`] with a [`crate::GridLayout`]).
pub type VirtualGridController = VirtualListController;

define_multi_column_component! {
    /// Headless multi-column virtualized grid component backed by [`crate::GridLayout`].
    ///
    /// Supports fixed and responsive [`crate::GridColumns::AutoFit`] columns, per-item `col_span`,
    /// variable auto-measured row heights via `.on_resize(...)`, vertical and horizontal axes,
    /// LTR/RTL direction, lazy loading placeholders, optional WAI-ARIA semantics, and 2D keyboard
    /// navigation.
    pub fn VirtualGrid,
    controller_ty = VirtualGridController,
    default_estimate = 120.0f32,
    kind = MultiColumnKind::Grid,
    extra_props = {}
}
