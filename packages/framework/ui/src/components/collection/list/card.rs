//! A record as a card, in a stage of a board or in a gallery.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, InteractionEvent, NV_POINTER_TYPE_TOUCH};
use nativeview_primitives::dnd::DropPosition;
use nativeview_query::EntityId;
use nativeview_reactive::{LocalSignal, Memo, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::{IntoAnyView, KeyedRemount, Node, Show, View, use_style_env};

use super::record::{Row, avatar, boxed, title, toggle, value};
use super::{List, fields};
use crate::components::collection::cards::Cards;
use crate::components::collection::gallery::Columns;
use crate::components::collection::group::Path;
use crate::components::collection::{CellContext, CollectionFrame, cell, parts, picture};
use crate::components::interactive::{active_bg, hover_bg};
use crate::theme::{Theme, use_theme};

/// How high most cards are with the room below them, before the scale of the text.
pub(super) const HEIGHT: f32 = 112.0;
/// Room between two cards.
pub(super) const GAP: f32 = 8.0;
/// Room between two cards of a gallery, in both directions.
pub(super) const GUTTER: f32 = 12.0;
/// Room beside what is on a card.
pub(super) const PADDING: f32 = 12.0;
/// Room beside the cards, so that their shadow and the ring around them are not cut.
pub(in crate::components::collection) const SIDE: f32 = 4.0;

/// How much further in a card starts that is below another one, and how often at most: a stage is narrow.
const INDENT: f32 = 16.0;
const INDENTS: usize = 3;

/// Room for the button in the corner, before the scale of the text.
const BUTTON: f32 = 24.0;

/// The card of a record in a group. A tap opens it, and people can drag it to another place. `room` is how high the row is
/// that it is in.
pub(super) fn card(
    list: List,
    cards: Cards,
    record: EntityId,
    group: &Path,
    line: Memo<usize>,
    room: ReadSignal<f32>,
) -> impl View + use<> {
    let Cards { drag, menus, columns, .. } = cards;
    let row = Row::new(list, line);
    let hover = LocalSignal::new(false);
    let base = move |theme: &Theme| if row.is_selected.get() { parts::tinted(theme) } else { theme.surface.raised };
    let ground = Memo::new(move || {
        let theme = use_theme();
        if hover.get() { hover_bg(&theme, base(&theme)) } else { base(&theme) }
    });
    let is_held = Memo::new({
        let (record, group) = (record.clone(), group.clone());
        move || drag.holds(&record, &group)
    });
    let side = drag.side(&record, group);
    let name = Rc::new({
        let record = record.clone();
        move || list.fields.with(|fields| fields.name(list.frame, &record))
    });
    let active = move |theme: &Theme| active_bg(theme, base(theme));
    let surface = move |style: TypedStyle| {
        let theme = use_theme();
        let style = style
            .radius(theme.radius.lg)
            .bg(ground.get())
            .border(1.0, if row.is_selected.get() { theme.border.focus } else { theme.border.subtle });
        let style = match theme.elevation.raised {
            Some(shadow) => style.box_shadows([shadow]),
            None => style,
        };
        if row.has_ring.get() { style.outline(2.0, theme.border.focus).outline_offset(1.0) } else { style }
    };
    let front = Node::new()
        .test_id(move || list.frame.id(format_args!("card-{}", line.get())))
        .with(drag.card(&record, group, line, {
            let name = Rc::clone(&name);
            move || name()
        }))
        .style(move || {
            let theme = use_theme();
            let active = active(&theme);
            let style = TypedStyle::new()
                .position_relative()
                .flex_col()
                .width_pct(100.0)
                .radius(theme.radius.lg)
                .color(if row.found.get().is_match { theme.text.primary } else { theme.text.tertiary })
                .font_size(list.frame.text_size(&theme))
                .cursor(CursorKind::Pointer)
                // What is left behind while the card is in the hand.
                .opacity(if is_held.get() { 0.4 } else { 1.0 });
            if columns.is_none() {
                return surface(style).on_active_with(|style| style.bg(active));
            }
            // Only what is in the card says how much room it takes, and the line around it is not in there.
            style.padding(1.0).group()
        })
        // A finger is over nothing, and there the button is always there.
        .on_pointer(InteractionEvent::PointerEnter, move |cx| {
            hover.set_if_changed(cx.event().pointer_type() != NV_POINTER_TYPE_TOUCH);
        })
        .on_pointer(InteractionEvent::PointerLeave, move |_| {
            hover.set_if_changed(false);
        })
        // Cards next to each other are as high as the highest of them. If a card took that room itself, the row could never
        // get lower again.
        .child(columns.is_some().then(|| {
            Node::new().test_id(move || list.frame.id(format_args!("ground-{}", line.get()))).style(move || {
                let active = active(&use_theme());
                let style = TypedStyle::new().position_absolute().inset_top_px(0.0).inset_left_px(0.0);
                surface(style.width_pct(100.0).min_height_pct(100.0).height_px(room.get()))
                    .on_group_active_with(|style| style.bg(active))
            })
        }))
        .child(content(list, &record, line))
        .child(menus.of_card(&record, group, line, move || name(), ground, move || {
            hover.get() || row.has_ring.get()
        }))
        .child(KeyedRemount::new(move || side.get(), move |side: &Option<DropPosition>| {
            side.map(|side| mark(list.frame, side, columns, room))
        }));
    row.node(list, &record, line, move || !list.put_back())
        .style(move || {
            let style = TypedStyle::new().width_pct(100.0);
            if columns.is_some() {
                return style;
            }
            let depth = row.found.get().depth.min(INDENTS) as f32;
            let start = SIDE + depth * use_theme().scaled_control_px(INDENT);
            style.padding_bottom(GAP).padding_inline_end(SIDE).padding_inline_start(start)
        })
        .child(front)
}

/// The line between two cards that shows where the one in the hand would go: across a stage, or between two that are next
/// to each other in a row of that height.
fn mark(frame: CollectionFrame, side: DropPosition, columns: Option<Columns>, room: ReadSignal<f32>) -> impl View {
    Node::new().test_id(frame.id(format_args!("mark"))).style(move || {
        let theme = use_theme();
        let style = TypedStyle::new()
            .position_absolute()
            .radius(theme.radius.full)
            .bg(theme.status.accent.solid)
            .pointer_events_none();
        // In the middle of the room between them.
        let away = |gap: f32| -(gap / 2.0 + 1.0);
        let is_before = side == DropPosition::Before;
        let Some(Columns { is_rtl, .. }) = columns else {
            let style = style.inset_left_px(0.0).inset_right_px(0.0).height_px(2.0);
            return if is_before { style.inset_top_px(away(GAP)) } else { style.inset_bottom_px(away(GAP)) };
        };
        let style = style.inset_top_px(0.0).height_px(room.get()).width_px(2.0);
        if is_before == is_rtl { style.inset_right_px(away(GUTTER)) } else { style.inset_left_px(away(GUTTER)) }
    })
}

/// What is on a card: its picture, its title, the number that counts, and the rest in as many lines as it takes.
pub(in crate::components::collection) fn content(list: List, record: &EntityId, line: Memo<usize>) -> impl View + use<> {
    let record = record.clone();
    KeyedRemount::new(move || list.fields.get(), move |fields: &fields::Fields| {
        let cell = |field| CellContext { is_end_aligned: false, ..list.frame.context(&record, field) };
        let title = title(list, &record, fields, line);
        let more: Vec<_> = fields.end.iter().chain(&fields.more).map(cell).collect();
        let has_more = Memo::new({
            let more = more.clone();
            move || more.iter().any(|cell| !cell::is_empty(list.frame, cell))
        });
        let lines = (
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
                let is_gallery = list.has_columns();
                let fields = more.clone().into_iter().map(|cell| {
                    value(list, cell, |style| style.min_width_px(0.0).max_width_pct(100.0)).into_any_view()
                });
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let style = TypedStyle::new()
                            .column_gap(12.0)
                            .row_gap(4.0)
                            .min_width_px(0.0)
                            .color(theme.text.secondary)
                            .font_size(theme.typography.ui.size);
                        // Cards next to each other are easier to compare if every field has a line.
                        if is_gallery {
                            style.flex_col().align_items(FlexAlign::FlexStart)
                        } else {
                            style.flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center)
                        }
                    })
                    .children(fields.collect::<Vec<_>>())
            }),
        );
        let column = || TypedStyle::new().flex_col().gap(6.0).min_width_px(0.0);
        let below = Node::new().style(move || column().position_relative().width_pct(100.0).padding_xy(PADDING, 10.0));
        let below = match avatar(list, &record, fields) {
            Some(avatar) => below.child(
                Node::new()
                    // Beside the name, so that those of a row of cards are next to each other.
                    .style(|| TypedStyle::new().flex_row().align_items(FlexAlign::FlexStart).gap(10.0).min_width_px(0.0))
                    .child(avatar)
                    .child(Node::new().style(move || column().flex_grow(1.0).flex_basis_px(0.0)).child(lines)),
            ),
            None => below.child(lines),
        };
        (fields.cover.as_ref().map(|field| picture::cover(list.frame, list.name(&record), &record, field)), below).into_any_view()
    })
}
