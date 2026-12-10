//! Pure sans-IO virtualization engine for Native View Engine lists, chats, and grids.
//!
//! All modules are `wasm32`-clean, deterministic, and designed for zero heap allocations on
//! steady-state scroll, measurement, anchoring, recycling, and sticky-header paths.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

pub mod anchor;
pub mod estimator;
pub mod fenwick;
pub mod layout;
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
pub use layout::{
    Axis, AxisSlice, CellCoord, CellPin, Direction, Grid2DConfig, Grid2DLayout, GridColumns,
    GridLayout, GridLayoutConfig, IndexCatalog, ItemCatalog, ItemSpanProvider, LinearLayout,
    LinearLayoutConfig, MasonryItemRect, MasonryLayout, MasonryLayoutConfig, MasonryPlacement,
    NavDirection, PlacedCell, PlacedItem, PositioningMode, ScrollAlign, SliceCatalog, Viewport2D,
    ViewportGeometry, VirtualLayout, VisibleWindow, VisibleWindow2D,
};
pub use px::{HYSTERESIS_PX16, MIN_ITEM_PX16, PX16_SCALE, Px16, Px16Sum};
pub use recycle::{AssignedSlot, RecycleMode, RecyclePoolConfig, RenderStack, SlotId};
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
    AriaConfig, Grid2DControllerConfig, LifecycleMode, RecycledSlot, Sliver, SliverController,
    SliverControllerConfig, SliverCustomBuilder, SliverGridBuilder, SliverListBuilder,
    SliverMasonryBuilder, SliverScrollView, VirtualGrid, VirtualGrid2D, VirtualGrid2DController,
    VirtualGridController, VirtualList, VirtualListController, VirtualListControllerConfig,
    VirtualMasonry, VirtualMasonryController, sticky_specs_from_indices, use_recycling_state,
};
