//! Scrollable body and frozen header/column/corner cell builders for [`super::VirtualGrid2D`].

use std::sync::Arc;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_accessibility::{AriaTableIndex, TableSemantics};
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, Display, Interaction, Overflow, PointerEvents, Position, Transform,
};
use nativeview_view::{
    AnyView, AriaProps, ForKeyed, IntoAnyView, ModifierList, Node, table_effect,
};

use crate::layout::{CellCoord, CellPin, InlineDirection};
use crate::recycle::SlotId;
use crate::view::aria::AriaConfig;
use crate::view::grid2d::controller::VirtualGrid2DController;
use crate::view::grid2d::engine::{CellBand, CellSignals};
use crate::view::grid2d::rows::CellSlot;
use crate::view::measure::{LayoutMark, measured};
use crate::view::recycled::RecycledCell;
use crate::view::slot::{SlotBinding, SlotContent};

#[derive(Clone, Copy)]
pub(crate) struct CellRenderContext {
    pub ctrl: VirtualGrid2DController,
    pub render_cell: Option<Callback<(CellCoord, CellPin), AnyView>>,
    pub render_recycled_cell: Option<Callback<RecycledCell, AnyView>>,
    pub render_placeholder: Option<Callback<(CellCoord, CellPin), AnyView>>,
    pub auto_measure_rows: bool,
    pub auto_measure_from_row: usize,
    pub auto_measure_cols: bool,
    /// Set when rows or columns are measured.
    pub measure: Option<LayoutMark>,
    pub selected_read: Option<ReadSignal<Option<CellCoord>>>,
    pub local_selected: LocalSignal<Option<CellCoord>>,
    pub on_select_cell: Option<Callback<CellCoord>>,
    pub on_row_measured: Option<Callback<(usize, f32)>>,
    /// Rows name their cells, so these need ids.
    pub has_rows: bool,
}

pub(crate) fn build_cell_band(
    band: CellBand,
    ctx: CellRenderContext,
    aria: &AriaConfig,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let aria = aria.clone();
    let order = ctx.ctrl.signals().slot_orders[band as usize];
    ForKeyed::from_signal(order.read_only(), move |id: SlotId| {
        let slot = ctx.ctrl.initial_cell(band, id);
        ctx.ctrl.register_cell(band, id, slot);
        on_cleanup(move || ctx.ctrl.unregister_cell(band, id));
        let name = base_id.as_ref().filter(|_| ctx.has_rows).map(|base| {
            let mut name = String::new();
            CellSlot { band, id }.write_name(base, &mut name);
            name
        });
        build_cell(band, slot, ctx, &aria, base_id.as_ref(), name)
    })
    .into_any_view()
}

