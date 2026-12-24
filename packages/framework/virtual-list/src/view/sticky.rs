//! Sticky header overlay rendering for [`StickyMode::Push`] and [`StickyMode::Stack`],
//! supporting both vertical and horizontal axes and LTR/RTL directions.

use std::sync::Arc;

use nativeview_reactive::{Callback, Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Display, PointerEvents, Position, Transform};
use nativeview_view::{AnyView, ForKeyed, IntoAnyView, Node, table_effect};

use crate::estimator::ItemKey;
use crate::layout::{Axis, InlineDirection};
use crate::px::PX16_SCALE;
use crate::sticky::{StickyHeaderPlacement, StickySpec};
use crate::view::controller::VirtualListController;

/// Converts a sorted slice of flat section header indices into [`StickySpec`] entries at
/// nesting level `0`.
pub fn sticky_specs_from_indices(indices: &[usize]) -> Arc<[StickySpec]> {
    indices
        .iter()
        .map(|&index| StickySpec { index, level: 0 })
        .collect::<Vec<_>>()
        .into()
}

/// Builds the positioned sticky header overlay node rendered above the scroll container.
pub(crate) fn build_sticky_overlay(
    controller: VirtualListController,
    render_sticky: Callback<StickyHeaderPlacement, AnyView>,
    base_id: Option<&str>,
) -> AnyView {
    let cfg = controller.config();
    let axis = cfg.axis;
    let direction = cfg.direction;
    let signals = controller.signals();
    let placements_sig = signals.sticky_placements;
    let scroll_px16_sig = signals.sticky_scroll_px16;

    let pinned_keys = Memo::new(move || {
        placements_sig.with(|list| list.iter().map(|p| p.key).collect::<Vec<ItemKey>>())
    });

    let overlay_tid = base_id.map(|id| format!("{id}-sticky-overlay"));
    let item_base_id: Option<Arc<str>> = base_id.map(Arc::from);

    let items = ForKeyed::new(
        move || pinned_keys.get(),
        move |key| {
            let placement_memo = Memo::new(move || {
                placements_sig.with(|list| list.iter().copied().find(|p| p.key == key))
            });
            let initial_placement = untrack(|| placement_memo.get()).unwrap_or(
                StickyHeaderPlacement {
                    index: 0,
                    key,
                    main_offset_px16: crate::px::Px16Sum::ZERO,
                    pinned_offset_px16: crate::px::Px16Sum::ZERO,
                    main_size_px16: crate::px::Px16::ZERO,
                    pushed_by_px16: crate::px::Px16::ZERO,
                    is_pinned: false,
                    stack_depth: 0,
                },
            );
            let content = render_sticky.render(initial_placement);
            let mut node = Node::new();
            if let Some(ref base) = item_base_id {
                node = node.test_id(format!("{base}-sticky-{}", key.raw()));
            }
            node.style(move || {
                let p = placement_memo.get();
                let base = match axis {
                    Axis::Vertical => TypedStyle::new()
                        .position(Position::Absolute)
                        .inset_top_px(0.0)
                        .inset_left_px(0.0)
                        .inset_right_px(0.0),
                    Axis::Horizontal => match direction {
                        InlineDirection::Ltr => TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .inset_left_px(0.0),
                        InlineDirection::Rtl => TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .inset_right_px(0.0),
                    },
                };
                match p {
                    Some(pl) => {
                        let depth_z = 1i32.saturating_add(i32::from(pl.stack_depth));
                        base.z_index(depth_z).pointer_events(PointerEvents::Auto)
                    }
                    None => base.display(Display::None),
                }
            })
            .with(table_effect(
                move || {
                    let Some(pl) = placement_memo.get() else {
                        return 0.0f32;
                    };
                    let scroll_px16 = scroll_px16_sig.get();
                    (pl.pinned_offset_px16.signed_diff(scroll_px16) as f32) / (PX16_SCALE as f32)
                },
                move |tx, node, &rel| match axis {
                    Axis::Vertical => {
                        tx.edit::<Transform>(node).translate_y(rel);
                    }
                    Axis::Horizontal => {
                        let tx_val = match direction {
                            InlineDirection::Ltr => rel,
                            InlineDirection::Rtl => -rel,
                        };
                        tx.edit::<Transform>(node).translate_x(tx_val);
                    }
                },
            ))
            .child(content)
        },
    );

    let mut overlay = Node::new();
    if let Some(tid) = overlay_tid {
        overlay = overlay.test_id(tid);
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
                .z_index(1)
                .pointer_events(PointerEvents::None);
            if has_any {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(items)
        .into_any_view()
}
