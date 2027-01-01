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

/// The pinned headers of a list, on their [`shelf`].
pub(crate) fn pinned_headers(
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

    shelf(axis, direction, base_id, 1, move || placements_sig.with(|list| !list.is_empty()), items.into_any_view())
}

/// What pinned headers lie on: a box without extent that sticks to the start of
/// the scroller around it.
///
/// It is the first thing in the scroller, so a finger or a wheel on a header scrolls the list, and the host keeps the
/// headers in view while it scrolls.
pub(crate) fn shelf(
    axis: Axis,
    direction: InlineDirection,
    base_id: Option<&str>,
    z_index: i32,
    is_used: impl Fn() -> bool + 'static,
    headers: AnyView,
) -> AnyView {
    let mut shelf = Node::new();
    if let Some(id) = base_id {
        shelf = shelf.test_id(format!("{id}-sticky-overlay"));
    }
    shelf
        .style(move || {
            let style = TypedStyle::new()
                .position(Position::Sticky)
                .flex_shrink(0.0)
                .z_index(z_index)
                .pointer_events(PointerEvents::None);
            let style = match (axis, direction) {
                (Axis::Vertical, _) => style.width_pct(100.0).height_px(0.0).inset_top_px(0.0),
                (Axis::Horizontal, InlineDirection::Ltr) => style.height_pct(100.0).width_px(0.0).inset_left_px(0.0),
                (Axis::Horizontal, InlineDirection::Rtl) => style.height_pct(100.0).width_px(0.0).inset_right_px(0.0),
            };
            if is_used() { style } else { style.display(Display::None) }
        })
        .child(headers)
        .into_any_view()
}
