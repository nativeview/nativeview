//! Virtualized 2D grid component ([`VirtualGrid`]) built directly on [`RowHeights`] and
//! [`ForKeyed::range`].

use nativeview_abi::{ColorRgba, FlexAlign, InteractionEvent};
use nativeview_reactive::{
    batch, create_effect, untrack, Callback, LocalSignal, Memo, ReadSignal, Signal, StoredValue,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, OverflowAnchor, Scroll, ScrollAxes};
use nativeview_view::{
    component, table_effect, AnyView, AriaProps, ForKeyed, ModifierList, Node, OptProp,
    OptTextProp, Prop, ScrollProps,
};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

use super::engine::{clamp_scroll, sanitize_extent, HeightsRevision, RowHeights};
use super::grid_state::{compute_grid_handle_key, resolve_grid_row_heights};
use super::next_nonzero_seq;

#[derive(Debug, Clone, Copy, PartialEq)]
struct GridSyncState {
    last_revision: HeightsRevision,
    last_items: usize,
    last_cols: usize,
    last_viewport: f64,
    last_overscan: usize,
    last_prop_seq: u32,
}

/// Virtualized 2D scroll grid rendering only visible rows plus overscan via [`ForKeyed::range`],
/// supporting uniform or variable per-row heights, column gaps, ragged trailing rows, live
/// responsive column changes, and 2D keyboard navigation (`ArrowLeft`/`ArrowRight`/`ArrowUp`/
/// `ArrowDown`/`PageUp`/`PageDown`/`Home`/`End`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn VirtualGrid(
    item_count: Prop<usize>,
    columns: Prop<usize>,
    viewport_height: Prop<f32>,
    #[prop(into)] render_cell: Callback<(usize, ReadSignal<bool>), AnyView>,
    #[prop(default = 120u32)] row_height: Prop<u32>,
    #[prop(default)] row_heights: OptProp<RowHeights>,
    #[prop(default = 8.0f32)] column_gap: Prop<f32>,
    #[prop(default = 2usize)] overscan: Prop<usize>,
    #[prop(default)] initial_scroll_offset: f32,
    #[prop(default)] initial_selected: OptProp<usize>,
    #[prop(default)] scroll_to_offset: OptProp<f32>,
    #[prop(default)] scroll_seq: Prop<u32>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<usize>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl nativeview_view::View {
    let item_count = item_count.into_copy();
    let columns = columns.into_copy();
    let viewport_height = viewport_height.into_copy();
    let row_height = row_height.into_copy();
    let row_heights = row_heights.into_copy();
    let column_gap = column_gap.into_copy();
    let overscan = overscan.into_copy();
    let initial_selected = initial_selected.into_copy();
    let scroll_to_offset = scroll_to_offset.into_copy();
    let scroll_seq = scroll_seq.into_copy();
    let nv_style = nv_style.into_copy();

    let base_id: std::rc::Rc<str> = untrack(|| {
        test_id
            .get()
            .unwrap_or(std::borrow::Cow::Borrowed("nv-virtual-grid"))
            .as_ref()
            .into()
    });
    let top_spacer_id = format!("{base_id}-top-spacer");
    let bottom_spacer_id = format!("{base_id}-bottom-spacer");

    let resolved_heights = Memo::new(move || {
        let items = item_count.get();
        let cols = columns.get().max(1);
        let rh = row_height.get().max(1);
        row_heights.with(|custom| resolve_grid_row_heights(items, cols, rh, custom.as_ref()))
    });

    let (init_scroll, init_sel, init_req, init_sync) = untrack(|| {
        let items = item_count.get();
        let cols = columns.get().max(1);
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let ov = overscan.get();
        let seq = scroll_seq.get();
        let target = scroll_to_offset.get();
        let init_s = initial_selected.get();
        resolved_heights.with(|h| {
            let scroll = clamp_scroll(
                f64::from(target.unwrap_or(initial_scroll_offset)),
                h.total_height(),
                vp,
            );
            let req_seq = if seq != 0 || scroll > 0.0 { 1 } else { 0 };
            let req_y = (req_seq != 0).then_some(scroll as f32);
            let sel = init_s.and_then(|s| (items > 0).then(|| s.min(items - 1)));
            (
                scroll,
                sel,
                (req_y, req_seq),
                GridSyncState {
                    last_revision: h.revision(),
                    last_items: items,
                    last_cols: cols,
                    last_viewport: vp,
                    last_overscan: ov,
                    last_prop_seq: seq,
                },
            )
        })
    });

    let scroll_offset = Signal::new(init_scroll);
    let selected_item = LocalSignal::new(init_sel);
    let requested_scroll = LocalSignal::new(init_req);
    let sync_state = StoredValue::new(init_sync);

    create_effect(move || {
        let items = item_count.get();
        let cols = columns.get().max(1);
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let ov = overscan.get();
        let seq = scroll_seq.get();
        let target = scroll_to_offset.get();
        let init_s = initial_selected.get();
        let (cur_rev, total_h) = resolved_heights.with(|h| (h.revision(), h.total_height()));

        let update = sync_state.with_mut(|sync| {
            let geom_changed = sync.last_revision != cur_rev
                || sync.last_items != items
                || sync.last_cols != cols
                || (sync.last_viewport - vp).abs() > f64::EPSILON
                || sync.last_overscan != ov;
            if seq == 0 && sync.last_prop_seq != 0 {
                sync.last_prop_seq = 0;
            }
            let prop_jump = seq != 0 && seq != sync.last_prop_seq;
            if !geom_changed && !prop_jump {
                return None;
            }
            sync.last_revision = cur_rev;
            sync.last_items = items;
            sync.last_cols = cols;
            sync.last_viewport = vp;
            sync.last_overscan = ov;

            let cur_scroll = untrack(|| scroll_offset.get());
            let cur_sel = untrack(|| selected_item.get());
            let (cur_req_y, cur_req_seq) = untrack(|| requested_scroll.get());
            let mut next_scroll = clamp_scroll(cur_scroll, total_h, vp);
            let mut next_req_y = cur_req_y;
            let mut next_req_seq = cur_req_seq;

            if prop_jump {
                sync.last_prop_seq = seq;
                if let Some(t) = target {
                    next_scroll = clamp_scroll(f64::from(t), total_h, vp);
                    next_req_y = Some(next_scroll as f32);
                    next_req_seq = next_nonzero_seq(cur_req_seq);
                }
            }
            let clamped_sel = if prop_jump && init_s.is_some() {
                init_s.and_then(|s| (items > 0).then(|| s.min(items - 1)))
            } else {
                cur_sel.and_then(|s| (items > 0).then(|| s.min(items - 1)))
            };
            Some((cur_scroll, next_scroll, cur_sel, clamped_sel, (cur_req_y, cur_req_seq), (next_req_y, next_req_seq)))
        });

        if let Some((cur_scroll, next_scroll, cur_sel, clamped_sel, cur_req, next_req)) = update {
            batch(|| {
                if (next_scroll - cur_scroll).abs() > f64::EPSILON {
                    scroll_offset.set(next_scroll);
                }
                if clamped_sel != cur_sel {
                    selected_item.set(clamped_sel);
                }
                if next_req != cur_req {
                    requested_scroll.set(next_req);
                }
            });
        }
    });

    let slice_memo = Memo::new(move || {
        let vp = sanitize_extent(f64::from(viewport_height.get()));
        let ov = overscan.get();
        let off = scroll_offset.get();
        resolved_heights.with(|h| h.slice(off, vp, ov))
    });

    let row_base_id = base_id.clone();
    let rows = ForKeyed::range(
        move || {
            let s = slice_memo.get();
            s.start..s.end
        },
        move |row_idx| {
            let row_h = Memo::new(move || {
                resolved_heights.with(|h| if row_idx < h.len() { h.row_height(row_idx) } else { 0 })
            });
            let row_tid = format!("{row_base_id}-row-{row_idx}");
            let cell_base_id = row_base_id.clone();
            let pad_base_id = row_base_id.clone();

            let cells = ForKeyed::range(
                move || {
                    let cols = columns.get().max(1);
                    let total = item_count.get();
                    let start = row_idx.saturating_mul(cols).min(total);
                    let end = start.saturating_add(cols).min(total);
                    start..end
                },
                move |idx| {
                    let is_selected = Memo::new(move || selected_item.get() == Some(idx));
                    let cell_tid = format!("{cell_base_id}-cell-{idx}");
                    let content = render_cell.call((idx, is_selected.read_only()));

                    Node::new()
                        .test_id(cell_tid)
                        .with(AriaProps::new().role(AriaRole::GridCell).selected(move || {
                            Some(if is_selected.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }))
                        .with(InteractionProps::new().tab_index(move || {
                            Some(if is_selected.get() { 0i16 } else { -1i16 })
                        }))
                        .style(move || {
                            let theme = use_theme();
                            let sel = is_selected.get();
                            let bg = if sel {
                                theme.surface.subtle
                            } else {
                                ColorRgba::TRANSPARENT
                            };
                            with_pressable_states(
                                TypedStyle::new()
                                    .flex_1()
                                    .height_pct(100.0)
                                    .surface(TypedSurfaceStyle {
                                        background: bg,
                                        border_width: 1.0,
                                        border_color: if sel {
                                            theme.border.focus
                                        } else {
                                            ColorRgba::TRANSPARENT
                                        },
                                        border_radius: theme.radius.sm,
                                        opacity: 1.0,
                                        box_shadow: None,
                                    }),
                                &theme,
                                bg,
                                false,
                            )
                        })
                        .on_press(move |_| {
                            if untrack(|| selected_item.get()) != Some(idx) {
                                selected_item.set(Some(idx));
                            }
                            if let Some(handler) = on_select {
                                let _ = handler.try_call(idx);
                            }
                        })
                        .child(content)
                },
            );

            let trailing_pads = ForKeyed::range(
                move || {
                    let cols = columns.get().max(1);
                    let total = item_count.get();
                    let start = row_idx.saturating_mul(cols).min(total);
                    let end = start.saturating_add(cols).min(total);
                    let filled = end.saturating_sub(start);
                    let missing = if filled > 0 && filled < cols {
                        cols - filled
                    } else {
                        0
                    };
                    0..missing
                },
                move |pad_idx| {
                    Node::new()
                        .test_id(format!("{pad_base_id}-pad-{row_idx}-{pad_idx}"))
                        .style(TypedStyle::new().flex_1().height_pct(100.0))
                },
            );

            Node::new()
                .test_id(row_tid)
                .with(AriaProps::new().role(AriaRole::Row))
                .style(move || {
                    let gap = column_gap.get().max(0.0);
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(row_h.get() as f32)
                        .flex_shrink(0.0)
                        .flex_row()
                        .align_items(FlexAlign::Stretch)
                        .gap(gap)
                })
                .child((cells, trailing_pads))
        },
    );

    let top_spacer = Node::new().test_id(top_spacer_id).style(move || {
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(slice_memo.with(|s| s.top_spacer_px as f32))
            .flex_shrink(0.0)
    });
    let bottom_spacer = Node::new().test_id(bottom_spacer_id).style(move || {
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(slice_memo.with(|s| s.bottom_spacer_px as f32))
            .flex_shrink(0.0)
    });

    Node::new()
        .test_id(base_id.to_string())
        .with(InteractionProps::new().tab_index(Some(0i16)))
        .with(AriaProps::new().role(AriaRole::Grid).label(accessibility_label))
        .with(ScrollProps::new().axes(ScrollAxes::Vertical).overflow_anchor(OverflowAnchor::None))
        .with(table_effect(
            move || requested_scroll.get(),
            |tx, node, &(req_y, req_seq)| {
                tx.edit::<Scroll>(node)
                    .requested_scroll_y(req_y)
                    .requested_scroll_seq(req_seq);
            },
        ))
        .with(with)
        .style(move || {
            let theme = use_theme();
            let vp = sanitize_extent(f64::from(viewport_height.get()));
            let base = TypedStyle::new()
                .width_pct(100.0)
                .height_px(vp.max(1.0) as f32)
                .flex_col()
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                });
            nv_style
                .with(|extra| base.merge_opt(extra.as_ref()))
                .overflow_anchor(OverflowAnchor::None)
        })
        .on_scroll(move |cx| {
            let y = f64::from(cx.event().y());
            let vp = untrack(|| sanitize_extent(f64::from(viewport_height.get())));
            let next = untrack(|| resolved_heights.with(|h| clamp_scroll(y, h.total_height(), vp)));
            if (untrack(|| scroll_offset.get()) - next).abs() > f64::EPSILON {
                scroll_offset.set(next);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let outcome = untrack(|| {
                let cur_scroll = scroll_offset.get();
                let cur_sel = selected_item.get();
                let vp = sanitize_extent(f64::from(viewport_height.get()));
                let items = item_count.get();
                let cols = columns.get().max(1);
                resolved_heights.with(|h| {
                    compute_grid_handle_key(h, items, cols, cur_scroll, vp, cur_sel, cx.event().key())
                })
            });
            if let Some((next_idx, next_scroll)) = outcome {
                batch(|| {
                    selected_item.set(Some(next_idx));
                    if (untrack(|| scroll_offset.get()) - next_scroll).abs() > f64::EPSILON {
                        scroll_offset.set(next_scroll);
                        let (_, cur_seq) = untrack(|| requested_scroll.get());
                        requested_scroll.set((Some(next_scroll as f32), next_nonzero_seq(cur_seq)));
                    }
                });
                if let Some(handler) = on_select {
                    let _ = handler.try_call(next_idx);
                }
            }
        })
        .child((top_spacer, rows, bottom_spacer))
}
