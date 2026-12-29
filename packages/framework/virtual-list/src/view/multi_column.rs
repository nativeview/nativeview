//! Shared multi-column reactive view builder and component macro unifying
//! [`super::grid::VirtualGrid`] and [`super::masonry::VirtualMasonry`].

use core::ops::Range;

use nativeview_reactive::{Callback, untrack};
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, ModifierList, OptProp, OptTextProp};

use crate::anchor::{
    AnchorConfig, InitialAnchor, MvcpConfig, StickToEndConfig, WebAnchorLockConfig,
};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{
    Axis, GridColumns, GridLayoutConfig, InlineDirection, MasonryLayoutConfig, MasonryPlacement,
    NavDirection, PositioningMode,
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

/// Layout variant selecting between [`crate::GridLayout`] and [`crate::MasonryLayout`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum MultiColumnKind {
    Grid,
    Masonry {
        placement: MasonryPlacement,
        recompute_chunk_size: usize,
    },
}

/// Shared props bundle consumed by [`mount_multi_column_view`].
pub(crate) struct MultiColumnMountArgs {
    pub kind: MultiColumnKind,
    pub controller: Option<VirtualListController>,
    pub item_count: OptProp<usize>,
    pub columns: GridColumns,
    pub get_col_span: Option<Callback<(usize, usize), usize>>,
    pub render_item: Option<Callback<usize, AnyView>>,
    pub render_recycled_item: Option<Callback<RecycledSlot, AnyView>>,
    pub get_key: Option<Callback<usize, ItemKey>>,
    pub get_item_type: Option<Callback<usize, ItemType>>,
    pub item_size_estimate: f32,
    pub fixed_item_size: OptProp<f32>,
    pub get_item_size: Option<Callback<usize, f32>>,
    pub get_load_state: Option<Callback<usize, ItemLoadState>>,
    pub render_placeholder: Option<Callback<usize, AnyView>>,
    pub on_range_needed: Option<Callback<Range<usize>>>,
    pub viewport_override: OptProp<f32>,
    pub viewport_cross_override: OptProp<f32>,
    pub axis: Axis,
    pub direction: InlineDirection,
    pub row_content: RowContent,
    pub scroll_edge: ScrollEdge,
    pub main_gap: f32,
    pub cross_gap: f32,
    pub padding_start: f32,
    pub padding_end: f32,
    pub cross_padding_start: f32,
    pub cross_padding_end: f32,
    pub initial_anchor: InitialAnchor,
    pub mvcp: MvcpConfig,
    pub overscan: OverscanConfig,
    pub prefetch: PrefetchConfig,
    pub enable_web_coord_compression: Option<bool>,
    pub edge_latch: EdgeLatchConfig,
    pub on_start_reached: Option<Callback<()>>,
    pub on_end_reached: Option<Callback<()>>,
    pub viewability: ViewabilityConfig,
    pub on_viewable_items_changed: Option<Callback<Vec<ViewabilityEvent>>>,
    pub selected_index: OptProp<usize>,
    pub on_select: Option<Callback<usize>>,
    pub on_navigate: Option<Callback<(usize, NavDirection)>>,
    pub aria: AriaConfig,
    pub test_id: OptTextProp,
    pub nv_style: OptProp<TypedStyle>,
    pub with: ModifierList,
}