fn build_cell(
    band: CellBand,
    slot: CellSignals,
    ctx: CellRenderContext,
    aria: &AriaConfig,
    base_id: Option<&Arc<str>>,
    name: Option<String>,
) -> AnyView {
    let measures = move |cell: CellCoord| {
        (ctx.auto_measure_rows && cell.row >= ctx.auto_measure_from_row, ctx.auto_measure_cols)
    };
    let on_show = move |_, waits: bool| {
        if !waits {
            slot.stale.set(false);
        }
    };
    let content = match ctx.render_recycled_cell {
        Some(render) => {
            slot.binding.follow(ctx.ctrl.row_content(), true, |_| false, on_show);
            render.render(RecycledCell {
                cell: slot.binding.shown.read_only(),
                pin: band.pin(),
                assigned: slot.binding.assigned.read_only(),
            })
        }
        None => slot.binding.content(SlotContent {
            mode: ctx.ctrl.row_content(),
            render: move |cell| match ctx.render_cell {
                Some(cb) => cb.render((cell, band.pin())),
                None => Node::new().into_any_view(),
            },
            placeholder: move |cell| match ctx.render_placeholder {
                Some(cb) => cb.render((cell, band.pin())),
                None => Node::new().into_any_view(),
            },
            has_placeholder: move |_| ctx.render_placeholder.is_some(),
            on_show,
        }),
    };

    let mut node = Node::new();
    if let Some(name) = name {
        node = node.debug_id(name);
    }
    // Recycled content names itself: its slot says nothing about which cell it shows.
    if let Some(base) = base_id.cloned().filter(|_| ctx.render_recycled_cell.is_none()) {
        node = node.test_id(move || {
            slot.binding.presented().map_or_else(
                || format!("{base}-pooled"),
                |cell| format!("{base}-cell-{}-{}", cell.row, cell.col),
            )
        });
    }
    node = node
        .with(build_cell_aria(aria, slot.binding, band.pin(), ctx.selected_read))
        .style(move || {
            let Some(cell) = slot.binding.assigned.get() else {
                return TypedStyle::new().display(Display::None);
            };
            let (auto_r, auto_c) = measures(cell);
            // A slot of fixed size looks the same whatever it shows.
            let stale = (auto_r || auto_c) && slot.stale.get();
            let mut s = TypedStyle::new()
                .position(Position::Absolute)
                .inset_left_px(slot.x.get())
                .inset_top_px(slot.y.get())
                .flex_col()
                .align_items(FlexAlign::Stretch)
                .pointer_events(PointerEvents::Auto);
            if stale {
                s = s.overflow_clip();
            }
            s = if auto_c && !stale {
                s.min_width_px(slot.width.get())
            } else {
                s.width_px(slot.width.get())
            };
            if auto_r && !stale {
                s.min_height_px(slot.height.get())
            } else {
                s.height_px(slot.height.get())
            }
        });

    if let Some(mark) = ctx.measure {
        let subject = move || {
            slot.binding.settled().filter(|&cell| {
                let (rows, cols) = measures(cell);
                rows || cols
            })
        };
        node = measured(node, mark, subject, move |&cell, size| {
            let (rows, cols) = measures(cell);
            let (w, h) = (size.width, size.height);
            let hook = |id| size.mark_post_dispatch(id);
            if let Some(measured_h) = ctx.ctrl.on_cell_layout(cell, w, h, rows, cols, hook)
                && let Some(cb) = ctx.on_row_measured
            {
                let _ = cb.try_call((cell.row, measured_h));
            }
        });
    }

    if let Some(on_select) = ctx.on_select_cell {
        node = node.on_press(move |_| {
            // The cell the user sees and presses, also while another one is due in this place.
            let Some(cell) = untrack(|| slot.binding.presented()) else {
                return;
            };
            if untrack(|| ctx.local_selected.get()) != Some(cell) {
                ctx.local_selected.set(Some(cell));
            }
            let _ = on_select.try_call(cell);
        });
    }

    node.child(content).into_any_view()
}

/// Scrolls the grid when a wheel turns over its frozen cells. They lie beside the scroller, so the host does not.
fn scrolls_by_wheel(band: Node, ctrl: VirtualGrid2DController) -> Node {
    band.on_pointer(InteractionEvent::Wheel, move |cx| {
        let ev = cx.event();
        // With one of these keys, people zoom.
        if ev.ctrl() || ev.meta() {
            return;
        }
        let dx = if ctrl.direction() == InlineDirection::Rtl { -ev.delta_x() } else { ev.delta_x() };
        let offset = || untrack(|| (ctrl.scroll_x().get(), ctrl.scroll_y().get()));
        let before = offset();
        ctrl.scroll_to_offset(before.0 + f64::from(dx), before.1 + f64::from(ev.delta_y()));
        // At the end, whatever is around the grid scrolls on.
        if offset() != before {
            cx.prevent_default();
        }
    })
}

