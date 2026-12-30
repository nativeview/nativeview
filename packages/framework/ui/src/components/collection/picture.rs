//! The pictures of a record: a large one on top of its card, or a small round one beside its name.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_collection_view::prelude::{Field, FieldType};
use nativeview_query::EntityId;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, AriaProps, IntoAnyView, KeyedRemount, Node, Text, View};

use super::{CellContext, CollectionFrame, cell, parts};
use crate::components::primitives::avatar::initials;
use crate::theme::use_theme;

/// How much wider than high the picture on top of a card is.
pub(super) const COVER: f32 = 2.0;
/// The highest that one is, before the scale of the text.
const HIGHEST: f32 = 220.0;
/// How large the round picture beside a name is, before the scale of the text.
const FACE: f32 = 36.0;

/// The picture on top of a card. A record without one has its initials there, so that the names in a row of cards are next
/// to each other. `name` is what the record is called.
pub(super) fn cover(frame: CollectionFrame, name: Memo<String>, record: &EntityId, field: &Rc<Field>) -> impl View + use<> {
    let (is_there, picture) = picture(frame, record, field);
    Node::new()
        .data_slot("collection-cover")
        // The record says what it is, and nobody has said what is in the picture.
        .aria(AriaProps::new().hidden(true))
        .style(|| {
            let theme = use_theme();
            TypedStyle::new()
                .position_relative()
                .flex_col()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .width_pct(100.0)
                .aspect_ratio(COVER)
                // On a wide page it would leave no room for anything else.
                .max_height_px(theme.scaled_control_px(HIGHEST))
                // The line around the card is one pixel wide.
                .rounded_top(theme.radius.lg - 1.0)
                .overflow_clip()
                .bg(parts::shaded(&theme, 14))
        })
        .child(KeyedRemount::new(move || is_there.get(), move |is_there: &bool| {
            if *is_there {
                return filled(picture());
            }
            let letters = Text(move || initials(&name.get()));
            letters
                .style(|| {
                    let theme = use_theme();
                    TypedStyle::new().color(theme.text.tertiary).font_size(theme.scaled_control_px(26.0)).font_weight(600)
                })
                .into_any_view()
        }))
}

/// The round picture beside the name, over the initials of the record. If the field `is_name` itself, there are only the
/// initials.
pub(super) fn avatar(
    frame: CollectionFrame,
    name: Memo<String>,
    record: &EntityId,
    field: &Rc<Field>,
    is_name: bool,
) -> impl View + use<> {
    let (is_there, picture) = picture(frame, record, field);
    let record = record.clone();
    KeyedRemount::new(move || is_there.get() && !is_name, move |has_picture: &bool| {
        let picture = has_picture.then(|| filled(picture()));
        cell::face(move || name.get(), cell::hue_of(&record), FACE, picture)
    })
}

/// Whether a record has a picture, and the picture.
fn picture(frame: CollectionFrame, record: &EntityId, field: &Rc<Field>) -> (Memo<bool>, impl Fn() -> AnyView + use<>) {
    let cell = frame.context(record, field);
    let is_there = Memo::new({
        let cell = cell.clone();
        // Only a text can be an address. An app can draw a picture for everything.
        let is_drawn = move |cell: &CellContext| frame.column(&cell.field.id, |column| column.render).is_some();
        move || (cell.field.kind == FieldType::Text || is_drawn(&cell)) && !cell::is_empty(frame, &cell)
    });
    (is_there, move || match frame.column(&cell.field.id, |column| column.render) {
        Some(render) => render.render(cell.clone()),
        None => loaded(&cell),
    })
}

/// The picture that the text of a cell is the address of.
#[cfg(feature = "image")]
fn loaded(cell: &CellContext) -> AnyView {
    let cell = cell.clone();
    let source = Memo::new(move || cell::text(cell.frame, &cell.field, &cell.value()));
    crate::components::primitives::Image::builder()
        .src(source)
        .alt("")
        .lazy(true)
        .nv_style(|| Some(TypedStyle::new().width_pct(100.0).height_pct(100.0)))
        .build()
        .into_any_view()
}

/// Without the pictures of this library, an app has to draw them itself, with
/// [`Column::render`](crate::components::collection::Column).
#[cfg(not(feature = "image"))]
fn loaded(_: &CellContext) -> AnyView {
    ().into_any_view()
}

/// Makes something as large as what it is in, whatever size it wants.
fn filled(view: AnyView) -> AnyView {
    let style = TypedStyle::new().position_absolute().inset_top_px(0.0).inset_left_px(0.0);
    Node::new().style(style.flex_col().width_pct(100.0).height_pct(100.0).overflow_clip()).child(view).into_any_view()
}
