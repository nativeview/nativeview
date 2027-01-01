//! The cells of a [`super::VirtualGrid2D`]: those that scroll, and the bands of those that stay in view.

use std::sync::Arc;

use nativeview_abi::FlexAlign;
use nativeview_accessibility::{AriaTableIndex, TableSemantics};
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Display, Interaction, PointerEvents, Position};
use nativeview_view::{
    AnyView, AriaProps, ForKeyed, IntoAnyView, ModifierList, Node, table_effect,
};

use crate::layout::{CellCoord, CellPin, InlineDirection};
use crate::recycle::SlotId;
use crate::view::aria::AriaConfig;
use crate::view::below_pinned;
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

/// Puts the cells of a band where they belong in the canvas.
///
/// A frozen band is a sticky box with its place in the canvas like all other cells. The host keeps it in view while it
/// scrolls: it is never a frame behind, it goes along when people pull the content past its end, and a finger or a wheel
/// on it scrolls the grid.
pub(crate) fn place_band(
    band: CellBand,
    ctx: CellRenderContext,
    cells: AnyView,
    base_id: Option<&Arc<str>>,
) -> AnyView {
    let (is_top, is_start, name) = match band {
        // Held cells have such a box already.
        CellBand::Body if ctx.ctrl.signals().placed.is_some() => return cells,
        CellBand::Body => {
            let canvas = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .pointer_events(PointerEvents::None);
            let mut body = Node::new();
            if let Some(base) = base_id {
                body = body.test_id(format!("{base}-body"));
            }
            return body.style(below_pinned(canvas)).child(cells).into_any_view();
        }
        CellBand::FrozenRow => (true, false, "rows"),
        CellBand::FrozenCol => (false, true, "cols"),
        CellBand::FrozenCorner => (true, true, "corner"),
    };
    let (ctrl, signals) = (ctx.ctrl, ctx.ctrl.signals());
    let is_rtl = ctrl.direction() == InlineDirection::Rtl;
    let mut frozen = Node::new();
    if let Some(base) = base_id {
        frozen = frozen.test_id(format!("{base}-frozen-{name}"));
    }
    let frozen = frozen
        .style(move || {
            let style = TypedStyle::new()
                .position(Position::Sticky)
                .flex_shrink(0.0)
                .pointer_events(PointerEvents::None)
                // The corner is over both others.
                .z_index(if is_top && is_start { 3 } else { 2 });
            let style = match (is_start, is_rtl) {
                (false, _) => style.width_pct(100.0),
                (true, false) => style.width_px(signals.frozen_cols_extent.get()).inset_left_px(0.0),
                (true, true) => style.width_px(signals.frozen_cols_extent.get()).inset_right_px(0.0),
            };
            if is_top {
                style.height_px(signals.frozen_rows_extent.get()).inset_top_px(0.0)
            } else {
                style.height_pct(100.0)
            }
        })
        .child(cells);
    // A sticky box stays inside the one around it, so that is the whole canvas after the padding.
    let start = if is_start { ctrl.padding_left_px() } else { 0.0 };
    Node::new()
        .style(move || {
            let style = TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(if is_top { ctrl.padding_top_px() } else { 0.0 })
                .inset_bottom_px(0.0)
                .inset_left_px(if is_rtl { 0.0 } else { start })
                .inset_right_px(if is_rtl { start } else { 0.0 })
                .flex_row()
                .align_items(FlexAlign::FlexStart)
                .pointer_events(PointerEvents::None);
            if signals.occupied[band as usize].get() { style } else { style.display(Display::None) }
        })
        .child(frozen)
        .into_any_view()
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
