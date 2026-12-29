//! The header: what a column holds, how the table is sorted, and the edge that makes a column wider.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, InteractionEvent};
use nativeview_accessibility::{AriaSortDirection, TableSemantics};
use nativeview_collection_view::prelude::{Field, Order};
use nativeview_reactive::{LocalSignal, Memo, StoredValue, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaHasPopup, AriaRole, CursorKind};
use nativeview_tables::{StylePatchExt, TouchAction};
use nativeview_view::{AriaProps, IntoAnyView, KeyedRemount, Node, Show, Text, View, table_effect};
use nativeview_virtual_list::RecycledCell;

use super::boxes::cell_box;
use super::pointer::{Drag, Grip};
use super::{Sheet, counted, size};
use crate::IconSize;
use crate::components::collection::{Phrase, cell};
use crate::components::collection::parts as shared;
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::components::primitives::icon::Icon;
use crate::theme::use_theme;

/// How wide the edge of a column is for a pointer.
const EDGE: f32 = 9.0;

const UP: &str = "M8 12.4V3.8M4.8 7L8 3.8 11.2 7";
const DOWN: &str = "M8 3.6v8.6M4.8 9L8 12.2 11.2 9";

pub(super) fn cell(sheet: Sheet, slot: RecycledCell, is_first: bool) -> impl View {
    let field = Memo::new(move || sheet.column(slot.cell.get()?.col));
    KeyedRemount::new(
        move || field.get(),
        move |field: &Option<Rc<Field>>| match field {
            Some(field) => column(sheet, slot, Rc::clone(field), is_first).into_any_view(),
            None => ().into_any_view(),
        },
    )
}

fn column(sheet: Sheet, slot: RecycledCell, field: Rc<Field>, is_first: bool) -> impl View {
    let (frame, table) = (sheet.frame, sheet.frame.table);
    let id = move |part: &str| slot.in_use().map(|cell| frame.id(format_args!("{part}-{}", cell.col)));
    let is_at_end = cell::is_end_aligned(frame, &field);
    let is_over = LocalSignal::new(false);
    // Whether the table is sorted by it, and its rank if it is sorted by several.
    let sorted = Memo::new({
        let field = Rc::clone(&field);
        move || {
            table.spec().with(|spec| {
                spec.order_of(&field.id).map(|(at, order)| (order, (spec.sort.len() > 1).then_some(at + 1)))
            })
        }
    });
    let is_dragged = Memo::new({
        let field = Rc::clone(&field);
        move || sheet.drag.with(|drag| matches!(drag, Some(Drag::Column(dragged, _)) if *dragged == field.id))
    });
    let has_menu = Memo::new({
        let field = Rc::clone(&field);
        move || sheet.menu.with(|menu| menu.as_ref().is_some_and(|menu| menu.is_open && menu.field == field.id))
    });
    let name = frame.title(&field);
    let open_menu = {
        let field = Rc::clone(&field);
        move || sheet.open_menu(&field.id)
    };
    Node::new()
        .debug_id(move || id("head"))
        .test_id(move || id("head"))
        .aria(AriaProps::new().role(AriaRole::ColumnHeader).has_popup(AriaHasPopup::Menu))
        .with(counted(slot))
        .with(table_effect(
            move || sorted.get().map(|(order, _)| direction(order)),
            |tx, node, sort: &Option<AriaSortDirection>| {
                tx.edit::<TableSemantics>(node).sort(*sort);
            },
        ))
        .style(move || {
            let theme = use_theme();
            cell_box(sheet, &theme, is_first, is_at_end)
                .border_bottom_color(theme.border.default)
                .font_size(theme.typography.label.size)
                .gap(4.0)
                .color(match (is_dragged.get(), sorted.get()) {
                    (true, _) => theme.text.tertiary,
                    (false, Some(_)) => theme.text.primary,
                    (false, None) => theme.text.secondary,
                })
                .cursor(if is_dragged.get() { CursorKind::Grabbing } else { CursorKind::Pointer })
                .on_hover_with(|style| style.color(theme.text.primary))
        })
        .on_pointer(InteractionEvent::PointerDown, {
            let field = Rc::clone(&field);
            move |cx| {
                sheet.grab(cx, Grip::Column(field.id.clone()));
            }
        })
        .on_pointer(InteractionEvent::PointerEnter, move |_| is_over.set(true))
        .on_pointer(InteractionEvent::PointerLeave, move |_| is_over.set(false))
        .on_press({
            let (field, open_menu) = (Rc::clone(&field), open_menu.clone());
            move |cx| {
                let Some(grip) = sheet.click() else {
                    return;
                };
                let (is_finger, has_shift) = sheet.hand.with(|hand| (hand.is_finger, hand.has_shift));
                // A finger cannot point at the button of the menu, and the menu sorts too.
                if grip.is_some() && is_finger {
                    open_menu();
                } else {
                    table.sort_next(&field.id, cx.event().shift() || (grip.is_some() && has_shift));
                }
            }
        })
        .on_context_menu({
            let open_menu = open_menu.clone();
            move |cx| {
                cx.prevent_default();
                cx.stop_propagation();
                open_menu();
            }
        })
        .child(
            Icon::builder().icon(cell::icon(&field)).size(|| IconSize::Px(use_theme().scaled_control_px(14.0))).build(),
        )
        .child(Text(name.clone()).style(|| TypedStyle::new().min_width_px(0.0).max_lines(1)))
        .child(KeyedRemount::new(
            move || sorted.get(),
            |sorted: &Option<(Order, Option<usize>)>| {
                sorted.map(|(order, rank)| {
                    let rank = rank.map(|rank| Text(rank.to_string()).style(|| TypedStyle::new().tabular_nums()));
                    Node::new()
                        .style(|| TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_shrink(0.0))
                        .child((shared::line_icon(if order == Order::Ascending { UP } else { DOWN }, 12.0), rank))
                })
            },
        ))
        .child(Show::new(
            move || is_over.get() || has_menu.get(),
            move || {
                let (name, open_menu) = (name.clone(), open_menu.clone());
                // It lies above the name, so that nothing moves when the pointer comes.
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let style = TypedStyle::new()
                            .position_absolute()
                            .inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .padding_xy(6.0, 0.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .bg(theme.surface.base);
                        if sheet.is_rtl != is_at_end { style.inset_left_px(0.0) } else { style.inset_right_px(0.0) }
                    })
                    .child(shared::button(
                        move || id("options"),
                        move || frame.say(Phrase::OptionsOf(&name)),
                        shared::line_icon(shared::DOWN, 14.0),
                        open_menu,
                    ))
            },
        ))
        .child(edge(sheet, slot, field))
}

