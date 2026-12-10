//! Positioned canvas box/item views and Push/Stack sticky overlay builders for
//! [`super::SliverScrollView`].

use std::sync::Arc;

use nativeview_reactive::{LocalSignal, Memo, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, PointerEvents, Position, Transform};
use nativeview_view::{AnyView, ForKeyed, IntoAnyView, Node, table_effect};

use crate::estimator::ItemKey;
use crate::layout::{Axis, InlineDirection};
use crate::sliver::SliverStickyPlacement;
use crate::view::sliver::controller::SliverController;
use crate::view::sliver::engine::{BoxSliverSignals, SliverItemKey, SliverItemSignals};

pub(crate) fn build_sliver_boxes(
    ctrl: SliverController,
    axis: Axis,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let signals = ctrl.signals();
    ForKeyed::new(
        move || signals.box_keys.get(),
        move |sliver_key: ItemKey| {
            let (off, fixed, pinned, auto_measure) = ctrl.initial_box_info(sliver_key);
            let box_sigs = BoxSliverSignals {
                main_offset: LocalSignal::new(off),
                fixed_extent: LocalSignal::new(fixed),
                is_pinned: LocalSignal::new(pinned),
            };
            ctrl.register_box(sliver_key, box_sigs);
            on_cleanup(move || ctrl.unregister_box(sliver_key));

            let content = ctrl.render_box_view(sliver_key);
            let mut node = Node::new();
            if let Some(ref base) = base_id {
                node = node.test_id(format!("{base}-sliver-box-{}", sliver_key.raw()));
            }
            node = node.style(move || {
                let main_off = box_sigs.main_offset.get();
                let mut s = match axis {
                    Axis::Vertical => TypedStyle::new()
                        .position(Position::Absolute)
                        .inset_top_px(main_off)
                        .inset_left_px(0.0)
                        .width_pct(100.0),
                    Axis::Horizontal => TypedStyle::new()
                        .position(Position::Absolute)
                        .inset_left_px(main_off)
                        .inset_top_px(0.0)
                        .height_pct(100.0),
                };
                if let Some(ext) = box_sigs.fixed_extent.get() {
                    s = match axis {
                        Axis::Vertical => s.height_px(ext),
                        Axis::Horizontal => s.width_px(ext),
                    };
                }
                if box_sigs.is_pinned.get() {
                    s = s.opacity(0.0).pointer_events(PointerEvents::None);
                }
                s
            });

            if auto_measure {
                node = node.on_resize(move |cx| {
                    let (w, h) = (cx.event().width(), cx.event().height());
                    ctrl.on_box_layout(sliver_key, w, h, |id| cx.mark_post_dispatch(id));
                });
            }

            node.child(content)
        },
    )
    .into_any_view()
}

pub(crate) fn build_sliver_items(
    ctrl: SliverController,
    axis: Axis,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let signals = ctrl.signals();
    ForKeyed::new(
        move || signals.item_keys.get(),
        move |key: SliverItemKey| {
            let (s_idx, i_idx, item_type, main_off, cross_off, cross_sz, fixed_main) =
                ctrl.initial_item_info(key);
            let item_sigs = SliverItemSignals {
                sliver_index: LocalSignal::new(s_idx),
                item_index: LocalSignal::new(i_idx),
                item_type,
                main_offset: LocalSignal::new(main_off),
                cross_offset: LocalSignal::new(cross_off),
                cross_size: LocalSignal::new(cross_sz),
                fixed_main_size: LocalSignal::new(fixed_main),
            };
            ctrl.register_item(key, item_sigs);
            on_cleanup(move || ctrl.unregister_item(key));

            let content = ctrl.render_item_view(s_idx, i_idx);
            let mut node = Node::new();
            if let Some(ref base) = base_id {
                node = node.test_id(format!(
                    "{base}-sliver-{}-item-{}",
                    key.sliver_key.raw(),
                    key.item_key.raw()
                ));
            }
            node = node.style(move || {
                let m_off = item_sigs.main_offset.get();
                let c_off = item_sigs.cross_offset.get();
                let c_sz = item_sigs.cross_size.get();
                let mut s = match axis {
                    Axis::Vertical => {
                        let base = TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_top_px(m_off)
                            .inset_left_px(c_off);
                        if c_sz.is_finite() && c_sz > 0.0 {
                            base.width_px(c_sz)
                        } else {
                            base.width_pct(100.0)
                        }
                    }
                    Axis::Horizontal => {
                        let base = TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_left_px(m_off)
                            .inset_top_px(c_off);
                        if c_sz.is_finite() && c_sz > 0.0 {
                            base.height_px(c_sz)
                        } else {
                            base.height_pct(100.0)
                        }
                    }
                };
                if let Some(fixed) = item_sigs.fixed_main_size.get() {
                    s = match axis {
                        Axis::Vertical => s.height_px(fixed),
                        Axis::Horizontal => s.width_px(fixed),
                    };
                }
                s
            });

            if fixed_main.is_none() {
                node = node.on_resize(move |cx| {
                    let (w, h) = (cx.event().width(), cx.event().height());
                    let cur_s = untrack(|| item_sigs.sliver_index.get());
                    let cur_i = untrack(|| item_sigs.item_index.get());
                    ctrl.on_item_layout(
                        cur_s,
                        cur_i,
                        key.item_key,
                        item_sigs.item_type,
                        w,
                        h,
                        |id| cx.mark_post_dispatch(id),
                    );
                });
            }

            node.child(content)
        },
    )
    .into_any_view()
}

