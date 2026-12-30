//! Headless, unstyled [`VirtualList`] reactive view component.

use core::ops::Range;
use std::sync::Arc;

use nativeview_reactive::{Callback, untrack};
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, ModifierList, OptProp, OptTextProp, component};

use crate::anchor::{
    AnchorConfig, InitialAnchor, MvcpConfig, StickToEndConfig, WebAnchorLockConfig,
};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{Axis, InlineDirection, NavDirection, PositioningMode};
use crate::scroll_helpers::{
    EdgeLatchConfig, OverscanConfig, PrefetchConfig, ViewabilityConfig, ViewabilityEvent,
};
use crate::size_model::ItemLoadState;
use crate::sticky::{StickyHeaderPlacement, StickyMode, StickySpec};
use crate::view::aria::AriaConfig;
use crate::view::config::VirtualListControllerConfig;
use crate::view::container::{VirtualScrollMountArgs, mount_virtual_scroll_view};
use crate::view::controller::VirtualListController;
use crate::view::engine::types::ControllerCallbacks;
use crate::view::recycled::RecycledSlot;
use crate::view::rendering::{RowContent, ScrollEdge};

/// Headless virtualized list component built directly over [`crate`]'s sans-IO engine.
///
/// Carries zero dependency on `nativeview-ui` or any theme system: all container styling travels
/// through `nv_style` and `with`, and all WAI-ARIA metadata travels through `aria` ([`AriaConfig`]).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn VirtualList(
    /// Optional externally created [`VirtualListController`].
    #[prop(optional, strip_option)]
    controller: Option<VirtualListController>,
    /// Optional reactive item count synchronized into the controller when changed.
    #[prop(default)]
    item_count: OptProp<usize>,
    /// Renders the item at logical `index`, mounted while the item is in the window.
    #[prop(optional, strip_option, into)]
    render_item: Option<Callback<usize, AnyView>>,
    /// Renders a reusable slot, mounted once per slot with reactive
    /// [`RecycledSlot`] signals (`index`, `key`, `epoch`, `item_type`).
    #[prop(optional, strip_option, into)]
    render_recycled_item: Option<Callback<RecycledSlot, AnyView>>,
    /// Optional stable identity key resolver `(index) -> ItemKey` (defaults to `ItemKey(index)`).
    #[prop(optional, strip_option, into)]
    get_key: Option<Callback<usize, ItemKey>>,
    /// Optional item archetype resolver `(index) -> ItemType` (defaults to `ItemType::DEFAULT`).
    #[prop(optional, strip_option, into)]
    get_item_type: Option<Callback<usize, ItemType>>,
    /// How many columns an item takes up, `(index, columns) -> span`, with a controller from
    /// [`VirtualListController::for_grid`]. Without it, every item takes one.
    #[prop(optional, strip_option, into)]
    get_col_span: Option<Callback<(usize, usize), usize>>,
    /// Initial estimated main-axis item extent in logical pixels (default `48.0`).
    #[prop(default = 48.0f32)]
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
    /// Optional velocity-biased prefetch range callback fired as the user scrolls or scrubs.
    #[prop(optional, strip_option, into)]
    on_range_needed: Option<Callback<Range<usize>>>,
    /// Optional explicit main-axis viewport length override (for tests or fixed-size containers).
    #[prop(default)]
    viewport_override: OptProp<f32>,
    /// Primary scroll axis (`Vertical` default or `Horizontal`).
    #[prop(default)]
    axis: Axis,
    /// Inline layout direction (`Ltr` default or `Rtl`).
    #[prop(default)]
    direction: InlineDirection,
    /// Item placement mode (`FlowSpacers` default or `PositionedCanvas`).
    #[prop(default)]
    positioning: PositioningMode,
    /// What a row shows until its content is mounted (see [`RowContent`] for the platform default).
    /// Ignored when `controller` is set, which carries its own.
    #[prop(default)]
    row_content: RowContent,
    /// What happens when the browser scrolls past the placed rows. Ignored when `controller` is set.
    #[prop(default)]
    scroll_edge: ScrollEdge,
    /// Inter-item main-axis spacing in logical pixels.
    #[prop(default)]
    gap: f32,
    /// Leading content padding before item `0` in logical pixels.
    #[prop(default)]
    padding_start: f32,
    /// Trailing content padding after the last item in logical pixels.
    #[prop(default)]
    padding_end: f32,
    /// Initial scroll anchor (`Start`, `End`, or `Index(idx, align)`).
    #[prop(default)]
    initial_anchor: InitialAnchor,
    /// Un-inverted chat stick-to-end configuration.
    #[prop(default)]
    stick_to_end: StickToEndConfig,
    /// Push items toward the end edge when `total_extent < viewport_main`.
    #[prop(default)]
    align_items_at_end: bool,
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
    /// Whether arrow keys, Home, End, PageUp and PageDown go from item to item (default `true`). Set it to `false` if
    /// a view around the list handles keys.
    #[prop(default = true)]
    keyboard_navigation: bool,
    /// Fired when keyboard navigation moves focus to `(next_index, direction)`.
    #[prop(optional, strip_option, into)]
    on_navigate: Option<Callback<(usize, NavDirection)>>,
    /// Sticky header collision/stacking mode (`Push` or `Stack { max_depth }`).
    #[prop(default)]
    sticky_mode: StickyMode,
    /// Optional sorted slice of [`StickySpec`] section headers.
    #[prop(default)]
    sticky_headers: OptProp<Arc<[StickySpec]>>,
    /// Optional renderer for pinned sticky header overlays.
    #[prop(optional, strip_option, into)]
    render_sticky_header: Option<Callback<StickyHeaderPlacement, AnyView>>,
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
            let cfg = VirtualListControllerConfig {
                item_count: init_count,
                item_size_estimate,
                fixed_item_size: init_fixed,
                axis,
                direction,
                positioning,
                gap,
                padding_start,
                padding_end,
                anchor: AnchorConfig {
                    initial_anchor,
                    mvcp,
                    web_lock,
                    stick_to_end,
                    align_items_at_end,
                },
                overscan,
                prefetch,
                edge_latch,
                viewability,
                sticky_mode,
                row_content,
                scroll_edge,
                enable_web_coord_compression: enable_web_coord_compression.unwrap_or(is_web),
                ..VirtualListControllerConfig::default()
            };
            VirtualListController::new(cfg)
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
        viewport_cross_override: OptProp::default(),
        selected_index,
        sticky_headers,
        render_item,
        render_recycled_item,
        render_placeholder,
        render_sticky_header,
        on_select,
        on_navigate,
        keyboard_navigation,
        aria,
        test_id,
        nv_style,
        with,
    })
}