const fn direction(order: Order) -> AriaSortDirection {
    match order {
        Order::Ascending => AriaSortDirection::Ascending,
        Order::Descending => AriaSortDirection::Descending,
    }
}

/// The edge of a column. Dragging it makes the column wider, and a double click gives it back its first width.
fn edge(sheet: Sheet, slot: RecycledCell, field: Rc<Field>) -> impl View {
    let (frame, table) = (sheet.frame, sheet.frame.table);
    let from = StoredValue::new(0.0_f32);
    let is_pulled = Memo::new({
        let field = Rc::clone(&field);
        move || sheet.resized.with(|resized| resized.as_ref().is_some_and(|(id, _)| *id == field.id))
    });
    let pulled = field.id.clone();
    let stop = move || {
        if sheet.resized.with_untracked(|resized| resized.as_ref().is_some_and(|(id, _)| *id == pulled)) {
            sheet.resized.set(None);
        }
    };
    // The column can go away while people pull its edge.
    on_cleanup(stop.clone());
    Node::new()
        .test_id(move || slot.in_use().map(|cell| frame.id(format_args!("edge-{}", cell.col))))
        // Screen readers use the menu, which makes a column wider step by step.
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let theme = use_theme();
            let line = if is_pulled.get() { theme.border.focus } else { ColorRgba::TRANSPARENT };
            let style = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .width_px(EDGE)
                .hit_outset_x(shared::reach(EDGE, 0.0))
                .cursor(CursorKind::ColResize)
                .touch_action(TouchAction::NONE)
                .capture_on_primary_down()
                .border_end_width(2.0)
                .border_color(line)
                .on_hover_with(|style| style.border_color(theme.border.strong));
            if sheet.is_rtl { style.inset_left_px(0.0) } else { style.inset_right_px(0.0) }
        })
        .on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
        .on_press({
            let field = Rc::clone(&field);
            move |cx| {
                cx.stop_propagation();
                if cx.event().click_count() > 1 {
                    table.resize(&field.id, None);
                }
            }
        })
        .on_context_menu(|cx| cx.stop_propagation())
        .on_pan(move |pan| {
            let Some(column) = untrack(|| slot.cell.get()).map(|cell| cell.col) else {
                return;
            };
            let moved = if sheet.is_rtl { -pan.total_dx } else { pan.total_dx };
            let width = size::clamp(from.get() + moved / untrack(use_theme).scaled_control_px(1.0)).round();
            match pan.phase {
                PanPhase::Start => from.set(sheet.width_of(column)),
                PanPhase::Move if pan.max_abs_dx >= 1.0 => sheet.resized.set(Some((field.id.clone(), width))),
                PanPhase::Move => {}
                PanPhase::End => {
                    if untrack(|| is_pulled.get()) {
                        table.resize(&field.id, Some(width));
                    }
                    stop();
                }
                PanPhase::Cancel => stop(),
            }
        })
}