pub(crate) fn build_frozen_overlays(
    ctx: CellRenderContext,
    aria: &AriaConfig,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let signals = ctx.ctrl.signals();
    let pad_t = ctx.ctrl.padding_top_px();
    let pad_l = ctx.ctrl.padding_left_px();
    let is_rtl = ctx.ctrl.direction() == InlineDirection::Rtl;

    let fr_cells = build_cell_band(
        CellBand::FrozenRow,
        ctx,
        aria,
        base_id.clone(),
    );
    let fc_cells = build_cell_band(
        CellBand::FrozenCol,
        ctx,
        aria,
        base_id.clone(),
    );
    let corner_cells = build_cell_band(
        CellBand::FrozenCorner,
        ctx,
        aria,
        base_id.clone(),
    );

    // Frozen row overlay: pinned vertically at top, clipped past frozen columns so scrolled
    // headers never bleed behind the corner.
    let fr_inner = Node::new()
        .style(
            TypedStyle::new()
                .position(Position::Relative)
                .width_pct(100.0)
                .height_pct(100.0)
                .pointer_events(PointerEvents::None),
        )
        .with(table_effect(
            move || {
                let sx = signals.scroll_x.get() as f32;
                if is_rtl {
                    let vp_w = signals.viewport_width.get();
                    if vp_w > 0.0 {
                        (signals.scroll_x.get() - signals.total_width.get() + f64::from(vp_w))
                            as f32
                    } else {
                        0.0
                    }
                } else {
                    let fc_ext = signals.frozen_cols_extent.get();
                    let clip_left = if fc_ext > 0.0 {
                        (pad_l - sx).max(0.0) + fc_ext
                    } else {
                        0.0
                    };
                    -(sx + clip_left)
                }
            },
            |tx, node, &tx_px| {
                tx.edit::<Transform>(node).translate_x(tx_px);
            },
        ))
        .child(fr_cells);
    let mut fr_band = scrolls_by_wheel(Node::new(), ctx.ctrl);
    if let Some(ref base) = base_id {
        fr_band = fr_band.test_id(format!("{base}-frozen-rows"));
    }
    fr_band = fr_band
        .style(move || {
            let h = signals.frozen_rows_extent.get();
            let fc_ext = signals.frozen_cols_extent.get();
            let sx = signals.scroll_x.get() as f32;
            let sy = signals.scroll_y.get() as f32;
            let vp_w = signals.viewport_width.get();
            let has_fr = signals.occupied[CellBand::FrozenRow as usize].get();
            let band_top = (pad_t - sy).max(0.0);
            let clip_start = if fc_ext > 0.0 {
                (pad_l - sx).max(0.0) + fc_ext
            } else {
                0.0
            };
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(band_top)
                .inset_left_px(if is_rtl { 0.0 } else { clip_start })
                .inset_right_px(if is_rtl { clip_start } else { 0.0 })
                .height_px(h)
                .overflow(Overflow::Clip)
                .z_index(2)
                .pointer_events(PointerEvents::None);
            if h > 0.0 && has_fr && (vp_w <= 0.0 || clip_start < vp_w) {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(fr_inner);

    // Frozen column overlay: pinned horizontally at inline-start (left in LTR, right in RTL),
    // clipped below frozen rows so scrolled columns never bleed behind the corner, translated
    // vertically by `-(scroll_y + clip_top)`.
    let fc_inner = Node::new()
        .style(
            TypedStyle::new()
                .position(Position::Relative)
                .width_pct(100.0)
                .height_pct(100.0)
                .pointer_events(PointerEvents::None),
        )
        .with(table_effect(
            move || {
                let sy = signals.scroll_y.get() as f32;
                let fr_ext = signals.frozen_rows_extent.get();
                let clip_top = if fr_ext > 0.0 {
                    (pad_t - sy).max(0.0) + fr_ext
                } else {
                    0.0
                };
                -(sy + clip_top)
            },
            |tx, node, &ty_px| {
                tx.edit::<Transform>(node).translate_y(ty_px);
            },
        ))
        .child(fc_cells);
    let mut fc_band = scrolls_by_wheel(Node::new(), ctx.ctrl);
    if let Some(ref base) = base_id {
        fc_band = fc_band.test_id(format!("{base}-frozen-cols"));
    }
    fc_band = fc_band
        .style(move || {
            let w = signals.frozen_cols_extent.get();
            let fr_ext = signals.frozen_rows_extent.get();
            let sx = signals.scroll_x.get() as f32;
            let sy = signals.scroll_y.get() as f32;
            let vp_h = signals.viewport_height.get();
            let has_fc = signals.occupied[CellBand::FrozenCol as usize].get();
            let band_start = (pad_l - sx).max(0.0);
            let clip_top = if fr_ext > 0.0 {
                (pad_t - sy).max(0.0) + fr_ext
            } else {
                0.0
            };
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(clip_top)
                .inset_bottom_px(0.0)
                .width_px(w)
                .overflow(Overflow::Clip)
                .z_index(2)
                .pointer_events(PointerEvents::None);
            let base = if is_rtl {
                base.inset_right_px(band_start)
            } else {
                base.inset_left_px(band_start)
            };
            if w > 0.0 && has_fc && (vp_h <= 0.0 || clip_top < vp_h) {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(fc_inner);

    // Frozen corner overlay: pinned on both axes above both bands.
    let mut corner_band = scrolls_by_wheel(Node::new(), ctx.ctrl);
    if let Some(ref base) = base_id {
        corner_band = corner_band.test_id(format!("{base}-frozen-corner"));
    }
    corner_band = corner_band
        .style(move || {
            let w = signals.frozen_cols_extent.get();
            let h = signals.frozen_rows_extent.get();
            let sx = signals.scroll_x.get() as f32;
            let sy = signals.scroll_y.get() as f32;
            let has_corner = signals.occupied[CellBand::FrozenCorner as usize].get();
            let band_top = (pad_t - sy).max(0.0);
            let band_start = (pad_l - sx).max(0.0);
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(band_top)
                .width_px(w)
                .height_px(h)
                .overflow(Overflow::Clip)
                .z_index(3)
                .pointer_events(PointerEvents::None);
            let base = if is_rtl {
                base.inset_right_px(band_start)
            } else {
                base.inset_left_px(band_start)
            };
            if w > 0.0 && h > 0.0 && has_corner {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(corner_cells);

    (fr_band, fc_band, corner_band).into_any_view()
}

fn build_cell_aria(
    config: &AriaConfig,
    binding: SlotBinding<CellCoord>,
    pin: CellPin,
    selected_sig: Option<ReadSignal<Option<CellCoord>>>,
) -> ModifierList {
    let mut mods = ModifierList::new();
    let role = config.item_role.map(|r| match pin {
        CellPin::FrozenRow if r == AriaRole::GridCell => AriaRole::ColumnHeader,
        CellPin::FrozenCol if r == AriaRole::GridCell => AriaRole::RowHeader,
        _ => r,
    });
    if let Some(item_role) = role {
        let mut aria = AriaProps::new().role(item_role);
        if let Some(sel) = selected_sig
            && matches!(item_role, AriaRole::GridCell | AriaRole::Option)
        {
            aria = aria.selected(move || {
                Some(if sel.get().is_some_and(|cell| binding.presented() == Some(cell)) {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            });
        }
        mods.push(aria);
        // Only some of all cells are there, so each one says which it is.
        if matches!(item_role, AriaRole::GridCell | AriaRole::ColumnHeader | AriaRole::RowHeader) {
            mods.push(table_effect(
                move || binding.presented().map_or((0, 0), |cell| (cell.row + 1, cell.col + 1)),
                |tx, node, (row, col): &(usize, usize)| {
                    tx.edit::<TableSemantics>(node)
                        .row_index(AriaTableIndex(*row as u32))
                        .col_index(AriaTableIndex(*col as u32));
                },
            ));
        }
    }
    if let Some(sel) = selected_sig {
        mods.push(table_effect(
            move || {
                Some(if sel.get().is_some_and(|cell| binding.presented() == Some(cell)) {
                    0i16
                } else {
                    -1i16
                })
            },
            |tx, node, &tab_idx| {
                tx.edit::<Interaction>(node).tab_index(tab_idx);
            },
        ));
    }
    mods
}
