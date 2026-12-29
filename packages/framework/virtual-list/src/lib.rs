//! Pure sans-IO virtualization engine and optional headless reactive view components for Native View Engine.
//!
//! All core modules are `wasm32`-clean, deterministic, and designed for zero heap allocations on
//! steady-state scroll, measurement, anchoring, recycling, and sticky-header paths.
//!
//! ## Capabilities
//!
//! - **Sub-pixel fixed-point geometry (`px`)**: [`Px16`] and [`Px16Sum`] represent lengths in 1/16
//!   logical pixels (0.0625 px resolution) without cumulative floating-point drift.
//! - **Dual-accumulator Fenwick sizing (`fenwick`, `estimator`, `size_model`)**: `O(log N)` prefix
//!   sums, lower-bound lookups, and 0-allocation measurement updates; updating the default running
//!   estimate updates all unmeasured rows in `O(1)`.
//! - **Pluggable layouts (`layout`, `sliver`)**: [`VirtualLayout`] trait with [`LinearLayout`],
//!   multi-column [`GridLayout`], waterfall [`MasonryLayout`], dual-axis [`Grid2DLayout`], and
//!   composable [`SliverCoordinator`] supporting vertical/horizontal axes, LTR/RTL inline
//!   direction, gaps, padding, and `FlowSpacers` or `PositionedCanvas` placement.
//! - **Gesture-aware scroll anchoring (`anchor`)**: [`AnchorEngine`] with MVCP states (`Idle`,
//!   `Dragging`, `Flinging`, `Scrubbing`), bounce guards, Web multi-frame anchor lock, un-inverted
//!   chat `StickToEnd`, and multi-step `scroll_to_index` convergence.
//! - **Scroll helpers, recycling, and sticky headers (`scroll_helpers`, `recycle`, `sticky`)**:
//!   velocity-adaptive overscan and lazy prefetch ranges, 10M+ row page-compressed coordinate
//!   mapping ([`CoordMapper`]), edge latches ([`EdgeLatch`]), viewability dwell tracking
//!   ([`ViewabilityTracker`]), typed slot recycling ([`RenderStack`]), and push/stack sticky
//!   headers ([`StickyHeaderEngine`]).
//! - **Headless reactive views (`view`, default feature)**: unstyled `nativeview-view` components
//!   (`VirtualList`, `VirtualGrid`, `VirtualMasonry`, `VirtualGrid2D`, `SliverScrollView`) with
//!   `.on_resize` auto-measurement, reused row slots, and ARIA set semantics.
//!
//! ## Fast scrolling
//!
//! Every virtualized view reuses the slots of rows that scrolled away. Two options decide what a slot
//! shows when a scroll brings in more rows than one frame has time for.
//!
//! `RowContent` sets what a slot shows while its row waits:
//!
//! - `RowContent::Exact` mounts every row in the frame that scrolls to it. No slot shows another row,
//!   and a frame takes as long as its rows need. This is the default outside the web.
//! - `RowContent::Stale` keeps the row the slot showed before until the new one fits into a frame.
//!   Rows on screen come first, and rows that already left are not mounted. A scroll that fits its
//!   frame shows no old row. This is the default on the web.
//! - `RowContent::Placeholder` works like `Stale`, but a waiting slot shows the view from
//!   `render_placeholder`, which receives the row's index. Without `render_placeholder`, and with
//!   `render_recycled_item`, it behaves like `Stale`.
//!
//! `ScrollEdge` sets what the browser shows when it scrolls past the last rendered row before the next
//! frame is ready:
//!
//! - `ScrollEdge::Free` scrolls the rows with the page and leaves the space behind them empty. This is
//!   the default.
//! - `ScrollEdge::Hold` keeps the last rendered rows in the viewport until the next frame. The scroll
//!   position, the scrollbar, and momentum are not affected. In a grid with frozen rows or columns,
//!   the cells move together with the frozen ones in the app's frames. `Hold` has an effect on the web
//!   only; other platforms scroll and render in the same frame.
//!
//! ```rust
//! use nativeview_virtual_list::{RowContent, ScrollEdge, VirtualListControllerConfig};
//!
//! let config = VirtualListControllerConfig {
//!     item_count: 10_000,
//!     fixed_item_size: Some(44.0),
//!     row_content: RowContent::Placeholder,
//!     scroll_edge: ScrollEdge::Hold,
//!     ..VirtualListControllerConfig::default()
//! };
//! assert_eq!(config.row_content, RowContent::Placeholder);
//! ```
//!
//! ## Example
//!
//! ```rust
//! use nativeview_virtual_list::{
//!     Axis, IndexCatalog, ItemKey, ItemLoadState, ItemType, LinearLayout, LinearLayoutConfig,
//!     PlacedItem, Px16, Px16Sum, SizeModel, ViewportGeometry, VirtualLayout,
//! };
//!
//! let mut sizes = SizeModel::new(10_000, Px16::from_f32_item(48.0));
//! sizes.record_measurement(
//!     0,
//!     ItemKey::from_u64(0),
//!     ItemType::DEFAULT,
//!     Px16::from_f32_item(72.0),
//!     ItemLoadState::Ready,
//! );
//!
//! let layout = LinearLayout::new(LinearLayoutConfig {
//!     axis: Axis::Vertical,
//!     gap_px16: Px16::from_f32(8.0),
//!     ..LinearLayoutConfig::default()
//! });
//! let catalog = IndexCatalog::new(10_000);
//! let viewport = ViewportGeometry::new(
//!     Px16Sum::from_f32(400.0),
//!     Px16::from_f32(600.0),
//!     Px16::from_f32(360.0),
//!     Px16::from_f32(120.0),
//!     Px16::from_f32(120.0),
//! );
//!
//! let mut visible: Vec<PlacedItem> = Vec::with_capacity(32);
//! let window = layout.compute_visible(&sizes, &catalog, &viewport, &mut visible);
//! assert!(window.is_conserved());
//! assert!(!visible.is_empty());
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod anchor;
pub mod estimator;
pub mod fenwick;
pub mod find;
pub mod layout;
pub mod minimap;
pub mod px;
pub mod recycle;
pub mod scroll_helpers;
pub mod size_model;
pub mod sliver;
pub mod sticky;
#[cfg(feature = "view")]
#[cfg_attr(docsrs, doc(cfg(feature = "view")))]
pub mod view;