/// Mounts either a [`super::grid::VirtualGrid`] or [`super::masonry::VirtualMasonry`] using the
/// shared positioned-canvas scroll container.
pub(crate) fn mount_multi_column_view(args: MultiColumnMountArgs) -> AnyView {
    let ctrl = match args.controller {
        Some(existing) => existing,
        None => {
            let init_count = untrack(|| args.item_count.get()).unwrap_or(0);
            let init_fixed = untrack(|| args.fixed_item_size.get());
            let is_web = nativeview_style::PlatformKind::runtime().is_web();
            let web_lock = if is_web {
                WebAnchorLockConfig::web_default()
            } else {
                WebAnchorLockConfig::default()
            };
            let mut cfg = VirtualListControllerConfig {
                item_count: init_count,
                item_size_estimate: args.item_size_estimate,
                fixed_item_size: init_fixed,
                axis: args.axis,
                direction: args.direction,
                positioning: PositioningMode::PositionedCanvas,
                gap: args.main_gap,
                padding_start: args.padding_start,
                padding_end: args.padding_end,
                anchor: AnchorConfig {
                    initial_anchor: args.initial_anchor,
                    mvcp: args.mvcp,
                    web_lock,
                    stick_to_end: StickToEndConfig::default(),
                    align_items_at_end: false,
                },
                overscan: args.overscan,
                prefetch: args.prefetch,
                edge_latch: args.edge_latch,
                viewability: args.viewability,
                row_content: args.row_content,
                scroll_edge: args.scroll_edge,
                enable_web_coord_compression: args.enable_web_coord_compression.unwrap_or(is_web),
                ..VirtualListControllerConfig::default()
            };
            match args.kind {
                MultiColumnKind::Grid => VirtualListController::for_grid(
                    cfg,
                    GridLayoutConfig {
                        axis: args.axis,
                        direction: args.direction,
                        positioning: PositioningMode::PositionedCanvas,
                        columns: args.columns,
                        main_gap_px16: Px16::from_f32(args.main_gap),
                        cross_gap_px16: Px16::from_f32(args.cross_gap),
                        padding_start_px16: Px16::from_f32(args.padding_start),
                        padding_end_px16: Px16::from_f32(args.padding_end),
                        cross_padding_start_px16: Px16::from_f32(args.cross_padding_start),
                        cross_padding_end_px16: Px16::from_f32(args.cross_padding_end),
                    },
                ),
                MultiColumnKind::Masonry {
                    placement,
                    recompute_chunk_size,
                } => {
                    cfg.recompute_chunk_size = recompute_chunk_size;
                    VirtualListController::for_masonry(
                        cfg,
                        MasonryLayoutConfig {
                            axis: args.axis,
                            direction: args.direction,
                            columns: args.columns,
                            placement,
                            main_gap_px16: Px16::from_f32(args.main_gap),
                            cross_gap_px16: Px16::from_f32(args.cross_gap),
                            padding_start_px16: Px16::from_f32(args.padding_start),
                            padding_end_px16: Px16::from_f32(args.padding_end),
                            cross_padding_start_px16: Px16::from_f32(args.cross_padding_start),
                            cross_padding_end_px16: Px16::from_f32(args.cross_padding_end),
                        },
                    )
                }
            }
        }
    };

    mount_virtual_scroll_view(VirtualScrollMountArgs {
        controller: ctrl,
        callbacks: ControllerCallbacks {
            get_key: args.get_key,
            get_item_type: args.get_item_type,
            get_item_size: args.get_item_size,
            get_load_state: args.get_load_state,
            get_col_span: args.get_col_span,
            on_range_needed: args.on_range_needed,
            on_start_reached: args.on_start_reached,
            on_end_reached: args.on_end_reached,
            on_viewable_items_changed: args.on_viewable_items_changed,
        },
        item_count: args.item_count,
        fixed_item_size: args.fixed_item_size,
        viewport_override: args.viewport_override,
        viewport_cross_override: args.viewport_cross_override,
        selected_index: args.selected_index,
        sticky_headers: OptProp::default(),
        render_item: args.render_item,
        render_recycled_item: args.render_recycled_item,
        render_placeholder: args.render_placeholder,
        render_sticky_header: None,
        on_select: args.on_select,
        on_navigate: args.on_navigate,
        keyboard_navigation: true,
        aria: args.aria,
        test_id: args.test_id,
        nv_style: args.nv_style,
        with: args.with,
    })
}

