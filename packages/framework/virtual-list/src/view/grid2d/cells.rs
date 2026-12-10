//! Scrollable body and frozen header/column/corner cell builders for [`super::VirtualGrid2D`].

use std::sync::Arc;

use nativeview_reactive::{Callback, LocalSignal, ReadSignal, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, Display, Interaction, Overflow, Position, Transform,
};
use nativeview_view::{
    AnyView, AriaProps, ForKeyed, IntoAnyView, ModifierList, Node, table_effect,
};

use crate::layout::{CellCoord, CellPin};
use crate::view::aria::AriaConfig;
use crate::view::grid2d::controller::VirtualGrid2DController;
use crate::view::grid2d::engine::CellSignals;

#[derive(Clone, Copy)]
pub(crate) struct CellRenderContext {
    pub ctrl: VirtualGrid2DController,
    pub render_cell: Option<Callback<(CellCoord, CellPin), AnyView>>,
    pub auto_measure_rows: bool,
    pub auto_measure_cols: bool,
    pub selected_read: Option<ReadSignal<Option<CellCoord>>>,
    pub local_selected: LocalSignal<Option<CellCoord>>,
    pub on_select_cell: Option<Callback<CellCoord>>,
}

pub(crate) fn build_cell_band(
    keys_sig: LocalSignal<Vec<CellCoord>>,
    ctx: CellRenderContext,
    aria: &AriaConfig,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let aria_cfg = aria.clone();
    ForKeyed::new(
        move || keys_sig.get(),
        move |coord: CellCoord| {
            let (rx, ry, rw, rh, pin) = ctx.ctrl.initial_cell_geometry(coord);
            let cell_sigs = CellSignals {
                x: LocalSignal::new(rx),
                y: LocalSignal::new(ry),
                width: LocalSignal::new(rw),
                height: LocalSignal::new(rh),
            };
            ctx.ctrl.register_cell(coord, cell_sigs);
            on_cleanup(move || ctx.ctrl.unregister_cell(coord));

            let content = match ctx.render_cell {
                Some(cb) => cb.call((coord, pin)),
                None => Node::new().into_any_view(),
            };

            let cell_aria = build_cell_aria(&aria_cfg, coord, pin, ctx.selected_read);
            let mut node = Node::new();
            if let Some(ref base) = base_id {
                node = node.test_id(format!("{base}-cell-{}-{}", coord.row, coord.col));
            }
            let auto_r = ctx.auto_measure_rows;
            let auto_c = ctx.auto_measure_cols;
            node = node.with(cell_aria).style(move || {
                let mut s = TypedStyle::new()
                    .position(Position::Absolute)
                    .inset_left_px(cell_sigs.x.get())
                    .inset_top_px(cell_sigs.y.get());
                if !auto_c {
                    s = s.width_px(cell_sigs.width.get());
                }
                if !auto_r {
                    s = s.height_px(cell_sigs.height.get());
                }
                s
            });

            if auto_r || auto_c {
                node = node.on_layout(move |cx| {
                    let ev = cx.event();
                    ctx.ctrl
                        .on_cell_layout(coord, ev.width(), ev.height(), auto_r, auto_c);
                });
            }

            if let Some(on_sel) = ctx.on_select_cell {
                node = node.on_press(move |_| {
                    if untrack(|| ctx.local_selected.get()) != Some(coord) {
                        ctx.local_selected.set(Some(coord));
                    }
                    let _ = on_sel.try_call(coord);
                });
            }

            node.child(content)
        },
    )
    .into_any_view()
}

pub(crate) fn build_frozen_overlays(
    ctx: CellRenderContext,
    aria: &AriaConfig,
    base_id: Option<Arc<str>>,
) -> AnyView {
    let signals = ctx.ctrl.signals();

    let fr_cells = build_cell_band(signals.frozen_row_keys, ctx, aria, base_id.clone());
    let fc_cells = build_cell_band(signals.frozen_col_keys, ctx, aria, base_id.clone());
    let corner_cells = build_cell_band(signals.frozen_corner_keys, ctx, aria, base_id.clone());

    // Frozen row overlay: pinned vertically at top, translated horizontally by `-scroll_x`.
    let fr_inner = Node::new()
        .style(TypedStyle::new().position(Position::Relative))
        .with(table_effect(
            move || -(signals.scroll_x.get() as f32),
            |tx, node, &tx_px| {
                tx.edit::<Transform>(node).translate_x(tx_px);
            },
        ))
        .child(fr_cells);
    let mut fr_band = Node::new();
    if let Some(ref base) = base_id {
        fr_band = fr_band.test_id(format!("{base}-frozen-rows"));
    }
    fr_band = fr_band
        .style(move || {
            let h = signals.frozen_rows_extent.get();
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .height_px(h)
                .overflow(Overflow::Hidden)
                .z_index(2);
            if h > 0.0 {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(fr_inner);

    // Frozen column overlay: pinned horizontally at left, translated vertically by `-scroll_y`.
    let fc_inner = Node::new()
        .style(TypedStyle::new().position(Position::Relative))
        .with(table_effect(
            move || -(signals.scroll_y.get() as f32),
            |tx, node, &ty_px| {
                tx.edit::<Transform>(node).translate_y(ty_px);
            },
        ))
        .child(fc_cells);
    let mut fc_band = Node::new();
    if let Some(ref base) = base_id {
        fc_band = fc_band.test_id(format!("{base}-frozen-cols"));
    }
    fc_band = fc_band
        .style(move || {
            let w = signals.frozen_cols_extent.get();
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .width_px(w)
                .overflow(Overflow::Hidden)
                .z_index(2);
            if w > 0.0 {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(fc_inner);

    // Frozen corner overlay: pinned on both axes above both bands.
    let mut corner_band = Node::new();
    if let Some(ref base) = base_id {
        corner_band = corner_band.test_id(format!("{base}-frozen-corner"));
    }
    corner_band = corner_band
        .style(move || {
            let w = signals.frozen_cols_extent.get();
            let h = signals.frozen_rows_extent.get();
            let base = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .width_px(w)
                .height_px(h)
                .overflow(Overflow::Hidden)
                .z_index(3);
            if w > 0.0 && h > 0.0 {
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
    coord: CellCoord,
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
                Some(if sel.get() == Some(coord) {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            });
        }
        mods.push(aria);
    }
    if let Some(sel) = selected_sig {
        mods.push(table_effect(
            move || {
                Some(if sel.get() == Some(coord) {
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
