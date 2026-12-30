//! A record as a card, for the stages of a board.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, InteractionEvent, NV_POINTER_TYPE_TOUCH};
use nativeview_primitives::dnd::DropPosition;
use nativeview_query::EntityId;
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::{IntoAnyView, KeyedRemount, Node, Show, View, use_style_env};

use super::record::{Row, boxed, title, toggle, value};
use super::{List, fields};
use crate::components::collection::board::Cards;
use crate::components::collection::group::Path;
use crate::components::collection::{CellContext, parts};
use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::{Theme, use_theme};

/// How high most cards are with the room below them, before the scale of the text.
pub(super) const HEIGHT: f32 = 112.0;
/// Room between two cards.
pub(super) const GAP: f32 = 8.0;
/// Room beside the cards, so that their shadow and the ring around them are not cut.
pub(in crate::components::collection) const SIDE: f32 = 4.0;

/// How much further in a card starts that is below another one, and how often at most: a stage is narrow.
const INDENT: f32 = 16.0;
const INDENTS: usize = 3;

/// Room for the button in the corner, before the scale of the text.
const BUTTON: f32 = 24.0;

/// The card of a record in a group. A tap opens it, and people can drag it to another place.
pub(super) fn card(list: List, cards: Cards, record: EntityId, group: &Path, line: Memo<usize>) -> impl View + use<> {
    let Cards { drag, menus, .. } = cards;
    let row = Row::new(list, line);
    let hover = LocalSignal::new(false);
    let base = move |theme: &Theme| if row.is_selected.get() { parts::tinted(theme) } else { theme.surface.raised };
    let under_button = Memo::new(move || {
        let theme = use_theme();
        if hover.get() { hover_bg(&theme, base(&theme)) } else { base(&theme) }
    });
    let is_held = Memo::new({
        let (record, group) = (record.clone(), group.clone());
        move || drag.holds(&record, &group)
    });
    let side = Memo::new({
        let (record, group) = (record.clone(), group.clone());
        move || drag.side(&record, &group)
    });
    let name = Rc::new({
        let record = record.clone();
        move || list.fields.with(|fields| fields.name(list.frame, &record))
    });
    let surface = Node::new()
        .test_id(move || list.frame.id(format_args!("card-{}", line.get())))
        .with(drag.card(&record, group, line, {
            let name = Rc::clone(&name);
            move || name()
        }))
        .style(move || {
            let theme = use_theme();
            let base = base(&theme);
            let (hover, active) = (hover_bg(&theme, base), active_bg(&theme, base));
            let style = TypedStyle::new()
                .position_relative()
                .flex_col()
                .gap(6.0)
                .width_pct(100.0)
                .padding_xy(12.0, 10.0)
                .radius(theme.radius.lg)
                .bg(base)
                .border(1.0, if row.is_selected.get() { theme.border.focus } else { theme.border.subtle })
                .color(if row.found.get().is_match { theme.text.primary } else { theme.text.tertiary })
                .font_size(list.frame.text_size(&theme))
                .cursor(CursorKind::Pointer)
                // What is left behind while the card is in the hand.
                .opacity(if is_held.get() { 0.4 } else { 1.0 })
                .on_hover_with(|style| style.bg(hover))
                .on_active_with(|style| style.bg(active));
            let style = match theme.elevation.raised {
                Some(shadow) => style.box_shadows([shadow]),
                None => style,
            };
            if row.has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(1.0) } else { style }
        })
        // A finger is over nothing, and there the button is always there.
        .on_pointer(InteractionEvent::PointerEnter, move |cx| {
            hover.set_if_changed(cx.event().pointer_type() != NV_POINTER_TYPE_TOUCH);
        })
        .on_pointer(InteractionEvent::PointerLeave, move |_| {
            hover.set_if_changed(false);
        })
        .child(content(list, &record, line))
        .child(menus.of_card(&record, group, line, move || name(), under_button, move || {
            hover.get() || row.has_ring.get()
        }))
        .child(KeyedRemount::new(move || side.get(), |side: &Option<DropPosition>| (*side).map(mark)));
    row.node(list, &record, line, move || !list.put_back())
        .style(move || {
            let depth = row.found.get().depth.min(INDENTS) as f32;
            let style = TypedStyle::new().width_pct(100.0).padding_bottom(GAP).padding_inline_end(SIDE);
            style.padding_inline_start(SIDE + depth * use_theme().scaled_control_px(INDENT))
        })
        .child(surface)
}

/// The line between two cards that shows where the one in the hand would go.
fn mark(side: DropPosition) -> impl View {
    Node::new().style(move || {
        let theme = use_theme();
        let style = TypedStyle::new()
            .position_absolute()
            .inset_left_px(0.0)
            .inset_right_px(0.0)
            .height_px(2.0)
            .radius(theme.radius.full)
            .bg(theme.status.accent.solid)
            .pointer_events_none();
        // In the middle of the room between them.
        let away = -(GAP / 2.0 + 2.0);
        if side == DropPosition::Before { style.inset_top_px(away) } else { style.inset_bottom_px(away) }
    })
}

/// What is on a card: its title, the number that counts, and the rest in as many lines as it takes.
pub(in crate::components::collection) fn content(list: List, record: &EntityId, line: Memo<usize>) -> impl View + use<> {
    let record = record.clone();
    KeyedRemount::new(move || list.fields.get(), move |fields: &fields::Fields| {
        let cell = |field| CellContext { is_end_aligned: false, ..list.frame.context(&record, field) };
        let title = title(list, &record, fields, line);
        let more: Vec<_> = fields.end.iter().chain(&fields.more).map(cell).collect();
        let has_more = Memo::new({
            let more = more.clone();
            move || more.iter().any(|cell| !fields::is_empty(list.frame, cell))
        });
        (
            Node::new()
                .style(|| {
                    // Where the button is always there, no name goes below it.
                    let button = if use_style_env().coarse_pointer { BUTTON } else { 0.0 };
                    let style = TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(10.0);
                    style.min_width_px(0.0).margin_inline_end(use_theme().scaled_control_px(button))
                })
                .child(toggle(list, record.clone(), line))
                .child(boxed(list, &record, fields, line))
                .child(
                    Node::new()
                        .style(|| TypedStyle::new().flex_grow(1.0).flex_basis_px(0.0).min_width_px(0.0).font_weight(550))
                        .child(title),
                ),
            Show::new(move || has_more.get(), move || {
                let fields = more.clone().into_iter().map(|cell| {
                    value(list, cell, |style| style.min_width_px(0.0).max_width_pct(100.0)).into_any_view()
                });
                Node::new()
                    .style(|| {
                        let theme = use_theme();
                        TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .column_gap(12.0)
                            .row_gap(4.0)
                            .min_width_px(0.0)
                            .color(theme.text.secondary)
                            .font_size(theme.typography.ui.size)
                    })
                    .children(fields.collect::<Vec<_>>())
            }),
        )
            .into_any_view()
    })
}
