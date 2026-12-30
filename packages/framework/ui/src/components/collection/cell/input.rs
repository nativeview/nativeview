//! The editor of texts and numbers.

use std::rc::Rc;

use nativeview_collection_view::prelude::FieldType;
use nativeview_primitives::is_ime_composition_event;
use nativeview_reactive::{LocalSignal, Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, OverlayLayer, TextAlign};
use nativeview_view::{AriaProps, EventListener, Node, Show, Text, View, use_style_env};

use super::{CELL_PADDING, cancel, commit, cover};
use crate::components::collection::act::gives_up;
use crate::components::collection::{CellContext, CollectionFrame, Phrase};
use crate::components::inputs::text::{InputMode, NativeTextInput, TextSelection};
use crate::components::listbox::listbox_popover_style;
use crate::parts::{OverlaySpec, html_popover_mod};
use crate::positioning::{Placement, PositionOptions};
use crate::theme::use_theme;

pub(super) fn editor(frame: CollectionFrame, cell: CellContext, anchor: &str) -> impl View + use<> {
    let leave = {
        let cell = cell.clone();
        move || cell.table.leave_cell(&cell.record, &cell.field.id)
    };
    let id = format!("{anchor}-editor");
    cover(cell.table, id.clone()).child(field(frame, cell, &id, LocalSignal::new(true), |_| false, leave))
}

/// A field with the text of the editor. `has_focus` follows the focus, and the field asks for it if this is so from the
/// start. `key` handles keys that mean more here than in a text, and says whether it did.
pub(super) fn field<Key: Fn(&str) -> bool + 'static, Blur: Fn() + 'static>(
    frame: CollectionFrame,
    cell: CellContext,
    anchor: &str,
    has_focus: LocalSignal<bool>,
    key: Key,
    on_blur: Blur,
) -> impl View + use<Key, Blur> {
    let table = cell.table;
    let edit = Memo::new(move || table.editing().map(|edit| (edit.text, edit.is_refused)).unwrap_or_default());
    let is_refused = Memo::new(move || edit.with(|(_, is_refused)| *is_refused));
    let is_end = cell.is_end_aligned;
    // Another line begins with Shift, and on a phone with the key that would else end the edit: there, people tap
    // somewhere else for that.
    let is_long = frame.has_long_texts() && cell.field.kind == FieldType::Text;
    let is_touch = Memo::new(|| use_style_env().coarse_pointer);
    let begins_line = move |shift: bool| is_long && frame.is_on_page() && (shift || untrack(|| is_touch.get()));
    let selected = untrack(|| table.editing()).map_or_else(TextSelection::default, |edit| {
        let end = edit.text.len() as u32;
        TextSelection::new(if edit.is_changed { end } else { 0 }, end)
    });
    let (id, problem_id) = (format!("{anchor}-input"), format!("{anchor}-problem"));
    let keys: EventListener = Rc::new({
        let cell = cell.clone();
        move |cx| {
            cx.stop_propagation();
            let event = cx.event();
            if is_ime_composition_event(event) {
                return;
            }
            let back = event.shift();
            match event.key() {
                "Enter" if begins_line(back) => return,
                "Enter" => commit(frame, &cell, true, back),
                "Tab" => commit(frame, &cell, false, back),
                name if gives_up(name) => cancel(frame, &cell),
                name if key(name) => {}
                _ => return,
            }
            cx.prevent_default();
        }
    });
    let submitted = cell.clone();
    let input = NativeTextInput::builder()
        .id(id.clone())
        .test_id(id)
        .value(move || edit.with(|(text, _)| text.clone()))
        .selection(selected)
        .selection_gen(1_u32)
        .multiline(is_long)
        .input_mode(match cell.field.kind {
            FieldType::Number => InputMode::Decimal,
            FieldType::Integer => InputMode::Numeric,
            _ => InputMode::Text,
        })
        .autofocus(untrack(|| has_focus.get()))
        .accessibility_label(frame.title(&cell.field))
        .aria_invalid(move || is_refused.get())
        .aria_describedby({
            let id = problem_id.clone();
            move || is_refused.get().then(|| id.clone())
        })
        .on_change(move |text: String| table.type_text(text))
        // On a keyboard on the screen, only this tells that people are done.
        .on_submit(move |_: String| commit(frame, &submitted, true, false))
        .on_focus(move |()| has_focus.set(true))
        .on_blur(move |()| {
            has_focus.set(false);
            on_blur();
        })
        .on_key_down(keys)
        .nv_style(move || {
            let theme = use_theme();
            let style = TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_width_px(0.0)
                .color(theme.text.primary)
                .font_size(frame.text_size(&theme))
                .text_align(if is_end { TextAlign::End } else { TextAlign::Start });
            // Every line stays where it was before the edit.
            Some(if is_long {
                style.padding_xy(CELL_PADDING, frame.text_room(&theme)).font_weight(frame.weight()).line_height_ratio(frame.line_ratio())
            } else {
                style.padding_xy(CELL_PADDING, 0.0)
            })
        })
        .build();
    let owner = anchor.to_owned();
    let why = Show::new(move || is_refused.get(), move || {
        let (owner, field) = (owner.clone(), Rc::clone(&cell.field));
        Node::new()
            .debug_id(problem_id.clone())
            .test_id(problem_id.clone())
            .aria(AriaProps::new().role(AriaRole::Alert))
            .with(html_popover_mod(move || {
                let below = PositionOptions::new(Placement::BottomStart).with_offset(4.0);
                let overlay = OverlaySpec::anchored(OverlayLayer::Popover, owner.clone(), true, below);
                (true, overlay.with_manual(true), Vec::new())
            }))
            .style(|| {
                let theme = use_theme();
                listbox_popover_style(&theme).min_width_px(0.0).padding_xy(theme.spacing.sm, theme.spacing.xs)
            })
            .child(Text(move || frame.say(Phrase::Refused(&field.kind))).style(|| {
                let theme = use_theme();
                TypedStyle::new().color(theme.status.danger.text).font_size(theme.typography.caption.size)
            }))
    });
    (input, why)
}
