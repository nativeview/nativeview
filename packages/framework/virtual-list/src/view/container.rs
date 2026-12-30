//! Shared headless scroll-container builder used by [`super::list::VirtualList`],
//! [`super::grid::VirtualGrid`], and [`super::masonry::VirtualMasonry`].

use std::sync::Arc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    Interaction, Isolation, Overflow, OverflowAnchor, Position, Scroll, ScrollAxes,
};
use nativeview_view::{
    AnyView, IntoAnyView, ModifierList, Node, OptProp, OptTextProp, ScrollProps,
    on_dispatch_batch_end, table_effect,
};

use crate::anchor::{RevealPhase, UserScrollState};
use crate::layout::{Axis, InlineDirection, NavDirection, PositioningMode, ScrollAlign};
use crate::sticky::{StickyHeaderPlacement, StickySpec};
use crate::view::aria::{AriaConfig, build_container_aria};
use crate::view::controller::VirtualListController;
use crate::view::engine::types::{ControllerCallbacks, ScrollCommand, SpacerSnapshot};
use crate::view::hold::{HoldAxis, hold};
use crate::view::measure::LayoutMark;
use crate::view::recycled::RecycledSlot;
use crate::view::rows::{
    RowsConfig, build_flow_spacers_body, build_items_box, build_positioned_canvas_body, build_rows,
    key_to_nav_direction,
};
use crate::view::slot::on_scroll_settled;
use crate::view::sticky::build_sticky_overlay;

/// Arguments passed to [`mount_virtual_scroll_view`] by `VirtualList`, `VirtualGrid`, and
/// `VirtualMasonry`.
pub(crate) struct VirtualScrollMountArgs {
    pub controller: VirtualListController,
    pub callbacks: ControllerCallbacks,
    pub item_count: OptProp<usize>,
    pub fixed_item_size: OptProp<f32>,
    pub viewport_override: OptProp<f32>,
    pub viewport_cross_override: OptProp<f32>,
    pub selected_index: OptProp<usize>,
    pub sticky_headers: OptProp<Arc<[StickySpec]>>,
    pub render_item: Option<Callback<usize, AnyView>>,
    pub render_recycled_item: Option<Callback<RecycledSlot, AnyView>>,
    pub render_placeholder: Option<Callback<usize, AnyView>>,
    pub render_sticky_header: Option<Callback<StickyHeaderPlacement, AnyView>>,
    pub on_select: Option<Callback<usize>>,
    pub on_navigate: Option<Callback<(usize, NavDirection)>>,
    pub keyboard_navigation: bool,
    pub aria: AriaConfig,
    pub test_id: OptTextProp,
    pub nv_style: OptProp<TypedStyle>,
    pub with: ModifierList,
}

#[inline]
fn apply_viewport_overrides(
    ctrl: VirtualListController,
    axis: Axis,
    main_ov: Option<f32>,
    cross_ov: Option<f32>,
) {
    let main = crate::view::pos_finite(main_ov).unwrap_or(0.0);
    let cross = crate::view::pos_finite(cross_ov).unwrap_or(0.0);
    if main > 0.0 || cross > 0.0 {
        match axis {
            Axis::Vertical => ctrl.on_viewport_layout(cross, main, 0),
            Axis::Horizontal => ctrl.on_viewport_layout(main, cross, 0),
        }
    }
}

