//! Headless, unstyled [`VirtualList`] reactive view component.

use core::ops::Range;
use std::sync::Arc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    Interaction, Overflow, OverflowAnchor, Position, Scroll, ScrollAxes,
};
use nativeview_view::{
    AnyView, IntoAnyView, ModifierList, Node, OptProp, OptTextProp, ScrollProps, component,
    table_effect,
};

use crate::anchor::{
    AnchorConfig, InitialAnchor, MvcpConfig, RevealPhase, StickToEndConfig, UserScrollState,
    WebAnchorLockConfig,
};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{Axis, Direction, NavDirection, PositioningMode, ScrollAlign};
use crate::scroll_helpers::{
    EdgeLatchConfig, OverscanConfig, PrefetchConfig, ViewabilityConfig, ViewabilityEvent,
};
use crate::size_model::ItemLoadState;
use crate::sticky::{StickyHeaderPlacement, StickyMode, StickySpec};
use crate::view::aria::{AriaConfig, build_container_aria};
use crate::view::config::VirtualListControllerConfig;
use crate::view::controller::VirtualListController;
use crate::view::engine_types::{ControllerCallbacks, ScrollCommand, SpacerSnapshot};
use crate::view::lifecycle::{LifecycleMode, RecycledSlot};
use crate::view::rows::{
    build_flow_spacers_body, build_keyed_rows, build_positioned_canvas_body, build_recycled_slots,
    key_to_nav_direction,
};
use crate::view::sticky::build_sticky_overlay;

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
    /// Renders an item at logical `index` in [`LifecycleMode::Keyed`] (or fallback in recycled mode).
    #[prop(optional, strip_option, into)]
    render_item: Option<Callback<usize, AnyView>>,
    /// Renders a reusable slot in [`LifecycleMode::Recycled`], mounted once per slot with reactive
    /// [`RecycledSlot`] signals (`index`, `key`, `epoch`, `item_type`).
    #[prop(optional, strip_option, into)]
    render_recycled_item: Option<Callback<RecycledSlot, AnyView>>,
    /// Optional stable identity key resolver `(index) -> ItemKey` (defaults to `ItemKey(index)`).
    #[prop(optional, strip_option, into)]
    get_key: Option<Callback<usize, ItemKey>>,
    /// Optional item archetype resolver `(index) -> ItemType` (defaults to `ItemType::DEFAULT`).
    #[prop(optional, strip_option, into)]
    get_item_type: Option<Callback<usize, ItemType>>,
    /// Initial estimated main-axis item extent in logical pixels (default `48.0`).
    #[prop(default = 48.0f32)]
    item_size_estimate: f32,
    /// Optional fixed main-axis size for every item; skips per-item `.on_layout` feedback.
    #[prop(default)]
    fixed_item_size: OptProp<f32>,
    /// Optional per-index known-size resolver `(index) -> px`; skips `.on_layout` feedback.
    #[prop(optional, strip_option, into)]
    get_item_size: Option<Callback<usize, f32>>,
    /// Optional per-index lazy-load readiness resolver (`Ready` vs `Loading`).
    #[prop(optional, strip_option, into)]
    get_load_state: Option<Callback<usize, ItemLoadState>>,
    /// Optional placeholder renderer invoked for items in [`ItemLoadState::Loading`].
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
    direction: Direction,
    /// Item placement mode (`FlowSpacers` default or `PositionedCanvas`).
    #[prop(default)]
    positioning: PositioningMode,
    /// Row lifecycle strategy (`Keyed` default or `Recycled(RecyclePoolConfig)`).
    #[prop(default)]
    lifecycle: LifecycleMode,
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
    /// Enables page-based Web coordinate compression (`None` defaults to `cfg!(target_arch = "wasm32")`).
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
    let item_count = item_count.into_copy();
    let fixed_item_size = fixed_item_size.into_copy();
    let viewport_override = viewport_override.into_copy();
    let selected_index = selected_index.into_copy();
    let sticky_headers = sticky_headers.into_copy();
    let nv_style = nv_style.into_copy();

    let base_id: Option<Arc<str>> = untrack(|| test_id.get().map(|s| Arc::from(s.as_ref())));

    let ctrl = match controller {
        Some(existing) => existing,
        None => {
            let init_count = untrack(|| item_count.get()).unwrap_or(0);
            let init_fixed = untrack(|| fixed_item_size.get());
            let web_lock = if cfg!(target_arch = "wasm32") {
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
                lifecycle,
                enable_web_coord_compression: enable_web_coord_compression
                    .unwrap_or(cfg!(target_arch = "wasm32")),
                ..VirtualListControllerConfig::default()
            };
            VirtualListController::new(cfg)
        }
    };

    ctrl.set_callbacks(ControllerCallbacks {
        get_key,
        get_item_type,
        get_item_size,
        get_load_state,
        on_range_needed,
        on_start_reached,
        on_end_reached,
        on_viewable_items_changed,
    });

    let cfg = ctrl.config();
    let eff_axis = cfg.axis;
    let eff_direction = cfg.direction;
    let eff_positioning = cfg.positioning;
    let eff_lifecycle = cfg.lifecycle;
    let eff_gap = cfg.gap;
    let signals = ctrl.signals();

    untrack(|| {
        if let Some(n) = item_count.get() {
            ctrl.set_count(n);
        }
        if let Some(fx) = fixed_item_size.get() {
            ctrl.set_fixed_item_size(Some(fx));
        }
        if let Some(specs) = sticky_headers.get() {
            ctrl.set_sticky_specs(&specs);
        }
        if let Some(vp) = viewport_override.get()
            && vp.is_finite()
            && vp > 0.0
        {
            match eff_axis {
                Axis::Vertical => ctrl.on_viewport_layout(0.0, vp, 0),
                Axis::Horizontal => ctrl.on_viewport_layout(vp, 0.0, 0),
            }
        }
    });

    create_effect(move || {
        if let Some(n) = item_count.get() {
            ctrl.set_count(n);
        }
    });
    create_effect(move || {
        let fx = fixed_item_size.get();
        if fx.is_some() {
            ctrl.set_fixed_item_size(fx);
        }
    });
    create_effect(move || {
        if let Some(vp) = viewport_override.get()
            && vp.is_finite()
            && vp > 0.0
        {
            match eff_axis {
                Axis::Vertical => ctrl.on_viewport_layout(0.0, vp, 0),
                Axis::Horizontal => ctrl.on_viewport_layout(vp, 0.0, 0),
            }
        }
    });
    create_effect(move || {
        if let Some(specs) = sticky_headers.get() {
            ctrl.set_sticky_specs(&specs);
        }
    });
    if let Some(get_ls) = get_load_state {
        create_effect(move || {
            let range = signals.visible_range.get();
            for idx in range {
                let _ = get_ls.try_call(idx);
            }
            ctrl.refresh_load_states();
        });
    }

    let initial_sel = untrack(|| selected_index.get());
    let selection_enabled = initial_sel.is_some() || on_select.is_some() || on_navigate.is_some();
    let local_selected = LocalSignal::new(initial_sel);
    create_effect(move || {
        if let Some(sel) = selected_index.get()
            && untrack(|| local_selected.get()) != Some(sel)
        {
            local_selected.set(Some(sel));
        }
    });
    let selected_read: Option<ReadSignal<Option<usize>>> =
        selection_enabled.then(|| local_selected.read_only());

    let use_lazy_show = get_load_state.is_some() || render_placeholder.is_some();
    let auto_measure_items = cfg.fixed_item_size.is_none() && get_item_size.is_none();

    let rows_view: AnyView = match eff_lifecycle {
        LifecycleMode::Keyed => build_keyed_rows(
            ctrl,
            eff_axis,
            eff_positioning,
            auto_measure_items,
            use_lazy_show,
            render_item,
            render_placeholder,
            &aria,
            selected_read,
            local_selected,
            on_select,
            base_id.clone(),
        ),
        LifecycleMode::Recycled(_) => build_recycled_slots(
            ctrl,
            eff_axis,
            eff_positioning,
            auto_measure_items,
            use_lazy_show,
            render_recycled_item,
            render_item,
            render_placeholder,
            &aria,
            selected_read,
            local_selected,
            on_select,
            base_id.clone(),
        ),
    };

    let body_view: AnyView = match eff_positioning {
        PositioningMode::FlowSpacers => build_flow_spacers_body(
            ctrl,
            eff_axis,
            eff_direction,
            eff_gap,
            rows_view,
            base_id.as_deref(),
        ),
        PositioningMode::PositionedCanvas => {
            build_positioned_canvas_body(ctrl, eff_axis, rows_view, base_id.as_deref())
        }
    };

    let scroll_axes = match eff_axis {
        Axis::Vertical => ScrollAxes::Vertical,
        Axis::Horizontal => ScrollAxes::Horizontal,
    };

    let mut scroll_node = Node::new();
    if let Some(ref id) = base_id {
        scroll_node = scroll_node
            .debug_id(id.to_string())
            .test_id(id.to_string());
    }
    if let Some(container_aria) = build_container_aria(&aria, eff_axis) {
        scroll_node = scroll_node.aria(container_aria);
    }
    if selection_enabled {
        scroll_node = scroll_node.with(table_effect(
            || Some(0i16),
            |tx, node, &tab| {
                tx.edit::<Interaction>(node).tab_index(tab);
            },
        ));
    }

    scroll_node = scroll_node
        .with(
            ScrollProps::new()
                .axes(scroll_axes)
                .overflow_anchor(OverflowAnchor::None),
        )
        .with(table_effect(
            move || signals.spacers.get(),
            move |tx, node, &sp: &SpacerSnapshot| match eff_axis {
                Axis::Vertical => {
                    tx.edit::<Scroll>(node)
                        .virtual_top_spacer(Some(sp.leading_px))
                        .virtual_total_height(Some(sp.visual_total_px))
                        .virtual_total_width(None);
                }
                Axis::Horizontal => {
                    tx.edit::<Scroll>(node)
                        .virtual_top_spacer(None)
                        .virtual_total_width(Some(sp.visual_total_px))
                        .virtual_total_height(None);
                }
            },
        ))
        .with(table_effect(
            move || signals.scroll_cmd.get(),
            |tx, node, &cmd: &ScrollCommand| {
                if cmd.seq != 0 {
                    tx.edit::<Scroll>(node)
                        .requested_scroll_x(cmd.req_x)
                        .requested_scroll_y(cmd.req_y)
                        .requested_scroll_seq(cmd.seq);
                }
            },
        ))
        .with(with)
        .style(move || {
            let vp_ov = viewport_override.get();
            let reveal = signals.reveal_phase.get();
            let mut base = match eff_axis {
                Axis::Vertical => {
                    let s = TypedStyle::new().width_pct(100.0).flex_col();
                    match vp_ov {
                        Some(vp) if vp.is_finite() && vp > 0.0 => s.height_px(vp),
                        _ => s.height_pct(100.0),
                    }
                }
                Axis::Horizontal => {
                    let s = TypedStyle::new().height_pct(100.0).flex_row();
                    match vp_ov {
                        Some(vp) if vp.is_finite() && vp > 0.0 => s.width_px(vp),
                        _ => s.width_pct(100.0),
                    }
                }
            };
            if eff_direction == Direction::Rtl {
                base = base.direction(LayoutDirection::Rtl);
            }
            let merged = nv_style.with(|extra| base.merge_opt(extra.as_ref()));
            let styled = merged.overflow_anchor(OverflowAnchor::None);
            if reveal == RevealPhase::Settling {
                styled.opacity(0.0)
            } else {
                styled
            }
        })
        .on_layout(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            let (mut w, mut h) = (ev.width(), ev.height());
            if let Some(vp) = untrack(|| viewport_override.get())
                && vp.is_finite()
                && vp > 0.0
            {
                match eff_axis {
                    Axis::Vertical => h = vp,
                    Axis::Horizontal => w = vp,
                }
            }
            ctrl.on_viewport_layout(w, h, now_ms);
        })
        .on_scroll(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            let offset = match eff_axis {
                Axis::Vertical => f64::from(ev.y()),
                Axis::Horizontal => f64::from(ev.x()),
            };
            ctrl.on_host_scroll(offset, now_ms);
        })
        .on_scroll_snap(move |cx| {
            let now_ms = cx.event().timestamp().0 / 1_000;
            if ctrl.user_scroll_state() != UserScrollState::Idle {
                ctrl.set_user_scroll_state(UserScrollState::Idle);
            }
            ctrl.tick(now_ms);
        })
        .on_pointer(InteractionEvent::PointerDown, move |_| {
            ctrl.set_user_scroll_state(UserScrollState::Dragging);
        })
        .on_pointer(InteractionEvent::PointerUp, move |_| {
            if ctrl.user_scroll_state() == UserScrollState::Dragging {
                ctrl.set_user_scroll_state(UserScrollState::Idle);
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |_| {
            if ctrl.user_scroll_state() == UserScrollState::Dragging {
                ctrl.set_user_scroll_state(UserScrollState::Idle);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let Some(nav_dir) = key_to_nav_direction(cx.event().key()) else {
                return;
            };
            let count = untrack(|| signals.item_count.get());
            if count == 0 {
                return;
            }
            let cur = untrack(|| local_selected.get()).unwrap_or(0);
            if let Some(next_idx) = ctrl.navigate(cur, nav_dir) {
                local_selected.set(Some(next_idx));
                ctrl.scroll_to_index(next_idx, ScrollAlign::Nearest);
                if let Some(cb) = on_navigate {
                    let _ = cb.try_call((next_idx, nav_dir));
                }
                if let Some(cb) = on_select {
                    let _ = cb.try_call(next_idx);
                }
            }
        })
        .child(body_view);

    let Some(render_sticky) = render_sticky_header else {
        return scroll_node.into_any_view();
    };

    let sticky_overlay = build_sticky_overlay(ctrl, render_sticky, base_id.as_deref());
    let mut wrapper = Node::new();
    if let Some(ref id) = base_id {
        wrapper = wrapper.test_id(format!("{id}-sticky-wrapper"));
    }
    wrapper
        .style(move || {
            let vp_ov = viewport_override.get();
            let base = TypedStyle::new()
                .position(Position::Relative)
                .overflow(Overflow::Hidden);
            match eff_axis {
                Axis::Vertical => match vp_ov {
                    Some(vp) if vp.is_finite() && vp > 0.0 => base.width_pct(100.0).height_px(vp),
                    _ => base.width_pct(100.0).height_pct(100.0),
                },
                Axis::Horizontal => match vp_ov {
                    Some(vp) if vp.is_finite() && vp > 0.0 => base.height_pct(100.0).width_px(vp),
                    _ => base.width_pct(100.0).height_pct(100.0),
                },
            }
        })
        .child((scroll_node, sticky_overlay))
        .into_any_view()
}