pub(crate) fn build_sliver_sticky_overlay(
    ctrl: SliverController,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let cfg = ctrl.config();
    let axis = cfg.axis;
    let direction = cfg.direction;
    let placements_sig = ctrl.signals().sticky_placements;

    let pinned_keys = Memo::new(move || {
        placements_sig.with(|list| list.iter().map(|p| p.sliver_key).collect::<Vec<ItemKey>>())
    });

    let item_base_id = base_id.clone();
    let headers = ForKeyed::new(
        move || pinned_keys.get(),
        move |sliver_key: ItemKey| {
            let placement_memo = Memo::new(move || {
                placements_sig
                    .with(|list| list.iter().copied().find(|p| p.sliver_key == sliver_key))
            });
            let init_placement =
                untrack(|| placement_memo.get()).unwrap_or(SliverStickyPlacement {
                    sliver_index: 0,
                    sliver_key,
                    natural_offset_px16: crate::px::Px16Sum::ZERO,
                    pinned_offset_px16: crate::px::Px16Sum::ZERO,
                    extent_px16: crate::px::Px16::ZERO,
                    pushed_by_px16: crate::px::Px16::ZERO,
                    translate_offset_px16: 0,
                    is_pinned: true,
                    level: 0,
                    stack_depth: 0,
                });
            let is_fixed = ctrl.is_sticky_fixed_extent(sliver_key);
            let content = ctrl.render_sticky_overlay_view(init_placement);
            let mut node = Node::new();
            if let Some(ref base) = item_base_id {
                node = node.test_id(format!("{base}-sticky-{}", sliver_key.raw()));
            }
            node.style(move || {
                let p = placement_memo.get();
                let mut base = match axis {
                    Axis::Vertical => TypedStyle::new()
                        .position(Position::Absolute)
                        .inset_top_px(0.0)
                        .inset_left_px(0.0)
                        .inset_right_px(0.0)
                        .pointer_events(PointerEvents::Auto),
                    Axis::Horizontal => match direction {
                        InlineDirection::Ltr => TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .inset_left_px(0.0)
                            .pointer_events(PointerEvents::Auto),
                        InlineDirection::Rtl => TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .inset_right_px(0.0)
                            .pointer_events(PointerEvents::Auto),
                    },
                };
                match p {
                    Some(pl) => {
                        if is_fixed && pl.extent_px16.raw() > 0 {
                            let ext = pl.extent_px16.to_f32();
                            base = match axis {
                                Axis::Vertical => base.height_px(ext),
                                Axis::Horizontal => base.width_px(ext),
                            };
                        }
                        // Shallower headers (`stack_depth = 0`) stay above deeper nested headers so
                        // pushed sub-headers slide underneath their enclosing parent header.
                        let z = 32i32.saturating_sub(i32::from(pl.stack_depth)).max(2);
                        base.z_index(z)
                    }
                    None => base.display(Display::None),
                }
            })
            .with(table_effect(
                move || {
                    placement_memo
                        .get()
                        .map_or(0.0f32, |pl| pl.translate_offset_px16 as f32 / 16.0)
                },
                move |tx, node, &rel| match axis {
                    Axis::Vertical => {
                        tx.edit::<Transform>(node).translate_y(rel);
                    }
                    Axis::Horizontal => {
                        let tx_px = match direction {
                            InlineDirection::Ltr => rel,
                            InlineDirection::Rtl => -rel,
                        };
                        tx.edit::<Transform>(node).translate_x(tx_px);
                    }
                },
            ))
            .child(content)
        },
    );

    let mut overlay = Node::new();
    if let Some(ref base) = base_id {
        overlay = overlay.test_id(format!("{base}-sticky-overlay"));
    }
    overlay
        .style(move || {
            let has_any = placements_sig.with(|l| !l.is_empty());
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .z_index(2)
                .pointer_events(PointerEvents::None);
            if has_any {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(headers)
        .into_any_view()
}