/// Mounts the shared headless virtualized scroll container wired to `args.controller`.
pub(crate) fn mount_virtual_scroll_view(args: VirtualScrollMountArgs) -> AnyView {
    let ctrl = args.controller;
    let item_count = args.item_count.into_copy();
    let fixed_item_size = args.fixed_item_size.into_copy();
    let viewport_override = args.viewport_override.into_copy();
    let viewport_cross_override = args.viewport_cross_override.into_copy();
    let selected_index = args.selected_index.into_copy();
    let sticky_headers = args.sticky_headers.into_copy();
    let nv_style = args.nv_style.into_copy();

    let base_id: Option<Arc<str>> = untrack(|| args.test_id.get().map(|s| Arc::from(s.as_ref())));

    let get_load_state = args.callbacks.get_load_state;
    let has_get_item_size = args.callbacks.get_item_size.is_some();
    ctrl.set_callbacks(args.callbacks);

    let cfg = ctrl.config();
    let eff_axis = cfg.axis;
    let eff_direction = cfg.direction;
    let eff_positioning = cfg.positioning;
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
        apply_viewport_overrides(
            ctrl,
            eff_axis,
            viewport_override.get(),
            viewport_cross_override.get(),
        );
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
        apply_viewport_overrides(
            ctrl,
            eff_axis,
            viewport_override.get(),
            viewport_cross_override.get(),
        );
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
    let selection_enabled =
        initial_sel.is_some() || args.on_select.is_some() || args.on_navigate.is_some();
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

    let use_lazy_show = get_load_state.is_some() || args.render_placeholder.is_some();
    let measure = (!ctrl.has_fixed_item_size() && !has_get_item_size).then(LayoutMark::new);

    let rows_view = build_rows(
        ctrl,
        RowsConfig {
            axis: eff_axis,
            positioning: eff_positioning,
            row_content: cfg.row_content,
            measure,
            lazy: use_lazy_show,
            render_item: args.render_item,
            render_recycled_item: args.render_recycled_item,
            render_placeholder: args.render_placeholder,
            aria: args.aria.clone(),
            selected_read,
            local_selected,
            on_select: args.on_select,
            base_id: base_id.clone(),
        },
    );

    let held = signals.placed.map(|placed| HoldAxis {
        axis: eff_axis,
        direction: eff_direction,
        placed,
        viewport: signals.viewport_main,
        frozen: None,
    });
    let rows_view = match eff_positioning {
        PositioningMode::FlowSpacers => build_items_box(
            ctrl,
            eff_axis,
            eff_direction,
            eff_gap,
            held.is_some(),
            rows_view,
            base_id.as_deref(),
        ),
        PositioningMode::PositionedCanvas => rows_view,
    };
    let body_view: AnyView = match (held, eff_positioning) {
        (Some(axis), _) => {
            build_positioned_canvas_body(ctrl, eff_axis, hold(rows_view, &[axis]), base_id.as_deref())
        }
        (None, PositioningMode::PositionedCanvas) => {
            build_positioned_canvas_body(ctrl, eff_axis, rows_view, base_id.as_deref())
        }
        (None, PositioningMode::FlowSpacers) => {
            build_flow_spacers_body(ctrl, eff_axis, rows_view, base_id.as_deref())
        }
    };

    let scroll_axes = match eff_axis {
        Axis::Vertical => ScrollAxes::Vertical,
        Axis::Horizontal => ScrollAxes::Horizontal,
    };

    let mut scroll_node = Node::new();
    if let Some(ref id) = base_id {
        scroll_node = scroll_node.debug_id(id.to_string()).test_id(id.to_string());
    }
    if let Some(container_aria) = build_container_aria(&args.aria, eff_axis) {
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

    let scrolled = on_scroll_settled(move || {
        // A prepare or a tick can already have settled this fling. A late frame job
        // must not clear a newer idle window or end an active drag or scrub.
        if ctrl.user_scroll_state() == UserScrollState::Flinging {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
        }
    });
    let on_select = args.on_select;
    let on_navigate = args.on_navigate;

    scroll_node = scroll_node
        .with(
            ScrollProps::new()
                .axes(scroll_axes)
                .overflow_anchor(OverflowAnchor::None)
                .restore_scroll(false),
        )
        .with(table_effect(
            move || signals.spacers.get(),
            move |tx, node, &sp: &SpacerSnapshot| match eff_axis {
                Axis::Vertical => {
                    // Both FlowSpacers (real `leading-spacer` node of height `leading_px`) and
                    // PositionedCanvas (absolute `inset_top_px(main_offset)`) already place mounted
                    // items at full logical Y inside the scroll container; setting `virtual_top_spacer`
                    // would double-subtract `leading_px` in `ScrollOffsets::visual_shift_with` on
                    // Skia and all native hosts.
                    tx.edit::<Scroll>(node)
                        .virtual_top_spacer(None)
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
        .with(args.with)
        .style(move || {
            let vp_ov = crate::view::pos_finite(viewport_override.get());
            let cross_ov = crate::view::pos_finite(viewport_cross_override.get());
            let reveal = signals.reveal_phase.get();
            let mut base = match eff_axis {
                Axis::Vertical => {
                    let s = match cross_ov {
                        Some(w) => TypedStyle::new().width_px(w).flex_col(),
                        None => TypedStyle::new().width_pct(100.0).flex_col(),
                    };
                    match vp_ov {
                        Some(h) => s.height_px(h),
                        None => s.height_pct(100.0),
                    }
                }
                Axis::Horizontal => {
                    let s = match cross_ov {
                        Some(h) => TypedStyle::new().height_px(h).flex_row(),
                        None => TypedStyle::new().height_pct(100.0).flex_row(),
                    };
                    match vp_ov {
                        Some(w) => s.width_px(w),
                        None => s.width_pct(100.0),
                    }
                }
            };
            if eff_direction == InlineDirection::Rtl {
                base = base.direction(LayoutDirection::Rtl);
            }
            let merged = nv_style.with(|extra| base.merge_opt(extra.as_ref()));
            // Items are moved into place. Without a layer of their own they would be drawn after everything around the
            // list, and over its scrollbar.
            let styled = merged.overflow_anchor(OverflowAnchor::None).isolation(Isolation::Isolate);
            if reveal == RevealPhase::Settling && signals.item_count.get() > 0 {
                styled.opacity(0.0)
            } else {
                styled
            }
        })
        .with(on_dispatch_batch_end(
            move |id| ctrl.set_post_dispatch_hook(id),
            move || ctrl.flush_pending_measurements(),
        ))
        .on_resize(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            let (mut w, mut h) = (ev.width(), ev.height());
            if let Some(vp) = crate::view::pos_finite(untrack(|| viewport_override.get())) {
                match eff_axis {
                    Axis::Vertical => h = vp,
                    Axis::Horizontal => w = vp,
                }
            }
            if let Some(cp) = crate::view::pos_finite(untrack(|| viewport_cross_override.get())) {
                match eff_axis {
                    Axis::Vertical => w = cp,
                    Axis::Horizontal => h = cp,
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
            scrolled();
        })
        .on_scroll_snap(move |cx| {
            let now_ms = cx.event().timestamp().0 / 1_000;
            if ctrl.user_scroll_state() != UserScrollState::Scrubbing {
                ctrl.set_user_scroll_state(UserScrollState::Idle);
            }
            ctrl.tick(now_ms);
        })
        .on_scroll_prepare(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            ctrl.on_prepare_rect(ev.x(), ev.y(), ev.width(), ev.height(), now_ms);
        })
        .on_pointer(InteractionEvent::PointerDown, move |_| {
            ctrl.on_pointer_down();
        })
        .on_pointer(InteractionEvent::PointerUp, move |_| {
            ctrl.on_pointer_up_or_cancel();
        })
        .on_pointer(InteractionEvent::PointerCancel, move |_| {
            ctrl.on_pointer_up_or_cancel();
        });
    if args.keyboard_navigation {
        scroll_node = scroll_node.on_key(InteractionEvent::KeyDown, move |cx| {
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
        });
    }
    scroll_node = scroll_node.child((body_view, measure.map(LayoutMark::node)));

    let Some(render_sticky) = args.render_sticky_header else {
        return scroll_node.into_any_view();
    };

    let sticky_overlay = build_sticky_overlay(ctrl, render_sticky, base_id.as_deref());
    let mut wrapper = Node::new();
    if let Some(ref id) = base_id {
        wrapper = wrapper.test_id(format!("{id}-sticky-wrapper"));
    }
    wrapper
        .style(move || {
            let vp_ov = crate::view::pos_finite(viewport_override.get());
            let cross_ov = crate::view::pos_finite(viewport_cross_override.get());
            let base = TypedStyle::new()
                .position(Position::Relative)
                .overflow(Overflow::Hidden);
            match eff_axis {
                Axis::Vertical => {
                    let s = match cross_ov {
                        Some(w) => base.width_px(w),
                        None => base.width_pct(100.0),
                    };
                    match vp_ov {
                        Some(h) => s.height_px(h),
                        None => s.height_pct(100.0),
                    }
                }
                Axis::Horizontal => {
                    let s = match cross_ov {
                        Some(h) => base.height_px(h),
                        None => base.height_pct(100.0),
                    };
                    match vp_ov {
                        Some(w) => s.width_px(w),
                        None => s.width_pct(100.0),
                    }
                }
            }
        })
        .child((scroll_node, sticky_overlay))
        .into_any_view()
}