/// Defines a headless multi-column virtualized scroll component (`VirtualGrid` or `VirtualMasonry`)
/// sharing the full prop surface and delegating to [`mount_multi_column_view`].
macro_rules! define_multi_column_component {
    (
        $(#[$meta:meta])*
        pub fn $name:ident,
        controller_ty = $ctrl_ty:ident,
        default_estimate = $default_est:literal,
        kind = $kind_expr:expr,
        extra_props = {
            $(
                $(#[$extra_meta:meta])*
                $extra_name:ident : $extra_ty:ty,
            )*
        }
    ) => {
        $(#[$meta])*
        #[::nativeview_view::component]
        #[allow(clippy::too_many_arguments)]
        pub fn $name(
            /// Optional externally created controller handle.
            #[prop(optional, strip_option)]
            controller: Option<$ctrl_ty>,
            /// Optional reactive item count synchronized into the controller when changed.
            #[prop(default)]
            item_count: ::nativeview_view::OptProp<usize>,
            /// Fixed or responsive column specification (`GridColumns::Fixed(2)` default).
            #[prop(default)]
            columns: $crate::layout::GridColumns,
            $(
                $(#[$extra_meta])*
                $extra_name: $extra_ty,
            )*
            /// Optional per-item column span resolver `(index, active_columns) -> span`.
            #[prop(optional, strip_option, into)]
            get_col_span: Option<::nativeview_reactive::Callback<(usize, usize), usize>>,
            /// Renders the item at logical `index`, mounted while the item is in the window.
            #[prop(optional, strip_option, into)]
            render_item: Option<::nativeview_reactive::Callback<usize, ::nativeview_view::AnyView>>,
            /// Renders a reusable slot.
            #[prop(optional, strip_option, into)]
            render_recycled_item: Option<
                ::nativeview_reactive::Callback<$crate::view::recycled::RecycledSlot, ::nativeview_view::AnyView>,
            >,
            /// Optional stable identity key resolver `(index) -> ItemKey`.
            #[prop(optional, strip_option, into)]
            get_key: Option<::nativeview_reactive::Callback<usize, $crate::estimator::ItemKey>>,
            /// Optional item archetype resolver `(index) -> ItemType`.
            #[prop(optional, strip_option, into)]
            get_item_type: Option<::nativeview_reactive::Callback<usize, $crate::estimator::ItemType>>,
            /// Initial estimated main-axis item extent in logical pixels.
            #[prop(default = $default_est)]
            item_size_estimate: f32,
            /// Optional fixed main-axis size for every item; skips per-item `.on_resize` feedback.
            #[prop(default)]
            fixed_item_size: ::nativeview_view::OptProp<f32>,
            /// Optional per-index known-size resolver `(index) -> px`; skips `.on_resize` feedback.
            #[prop(optional, strip_option, into)]
            get_item_size: Option<::nativeview_reactive::Callback<usize, f32>>,
            /// Optional per-index lazy-load readiness resolver (`Ready` vs `Loading`).
            #[prop(optional, strip_option, into)]
            get_load_state: Option<
                ::nativeview_reactive::Callback<usize, $crate::size_model::ItemLoadState>,
            >,
            /// Renders the placeholder of an item in [`crate::ItemLoadState::Loading`], and with
            /// [`crate::RowContent::Placeholder`] of a row a frame had no time for.
            #[prop(optional, strip_option, into)]
            render_placeholder: Option<::nativeview_reactive::Callback<usize, ::nativeview_view::AnyView>>,
            /// Optional velocity-biased prefetch range callback fired as the user scrolls.
            #[prop(optional, strip_option, into)]
            on_range_needed: Option<::nativeview_reactive::Callback<core::ops::Range<usize>>>,
            /// Optional explicit main-axis viewport length override.
            #[prop(default)]
            viewport_override: ::nativeview_view::OptProp<f32>,
            /// Optional explicit cross-axis viewport length override.
            #[prop(default)]
            viewport_cross_override: ::nativeview_view::OptProp<f32>,
            /// Primary scroll axis (`Vertical` default or `Horizontal`).
            #[prop(default)]
            axis: $crate::layout::Axis,
            /// Inline layout direction (`Ltr` default or `Rtl`).
            #[prop(default)]
            direction: $crate::layout::InlineDirection,
            /// What a row shows until its content is mounted (see [`crate::RowContent`]).
            /// Ignored when `controller` is set, which carries its own.
            #[prop(default)]
            row_content: $crate::view::rendering::RowContent,
            /// What happens when the browser scrolls past the placed rows. Ignored when `controller` is set.
            #[prop(default)]
            scroll_edge: $crate::view::rendering::ScrollEdge,
            /// Spacing between consecutive rows/items along the primary axis in logical pixels.
            #[prop(default)]
            main_gap: f32,
            /// Spacing between adjacent columns along the cross axis in logical pixels.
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
            /// Initial scroll anchor (`Start`, `End`, or `Index(idx, align)`).
            #[prop(default)]
            initial_anchor: $crate::anchor::InitialAnchor,
            /// Maintain Visible Content Position (MVCP) settings.
            #[prop(default)]
            mvcp: $crate::anchor::MvcpConfig,
            /// Velocity-adaptive directional overscan settings.
            #[prop(default)]
            overscan: $crate::scroll_helpers::OverscanConfig,
            /// Velocity-biased lazy prefetch settings.
            #[prop(default)]
            prefetch: $crate::scroll_helpers::PrefetchConfig,
            /// Enables page-based Web coordinate compression (`None` defaults to `PlatformKind::runtime().is_web()`).
            #[prop(optional, strip_option)]
            enable_web_coord_compression: Option<bool>,
            /// Hysteresis-latched start/end infinite-scroll settings.
            #[prop(default)]
            edge_latch: $crate::scroll_helpers::EdgeLatchConfig,
            /// Fired when scrolling enters the start edge threshold.
            #[prop(optional, strip_option, into)]
            on_start_reached: Option<::nativeview_reactive::Callback<()>>,
            /// Fired when scrolling enters the end edge threshold.
            #[prop(optional, strip_option, into)]
            on_end_reached: Option<::nativeview_reactive::Callback<()>>,
            /// Viewability threshold and dwell-time settings.
            #[prop(default)]
            viewability: $crate::scroll_helpers::ViewabilityConfig,
            /// Fired when items enter or leave viewability.
            #[prop(optional, strip_option, into)]
            on_viewable_items_changed: Option<
                ::nativeview_reactive::Callback<Vec<$crate::scroll_helpers::ViewabilityEvent>>,
            >,
            /// Optional controlled selected item index.
            #[prop(default)]
            selected_index: ::nativeview_view::OptProp<usize>,
            /// Fired when an item is selected via press or keyboard navigation.
            #[prop(optional, strip_option, into)]
            on_select: Option<::nativeview_reactive::Callback<usize>>,
            /// Fired when 2D keyboard navigation moves focus to `(next_index, direction)`.
            #[prop(optional, strip_option, into)]
            on_navigate: Option<::nativeview_reactive::Callback<(usize, $crate::layout::NavDirection)>>,
            /// Optional WAI-ARIA and [`nativeview_accessibility::SetSemantics`] configuration.
            #[prop(default)]
            aria: $crate::view::aria::AriaConfig,
            /// Optional `test_id` applied to the scroll container and sub-elements.
            #[prop(default)]
            test_id: ::nativeview_view::OptTextProp,
            /// Optional user [`nativeview_style::TypedStyle`] merged onto the unstyled scroll container.
            #[prop(default)]
            nv_style: ::nativeview_view::OptProp<::nativeview_style::TypedStyle>,
            /// Optional extra [`nativeview_view::ModifierList`] attached to the scroll container.
            #[prop(default)]
            with: ::nativeview_view::ModifierList,
        ) -> impl ::nativeview_view::View {
            $crate::view::multi_column::mount_multi_column_view(
                $crate::view::multi_column::MultiColumnMountArgs {
                    kind: $kind_expr,
                    controller,
                    item_count,
                    columns,
                    get_col_span,
                    render_item,
                    render_recycled_item,
                    get_key,
                    get_item_type,
                    item_size_estimate,
                    fixed_item_size,
                    get_item_size,
                    get_load_state,
                    render_placeholder,
                    on_range_needed,
                    viewport_override,
                    viewport_cross_override,
                    axis,
                    direction,
                    row_content,
                    scroll_edge,
                    main_gap,
                    cross_gap,
                    padding_start,
                    padding_end,
                    cross_padding_start,
                    cross_padding_end,
                    initial_anchor,
                    mvcp,
                    overscan,
                    prefetch,
                    enable_web_coord_compression,
                    edge_latch,
                    on_start_reached,
                    on_end_reached,
                    viewability,
                    on_viewable_items_changed,
                    selected_index,
                    on_select,
                    on_navigate,
                    aria,
                    test_id,
                    nv_style,
                    with,
                },
            )
        }
    };
}

pub(crate) use define_multi_column_component;
