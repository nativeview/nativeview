//! Headless, unstyled [`VirtualMasonry`] reactive waterfall view component backed by
//! [`crate::MasonryLayout`].

use core::ops::Range;

use nativeview_reactive::{Callback, untrack};
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, ModifierList, OptProp, OptTextProp, component};

use crate::anchor::{
    AnchorConfig, InitialAnchor, MvcpConfig, StickToEndConfig, WebAnchorLockConfig,
};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{
    Axis, InlineDirection, GridColumns, MasonryLayoutConfig, MasonryPlacement, NavDirection,
    PositioningMode,
};
use crate::px::Px16;
use crate::scroll_helpers::{
    EdgeLatchConfig, OverscanConfig, PrefetchConfig, ViewabilityConfig, ViewabilityEvent,
};
use crate::size_model::ItemLoadState;
use crate::view::aria::AriaConfig;
use crate::view::config::VirtualListControllerConfig;
use crate::view::container::{VirtualScrollMountArgs, mount_virtual_scroll_view};
use crate::view::controller::VirtualListController;
use crate::view::engine::types::ControllerCallbacks;
use crate::view::recycled::RecycledSlot;
use crate::view::rendering::{RowContent, ScrollEdge};

/// `Copy` reactive controller handle for [`VirtualMasonry`].
///
/// Reuses [`VirtualListController`] directly (construct via [`VirtualListController::for_masonry`]
/// or [`VirtualListController::with_layout`] with a [`crate::MasonryLayout`]).
pub type VirtualMasonryController = VirtualListController;

