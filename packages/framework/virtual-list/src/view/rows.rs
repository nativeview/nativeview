//! Keyed and recycled row builders, `FlowSpacers` / `PositionedCanvas` bodies, and item style
//! helpers used by [`super::list::VirtualList`].

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_reactive::{Callback, LocalSignal, ReadSignal, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{Display, Position};
use nativeview_view::{AnyView, ForKeyed, IntoAnyView, Node, Show, table_effect};

use crate::estimator::ItemType;
use crate::layout::{Axis, InlineDirection, NavDirection, PositioningMode};
use crate::recycle::SlotId;
use crate::size_model::ItemLoadState;
use crate::view::aria::{AriaConfig, build_item_aria_modifiers};
use crate::view::controller::VirtualListController;
use crate::view::engine::types::MountedItemInit;
use crate::view::lifecycle::{KeyedRowSignals, RecycledSlot, RecycledSlotSignals};

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_keyed_rows(
    ctrl: VirtualListController,
    axis: Axis,
    positioning: PositioningMode,
    auto_measure: bool,
    use_lazy_show: bool,
    render_item: Option<Callback<usize, AnyView>>,
    render_placeholder: Option<Callback<usize, AnyView>>,
    aria: &AriaConfig,
    selected_read: Option<ReadSignal<Option<usize>>>,
    local_selected: LocalSignal<Option<usize>>,
    on_select: Option<Callback<usize>>,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let signals = ctrl.signals();
    let aria_cfg = aria.clone();

    ForKeyed::from_signal(
        signals.visible_keys.read_only(),
        move |key| {
            let init = ctrl.initial_for_key(key).unwrap_or(MountedItemInit {
                index: 0,
                key,
                item_type: ItemType::DEFAULT,
                epoch: 0,
                active: true,
                main_offset: 0.0,
                cross_offset: 0.0,
                cross_size: 0.0,
                fixed_main_size: None,
                load_state: ItemLoadState::Ready,
            });
            let row_sigs = KeyedRowSignals {
                index: LocalSignal::new(init.index),
                main_offset: LocalSignal::new(init.main_offset),
                cross_offset: LocalSignal::new(init.cross_offset),
                cross_size: LocalSignal::new(init.cross_size),
                fixed_main_size: LocalSignal::new(init.fixed_main_size),
                load_state: LocalSignal::new(init.load_state),
                item_type: init.item_type,
            };
            ctrl.register_keyed_row(key, row_sigs);
            on_cleanup(move || ctrl.unregister_keyed_row(key));

            let content: AnyView = if use_lazy_show {
                let load_sig = row_sigs.load_state;
                let idx_sig = row_sigs.index;
                Show::new(
                    move || load_sig.get() == ItemLoadState::Loading,
                    move || {
                        let idx = untrack(|| idx_sig.get());
                        match render_placeholder {
                            Some(cb) => cb.call(idx),
                            None => Node::new().into_any_view(),
                        }
                    },
                )
                .fallback(move || {
                    let idx = untrack(|| idx_sig.get());
                    match render_item {
                        Some(cb) => cb.call(idx),
                        None => Node::new().into_any_view(),
                    }
                })
                .into_any_view()
            } else {
                match render_item {
                    Some(cb) => cb.call(init.index),
                    None => Node::new().into_any_view(),
                }
            };

            let item_aria = build_item_aria_modifiers(
                &aria_cfg,
                row_sigs.index.read_only(),
                signals.item_count.read_only(),
                selected_read,
                None,
            );

            let mut node = Node::new();
            if let Some(ref base) = base_id {
                node = node.test_id(format!("{base}-item-{}", key.raw()));
            }
            node = node.with(item_aria).style(move || {
                item_wrapper_style(
                    axis,
                    positioning,
                    true,
                    row_sigs.main_offset.get(),
                    row_sigs.cross_offset.get(),
                    row_sigs.cross_size.get(),
                    row_sigs.fixed_main_size.get(),
                )
            });

            if auto_measure {
                if use_lazy_show {
                    let committed_ls = Rc::new(Cell::new(init.load_state));
                    let committed_write = Rc::clone(&committed_ls);
                    let load_sig = row_sigs.load_state;
                    node = node.with(table_effect(
                        move || load_sig.get(),
                        move |_, _, &ls| committed_write.set(ls),
                    ));
                    node = node.on_resize(move |cx| {
                        let ls = untrack(|| row_sigs.load_state.get());
                        if committed_ls.get() != ls {
                            return;
                        }
                        let ev = cx.event();
                        let now_ms = ev.timestamp().0 / 1_000;
                        let (w, h) = (ev.width(), ev.height());
                        let idx = untrack(|| row_sigs.index.get());
                        ctrl.on_item_layout(
                            idx,
                            key,
                            row_sigs.item_type,
                            w,
                            h,
                            ls,
                            now_ms,
                            |id| cx.mark_post_dispatch(id),
                        );
                    });
                } else {
                    node = node.on_resize(move |cx| {
                        let ev = cx.event();
                        let now_ms = ev.timestamp().0 / 1_000;
                        let (w, h) = (ev.width(), ev.height());
                        let idx = untrack(|| row_sigs.index.get());
                        let ls = untrack(|| row_sigs.load_state.get());
                        ctrl.on_item_layout(
                            idx,
                            key,
                            row_sigs.item_type,
                            w,
                            h,
                            ls,
                            now_ms,
                            |id| cx.mark_post_dispatch(id),
                        );
                    });
                }
            }

            if let Some(on_sel) = on_select {
                node = node.on_press(move |_| {
                    let idx = untrack(|| row_sigs.index.get());
                    if untrack(|| local_selected.get()) != Some(idx) {
                        local_selected.set(Some(idx));
                    }
                    let _ = on_sel.try_call(idx);
                });
            }

            node.child(content)
        },
    )
    .into_any_view()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_recycled_slots(
    ctrl: VirtualListController,
    axis: Axis,
    positioning: PositioningMode,
    auto_measure: bool,
    use_lazy_show: bool,
    render_recycled_item: Option<Callback<RecycledSlot, AnyView>>,
    render_item: Option<Callback<usize, AnyView>>,
    render_placeholder: Option<Callback<usize, AnyView>>,
    aria: &AriaConfig,
    selected_read: Option<ReadSignal<Option<usize>>>,
    local_selected: LocalSignal<Option<usize>>,
    on_select: Option<Callback<usize>>,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let signals = ctrl.signals();
    let aria_cfg = aria.clone();

    ForKeyed::from_signal(
        signals.slot_order.read_only(),
        move |slot_id: SlotId| {
            let init = ctrl.initial_for_slot(slot_id);
            let slot_sigs = RecycledSlotSignals {
                slot_id,
                item_type: init.item_type,
                index: LocalSignal::new(init.index),
                key: LocalSignal::new(init.key),
                epoch: LocalSignal::new(init.epoch),
                active: LocalSignal::new(init.active),
                main_offset: LocalSignal::new(init.main_offset),
                cross_offset: LocalSignal::new(init.cross_offset),
                cross_size: LocalSignal::new(init.cross_size),
                fixed_main_size: LocalSignal::new(init.fixed_main_size),
                load_state: LocalSignal::new(init.load_state),
            };
            ctrl.register_recycled_slot(slot_sigs);
            on_cleanup(move || ctrl.unregister_recycled_slot(slot_id));

            let public_slot = slot_sigs.as_public();
            let idx_sig = slot_sigs.index;
            let content: AnyView = if use_lazy_show {
                let load_sig = slot_sigs.load_state;
                Show::new(
                    move || load_sig.get() == ItemLoadState::Loading,
                    move || {
                        let idx = untrack(|| idx_sig.get());
                        match render_placeholder {
                            Some(cb) => cb.call(idx),
                            None => Node::new().into_any_view(),
                        }
                    },
                )
                .fallback(move || match render_recycled_item {
                    Some(cb) => cb.call(public_slot),
                    None => match render_item {
                        Some(cb) => ForKeyed::new(move || vec![idx_sig.get()], move |i| cb.call(i))
                            .into_any_view(),
                        None => Node::new().into_any_view(),
                    },
                })
                .into_any_view()
            } else {
                match render_recycled_item {
                    Some(cb) => cb.call(public_slot),
                    None => match render_item {
                        Some(cb) => ForKeyed::new(move || vec![idx_sig.get()], move |i| cb.call(i))
                            .into_any_view(),
                        None => Node::new().into_any_view(),
                    },
                }
            };

            let item_aria = build_item_aria_modifiers(
                &aria_cfg,
                slot_sigs.index.read_only(),
                signals.item_count.read_only(),
                selected_read,
                Some(slot_sigs.active.read_only()),
            );

            let mut node = Node::new();
            if let Some(ref base) = base_id {
                node = node.test_id(format!("{base}-slot-{}", slot_id.raw()));
            }
            node = node.with(item_aria).style(move || {
                item_wrapper_style(
                    axis,
                    positioning,
                    slot_sigs.active.get(),
                    slot_sigs.main_offset.get(),
                    slot_sigs.cross_offset.get(),
                    slot_sigs.cross_size.get(),
                    slot_sigs.fixed_main_size.get(),
                )
            });

            if auto_measure {
                let committed = Rc::new(Cell::new((init.active, init.epoch, init.load_state)));
                let committed_write = Rc::clone(&committed);
                node = node.with(table_effect(
                    move || {
                        (
                            slot_sigs.active.get(),
                            slot_sigs.epoch.get(),
                            slot_sigs.load_state.get(),
                        )
                    },
                    move |_, _, &st| committed_write.set(st),
                ));
                node = node.on_resize(move |cx| {
                    let cur = untrack(|| {
                        (
                            slot_sigs.active.get(),
                            slot_sigs.epoch.get(),
                            slot_sigs.load_state.get(),
                        )
                    });
                    if !cur.0 || committed.get() != cur {
                        return;
                    }
                    let ev = cx.event();
                    let now_ms = ev.timestamp().0 / 1_000;
                    let (w, h) = (ev.width(), ev.height());
                    let idx = untrack(|| slot_sigs.index.get());
                    let key = untrack(|| slot_sigs.key.get());
                    ctrl.on_item_layout(
                        idx,
                        key,
                        slot_sigs.item_type,
                        w,
                        h,
                        cur.2,
                        now_ms,
                        |id| cx.mark_post_dispatch(id),
                    );
                });
            }

            if let Some(on_sel) = on_select {
                node = node.on_press(move |_| {
                    if !untrack(|| slot_sigs.active.get()) {
                        return;
                    }
                    let idx = untrack(|| slot_sigs.index.get());
                    if untrack(|| local_selected.get()) != Some(idx) {
                        local_selected.set(Some(idx));
                    }
                    let _ = on_sel.try_call(idx);
                });
            }

            node.child(content)
        },
    )
    .into_any_view()
}

pub(crate) fn build_flow_spacers_body(
    ctrl: VirtualListController,
    axis: Axis,
    direction: InlineDirection,
    gap: f32,
    rows_view: AnyView,
    base_id: Option<&str>,
) -> AnyView {
    let signals = ctrl.signals();
    let mut leading = Node::new();
    let mut items_box = Node::new();
    let mut trailing = Node::new();

    if let Some(id) = base_id {
        leading = leading.test_id(format!("{id}-leading-spacer"));
        items_box = items_box.test_id(format!("{id}-items"));
        trailing = trailing.test_id(format!("{id}-trailing-spacer"));
    }

    leading = leading.style(move || spacer_style(axis, signals.spacers.get().leading_px));
    trailing = trailing.style(move || spacer_style(axis, signals.spacers.get().trailing_px));

    let mut items_style = match axis {
        Axis::Vertical => TypedStyle::new()
            .width_pct(100.0)
            .flex_col()
            .flex_shrink(0.0),
        Axis::Horizontal => TypedStyle::new()
            .height_pct(100.0)
            .flex_row()
            .flex_shrink(0.0),
    };
    if gap.is_finite() && gap > 0.0 {
        items_style = items_style.gap(gap);
    }
    if direction == InlineDirection::Rtl {
        items_style = items_style.direction(LayoutDirection::Rtl);
    }
    items_box = items_box.style(items_style).child(rows_view);
    (leading, items_box, trailing).into_any_view()
}

pub(crate) fn build_positioned_canvas_body(
    ctrl: VirtualListController,
    axis: Axis,
    rows_view: AnyView,
    base_id: Option<&str>,
) -> AnyView {
    let signals = ctrl.signals();
    let mut canvas = Node::new();
    if let Some(id) = base_id {
        canvas = canvas.test_id(format!("{id}-canvas"));
    }
    canvas
        .style(move || {
            let total = signals.spacers.get().visual_total_px;
            let base = TypedStyle::new()
                .position(Position::Relative)
                .flex_shrink(0.0);
            match axis {
                Axis::Vertical => base.width_pct(100.0).height_px(total),
                Axis::Horizontal => base.height_pct(100.0).width_px(total),
            }
        })
        .child(rows_view)
        .into_any_view()
}

#[inline]
fn spacer_style(axis: Axis, main_px: f32) -> TypedStyle {
    match axis {
        Axis::Vertical => TypedStyle::new()
            .width_pct(100.0)
            .height_px(main_px)
            .flex_shrink(0.0),
        Axis::Horizontal => TypedStyle::new()
            .height_pct(100.0)
            .width_px(main_px)
            .flex_shrink(0.0),
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn item_wrapper_style(
    axis: Axis,
    positioning: PositioningMode,
    active: bool,
    main_offset: f32,
    cross_offset: f32,
    cross_size: f32,
    fixed_main_size: Option<f32>,
) -> TypedStyle {
    if !active {
        return TypedStyle::new().display(Display::None);
    }
    let mut s = match (axis, positioning) {
        (Axis::Vertical, PositioningMode::FlowSpacers) => {
            TypedStyle::new().width_pct(100.0).flex_shrink(0.0)
        }
        (Axis::Horizontal, PositioningMode::FlowSpacers) => {
            TypedStyle::new().height_pct(100.0).flex_shrink(0.0)
        }
        (Axis::Vertical, PositioningMode::PositionedCanvas) => {
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(main_offset)
                .inset_left_px(cross_offset);
            if cross_size.is_finite() && cross_size > 0.0 {
                base.width_px(cross_size)
            } else {
                base.width_pct(100.0)
            }
        }
        (Axis::Horizontal, PositioningMode::PositionedCanvas) => {
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_left_px(main_offset)
                .inset_top_px(cross_offset);
            if cross_size.is_finite() && cross_size > 0.0 {
                base.height_px(cross_size)
            } else {
                base.height_pct(100.0)
            }
        }
    };
    if let Some(fixed_px) = fixed_main_size {
        s = match axis {
            Axis::Vertical => s.height_px(fixed_px),
            Axis::Horizontal => s.width_px(fixed_px),
        };
    }
    s
}

#[inline]
pub(crate) fn key_to_nav_direction(key: &str) -> Option<NavDirection> {
    match key {
        "ArrowUp" => Some(NavDirection::Up),
        "ArrowDown" => Some(NavDirection::Down),
        "ArrowLeft" => Some(NavDirection::Left),
        "ArrowRight" => Some(NavDirection::Right),
        "PageUp" => Some(NavDirection::PageUp),
        "PageDown" => Some(NavDirection::PageDown),
        "Home" => Some(NavDirection::Home),
        "End" => Some(NavDirection::End),
        _ => None,
    }
}
