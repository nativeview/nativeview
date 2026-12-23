//! Slot builder of the list-like views, `FlowSpacers` / `PositionedCanvas` bodies, and item style
//! helpers used by [`super::list::VirtualList`].

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_reactive::{Callback, LocalSignal, ReadSignal, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{Display, Position};
use nativeview_view::{AnyView, ForKeyed, IntoAnyView, Node, Show, table_effect};

use crate::estimator::ItemKey;
use crate::layout::{Axis, InlineDirection, NavDirection, PositioningMode};
use crate::recycle::{RecycleMode, SlotId};
use crate::size_model::ItemLoadState;
use crate::view::aria::{AriaConfig, build_item_aria_modifiers};
use crate::view::controller::VirtualListController;
use crate::view::lifecycle::{RecycledSlot, SlotSignals};
use crate::view::slot::SlotMeasure;

/// How the mounted items of a view render and behave.
pub(crate) struct RowsConfig {
    pub axis: Axis,
    pub positioning: PositioningMode,
    pub mode: RecycleMode,
    pub auto_measure: bool,
    pub lazy: bool,
    pub render_item: Option<Callback<usize, AnyView>>,
    pub render_recycled_item: Option<Callback<RecycledSlot, AnyView>>,
    pub render_placeholder: Option<Callback<usize, AnyView>>,
    pub aria: AriaConfig,
    pub selected_read: Option<ReadSignal<Option<usize>>>,
    pub local_selected: LocalSignal<Option<usize>>,
    pub on_select: Option<Callback<usize>>,
    pub base_id: Option<Arc<str>>,
}

fn render_or_empty<A: 'static>(render: Option<Callback<A, AnyView>>, arg: A) -> AnyView {
    match render {
        Some(cb) => cb.render(arg),
        None => Node::new().into_any_view(),
    }
}

/// Builds the mounted slots of a view.
pub(crate) fn build_rows(ctrl: VirtualListController, cfg: RowsConfig) -> AnyView {
    let signals = ctrl.signals();
    ForKeyed::from_signal(signals.slot_order.read_only(), move |slot_id: SlotId| {
        let init = ctrl.initial_for_slot(slot_id);
        let slot = SlotSignals::new(slot_id, &init);
        ctrl.register_slot(slot);
        on_cleanup(move || ctrl.unregister_slot(slot_id));
        build_slot(ctrl, &cfg, slot)
    })
    .into_any_view()
}

fn build_slot(ctrl: VirtualListController, cfg: &RowsConfig, slot: SlotSignals) -> AnyView {
    let (axis, positioning) = (cfg.axis, cfg.positioning);
    let measure = cfg.auto_measure.then(|| {
        SlotMeasure::new(slot.binding, move |key: ItemKey, w, h| {
            let (index, load_state) = untrack(|| (slot.index.get(), slot.load_state.get()));
            ctrl.on_item_layout(index, key, slot.item_type, w, h, load_state, 0, |_| false);
        })
    });
    let rebound = measure.clone();
    let on_show = move |key: ItemKey| {
        ctrl.show_slot(slot, key);
        if let Some(measure) = &rebound {
            measure.rebound();
        }
    };

    let (lazy, render_item, render_placeholder) = (cfg.lazy, cfg.render_item, cfg.render_placeholder);
    let when_ready = move |ready: Rc<dyn Fn() -> AnyView>| {
        if !lazy {
            return ready();
        }
        Show::new(
            move || slot.load_state.get() == ItemLoadState::Loading,
            move || render_or_empty(render_placeholder, untrack(|| slot.index.get())),
        )
        .fallback(move || ready())
        .into_any_view()
    };
    let content = match (cfg.mode, cfg.render_recycled_item) {
        // The app's view stays mounted and follows the slot's signals.
        (RecycleMode::Recycled(pool), Some(render)) => {
            slot.binding.follow(pool.rebind, true, on_show);
            when_ready(Rc::new(move || render.render(slot.as_public())))
        }
        (mode, _) => slot.binding.content(
            mode,
            move |_| {
                when_ready(Rc::new(move || {
                    render_or_empty(render_item, untrack(|| slot.index.get()))
                }))
            },
            on_show,
        ),
    };

    let mut node = Node::new();
    if let Some(base) = cfg.base_id.clone() {
        node = match (cfg.mode, cfg.render_recycled_item) {
            (RecycleMode::Keyed, _) => {
                node.test_id(format!("{base}-item-{}", untrack(|| slot.key.get()).raw()))
            }
            (_, Some(_)) => node.test_id(format!("{base}-slot-{}", slot.slot_id.raw())),
            (_, None) => node.test_id(move || {
                slot.binding.shown.get().map_or_else(
                    || format!("{base}-pooled"),
                    |key| format!("{base}-item-{}", key.raw()),
                )
            }),
        };
    }
    node = node
        .with(build_item_aria_modifiers(
            &cfg.aria,
            slot.index.read_only(),
            ctrl.signals().item_count.read_only(),
            cfg.selected_read,
            Some(slot.active.read_only()),
        ))
        .style(move || item_wrapper_style(axis, positioning, slot));

    if let Some(measure) = measure {
        // A size on its way from before the last commit belongs to what was committed then.
        let state = move || (slot.active.get(), slot.binding.shown.get(), slot.load_state.get());
        let committed = Rc::new(Cell::new(untrack(state)));
        let committed_write = Rc::clone(&committed);
        node = node.with(table_effect(state, move |_, _, &now| committed_write.set(now)));
        node = node.on_resize(move |cx| {
            let ev = cx.event();
            let (w, h, now_ms) = (ev.width(), ev.height(), ev.timestamp().0 / 1_000);
            let current = untrack(state);
            if !current.0 || committed.get() != current {
                return;
            }
            let Some(key) = measure.sized(w, h) else {
                return;
            };
            let index = untrack(|| slot.index.get());
            ctrl.on_item_layout(index, key, slot.item_type, w, h, current.2, now_ms, |id| {
                cx.mark_post_dispatch(id)
            });
        });
    }

    if let Some(on_select) = cfg.on_select {
        let local_selected = cfg.local_selected;
        node = node.on_press(move |_| {
            if !untrack(|| slot.active.get()) {
                return;
            }
            // The item the user sees and presses, also while another one is due in this place.
            let index = untrack(|| slot.index.get());
            if untrack(|| local_selected.get()) != Some(index) {
                local_selected.set(Some(index));
            }
            let _ = on_select.try_call(index);
        });
    }

    node.child(content).into_any_view()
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
fn item_wrapper_style(axis: Axis, positioning: PositioningMode, slot: SlotSignals) -> TypedStyle {
    if !slot.active.get() {
        return TypedStyle::new().display(Display::None);
    }
    let main_offset = slot.main_offset.get();
    let cross_offset = slot.cross_offset.get();
    let cross_size = slot.cross_size.get();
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
    let main_size = slot.fixed_main_size.get().or_else(|| {
        let held = slot.held_main_size.get()?;
        s = core::mem::take(&mut s).overflow_clip();
        Some(held)
    });
    if let Some(px) = main_size {
        s = match axis {
            Axis::Vertical => s.height_px(px),
            Axis::Horizontal => s.width_px(px),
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