/// Headless waterfall/masonry virtualized feed component backed by [`crate::MasonryLayout`].
///
/// Uses [`PositioningMode::PositionedCanvas`] with shortest-column or sequential placement,
/// multi-column spans, dynamic item height measurement via `.on_resize(...)`, bounded chunked
/// dirty recomputation for large feeds, lazy placeholders, and 2D
/// spatial keyboard navigation.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn VirtualMasonry(
    /// Optional externally created [`VirtualMasonryController`] (backed by [`crate::MasonryLayout`]).
    #[prop(optional, strip_option)]
    controller: Option<VirtualMasonryController>,
    /// Optional reactive item count synchronized into the controller when changed.
    #[prop(default)]
    item_count: OptProp<usize>,
    /// Fixed or responsive column specification (`GridColumns::Fixed(2)` default).
    #[prop(default)]
    columns: GridColumns,
    /// Column placement algorithm (`ShortestColumn` default or `Sequential`).
    #[prop(default)]
    placement: MasonryPlacement,
    /// Optional per-item column span resolver `(index, active_columns) -> span`.
    #[prop(optional, strip_option, into)]
    get_col_span: Option<Callback<(usize, usize), usize>>,
    /// Renders the item at logical `index`, mounted while the item is in the window.
    #[prop(optional, strip_option, into)]
    render_item: Option<Callback<usize, AnyView>>,
    /// Renders a reusable slot.
    #[prop(optional, strip_option, into)]
    render_recycled_item: Option<Callback<RecycledSlot, AnyView>>,
    /// Optional stable identity key resolver `(index) -> ItemKey`.
    #[prop(optional, strip_option, into)]
    get_key: Option<Callback<usize, ItemKey>>,
    /// Optional item archetype resolver `(index) -> ItemType`.
    #[prop(optional, strip_option, into)]
    get_item_type: Option<Callback<usize, ItemType>>,
    /// Initial estimated main-axis item extent in logical pixels (default `160.0`).
    #[prop(default = 160.0f32)]
    item_size_estimate: f32,
    /// Optional fixed main-axis size for every item; skips per-item `.on_resize` feedback.
    #[prop(default)]
    fixed_item_size: OptProp<f32>,
    /// Optional per-index known-size resolver `(index) -> px`; skips `.on_resize` feedback.
    #[prop(optional, strip_option, into)]
    get_item_size: Option<Callback<usize, f32>>,
    /// Optional per-index lazy-load readiness resolver (`Ready` vs `Loading`).
    #[prop(optional, strip_option, into)]
    get_load_state: Option<Callback<usize, ItemLoadState>>,
    /// Renders the placeholder of an item in [`ItemLoadState::Loading`], and with
    /// [`RowContent::Placeholder`] of a row a frame had no time for.
    #[prop(optional, strip_option, into)]
    render_placeholder: Option<Callback<usize, AnyView>>,
    /// Optional velocity-biased prefetch range callback fired as the user scrolls.
    #[prop(optional, strip_option, into)]
    on_range_needed: Option<Callback<Range<usize>>>,
    /// Optional explicit main-axis viewport length override.
    #[prop(default)]
    viewport_override: OptProp<f32>,
    /// Optional explicit cross-axis viewport length override.
    #[prop(default)]
    viewport_cross_override: OptProp<f32>,
    /// Primary scroll axis (`Vertical` default or `Horizontal`).
    #[prop(default)]
    axis: Axis,
    /// Inline layout direction (`Ltr` default or `Rtl`).
    #[prop(default)]
    direction: InlineDirection,
    /// What a row shows until its content is mounted (see [`RowContent`] for the platform default).
    /// Ignored when `controller` is set, which carries its own.
    #[prop(default)]
    row_content: RowContent,
    /// What happens when the browser scrolls past the placed rows. Ignored when `controller` is set.
    #[prop(default)]
    scroll_edge: ScrollEdge,
    /// Spacing between consecutive items in the same column in logical pixels.
    #[prop(default)]
    main_gap: f32,
    /// Spacing between adjacent columns in logical pixels.
    #[prop(default)]
    cross_gap: f32,
    /// Leading main-axis content padding in logical pixels.
    #[prop(default)]
    padding_start: f32,
    /// Trailing main-axis content padding in logical pixels.
    #[prop(default)]
    padding_end: f32,
    /// Leading cross-axis content padding in logical pixels.
    #[prop(default)]
    cross_padding_start: f32,
    /// Trailing cross-axis content padding in logical pixels.
    #[prop(default)]
    cross_padding_end: f32,
    /// Maximum items recomputed per dirty-flush chunk (`2048` default, `0` = unbounded).
    #[prop(default = 2048usize)]
    recompute_chunk_size: usize,
    /// Initial scroll anchor (`Start`, `End`, or `Index(idx, align)`).
    #[prop(default)]
    initial_anchor: InitialAnchor,
    /// Maintain Visible Content Position (MVCP) settings.
    #[prop(default)]
    mvcp: MvcpConfig,
    /// Velocity-adaptive directional overscan settings.
    #[prop(default)]
    overscan: OverscanConfig,
    /// Velocity-biased lazy prefetch settings.
    #[prop(default)]
    prefetch: PrefetchConfig,
    /// Enables page-based Web coordinate compression (`None` defaults to `PlatformKind::runtime().is_web()`).
    #[prop(optional, strip_option)]
    enable_web_coord_compression: Option<bool>,
    /// Hysteresis-latched start/end infinite-scroll settings.
    #[prop(default)]
    edge_latch: EdgeLatchConfig,
    /// Fired when scrolling enters the start edge threshold.
    #[prop(optional, strip_option, into)]
    on_start_reached: Option<Callback<()>>,
    /// Fired when scrolling enters the end edge threshold.
    #[prop(optional, strip_option, into)]
    on_end_reached: Option<Callback<()>>,
    /// Viewability threshold and dwell-time settings.
    #[prop(default)]
    viewability: ViewabilityConfig,
    /// Fired when items enter or leave viewability.
    #[prop(optional, strip_option, into)]
    on_viewable_items_changed: Option<Callback<Vec<ViewabilityEvent>>>,
    /// Optional controlled selected item index.
    #[prop(default)]
    selected_index: OptProp<usize>,
    /// Fired when an item is selected via press or keyboard navigation.
    #[prop(optional, strip_option, into)]
    on_select: Option<Callback<usize>>,
    /// Fired when 2D spatial keyboard navigation moves focus to `(next_index, direction)`.
    #[prop(optional, strip_option, into)]
    on_navigate: Option<Callback<(usize, NavDirection)>>,
    /// Optional WAI-ARIA and [`nativeview_accessibility::SetSemantics`] configuration.
    #[prop(default)]
    aria: AriaConfig,
    /// Optional `test_id` applied to the scroll container and sub-elements.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional user [`TypedStyle`] merged onto the unstyled scroll container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra [`ModifierList`] attached to the scroll container.
    #[prop(default)]
    with: ModifierList,
) -> impl nativeview_view::View {
    let ctrl = match controller {
        Some(existing) => existing,
        None => {
            let init_count = untrack(|| item_count.get()).unwrap_or(0);
            let init_fixed = untrack(|| fixed_item_size.get());
            let is_web = nativeview_style::PlatformKind::runtime().is_web();
            let web_lock = if is_web {
                WebAnchorLockConfig::web_default()
            } else {
                WebAnchorLockConfig::default()
            };
            let masonry_cfg = MasonryLayoutConfig {
                axis,
                direction,
                columns,
                placement,
                main_gap_px16: Px16::from_f32(main_gap),
                cross_gap_px16: Px16::from_f32(cross_gap),
                padding_start_px16: Px16::from_f32(padding_start),
                padding_end_px16: Px16::from_f32(padding_end),
                cross_padding_start_px16: Px16::from_f32(cross_padding_start),
                cross_padding_end_px16: Px16::from_f32(cross_padding_end),
            };
            let cfg = VirtualListControllerConfig {
                item_count: init_count,
                item_size_estimate,
                fixed_item_size: init_fixed,
                axis,
                direction,
                positioning: PositioningMode::PositionedCanvas,
                gap: main_gap,
                padding_start,
                padding_end,
                anchor: AnchorConfig {
                    initial_anchor,
                    mvcp,
                    web_lock,
                    stick_to_end: StickToEndConfig::default(),
                    align_items_at_end: false,
                },
                overscan,
                prefetch,
                edge_latch,
                viewability,
                row_content,
                scroll_edge,
                enable_web_coord_compression: enable_web_coord_compression.unwrap_or(is_web),
                recompute_chunk_size,
                ..VirtualListControllerConfig::default()
            };
            VirtualListController::for_masonry(cfg, masonry_cfg)
        }
    };

    mount_virtual_scroll_view(VirtualScrollMountArgs {
        controller: ctrl,
        callbacks: ControllerCallbacks {
            get_key,
            get_item_type,
            get_item_size,
            get_load_state,
            get_col_span,
            on_range_needed,
            on_start_reached,
            on_end_reached,
            on_viewable_items_changed,
        },
        item_count,
        fixed_item_size,
        viewport_override,
        viewport_cross_override,
        selected_index,
        sticky_headers: OptProp::default(),
        render_item,
        render_recycled_item,
        render_placeholder,
        render_sticky_header: None,
        on_select,
        on_navigate,
        keyboard_navigation: true,
        aria,
        test_id,
        nv_style,
        with,
    })
}