pub use anchor::{
    AdjustmentReason, AnchorAction, AnchorConfig, AnchorEngine, AnchorSnapshot, InitialAnchor,
    MvcpConfig, ReconcileTrigger, RevealPhase, ScrollSession, StickToEndConfig, UserScrollState,
    WebAnchorLockConfig,
};
pub use estimator::{
    AverageWindow, DEFAULT_AVERAGE_WINDOW, DEFAULT_CACHE_CAPACITY, ItemKey, ItemType,
    LayoutSignature, MAX_AVERAGE_WINDOW, MeasuredSizeCache, MultiTypeAverageWindow,
};
pub use fenwick::FenwickSizeTree;
pub use find::{
    FnFindSource, ItemFindHighlights, VirtualFindEngine, VirtualFindMatch, VirtualFindMatches,
    VirtualFindOptions, VirtualFindQuery, VirtualFindSource, VirtualFindStatus, VisitorFindSource,
};
pub use layout::{
    Axis, AxisSlice, CellCoord, CellPin, Grid2DConfig, Grid2DLayout, Grid2DWindow, GridColumns,
    GridLayout, GridLayoutConfig, IndexCatalog, InlineDirection, ItemCatalog, ItemSpanProvider,
    LinearLayout, LinearLayoutConfig, MasonryItemRect, MasonryLayout, MasonryLayoutConfig,
    MasonryPlacement, NavDirection, PlacedCell, PlacedItem, PositioningMode, ScrollAlign,
    SliceCatalog, Viewport2D, ViewportGeometry, VirtualLayout, VisibleWindow, VisibleWindow2D,
};
pub use minimap::{
    MinimapAriaState, MinimapConfig, MinimapMarker, MinimapMarkerKind, MinimapPlacement,
    MinimapPosition, MinimapPreview, MinimapThumbGeometry, ResolvedMinimapMarker, ScrubDragState,
    ScrubStartOutcome, coalesce_markers, compute_thumb_geometry, keyboard_step_offset,
    local_pointer_pos, markers_from_find_matches, nearest_marker_at_or_before, sanitize_fraction,
};
pub use px::{HYSTERESIS_PX16, MIN_ITEM_PX16, PX16_SCALE, Px16, Px16Sum};
pub use recycle::{
    AssignedSlot, RecyclePoolConfig, RenderStack, SlotId, SlotRequest,
};
pub use scroll_helpers::{
    CoordMapper, DEFAULT_PAGE_SPAN_PX, DEFAULT_WEB_MAX_SAFE_SCROLL_PX, EdgeEvents, EdgeLatch,
    EdgeLatchConfig, EdgeThreshold, OverscanConfig, PrefetchConfig, TravelDirection,
    VelocityTracker, ViewabilityConfig, ViewabilityEvent, ViewabilityTracker,
};
pub use size_model::{ItemLoadState, MeasurementOutcome, SizeModel, SizeModelConfig};
pub use sliver::{
    ActiveSliver, DefaultSliverCatalogs, SliverAnchorSnapshot, SliverCatalogProvider,
    SliverConstraints, SliverCoordinator, SliverCoordinatorConfig, SliverKind, SliverPlacedItem,
    SliverSlice, SliverSliceBuffers, SliverStickyPlacement,
};
pub use sticky::{StickyHeaderEngine, StickyHeaderPlacement, StickyMode, StickySpec};
#[cfg(feature = "view")]
#[cfg_attr(docsrs, doc(cfg(feature = "view")))]
pub use view::{
    AriaConfig, Grid2DControllerConfig, MinimapPreviewCallback, RecycledCell, RecycledSlot,
    RowContent, ScrollEdge, ScrollMinimap, Sliver, SliverController, SliverControllerConfig, SliverCustomBuilder,
    SliverGridBuilder, SliverListBuilder, SliverMasonryBuilder, SliverScrollView,
    VirtualFindController, VirtualFindInputFocusModifier, VirtualFindKeyModifier, VirtualGrid,
    VirtualGrid2D, VirtualGrid2DController, VirtualGridController, VirtualList,
    VirtualListController, VirtualListControllerConfig, VirtualMasonry, VirtualMasonryController,
    handle_find_key_event, sticky_specs_from_indices, use_recycled_find_highlights,
    use_recycling_state, use_virtual_find_highlights,
};
