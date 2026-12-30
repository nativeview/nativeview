//! What is in a cell while nobody edits it.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_collection_view::prelude::{Field, FieldType, GroupBy};
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::{Memo, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, OverflowWrap, WhiteSpace};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, KeyedRemount, Node, Show, Text, View};

use super::color::{color, tint, wash};
use super::several::several;
use super::text::{group_name, group_text, name, text};
use crate::components::collection::parts::{one_line, reach};
use crate::components::collection::{CellContext, CollectionFrame, Phrase};
use crate::components::primitives::avatar::Avatar;
use crate::components::primitives::icon::{Icon, IconSource};
use crate::components::roles::checkbox_colors;
use crate::theme::{Theme, use_theme};
use crate::IconSize;

/// Reads the value of a cell without copying it. The caller runs again when it changes.
pub(super) fn read<R>(cell: &CellContext, read: impl FnOnce(&EntityValue) -> R) -> R {
    cell.table.collection().with_record(&cell.record, |fields| {
        read(fields.and_then(|fields| fields.get(&cell.field.id)).unwrap_or(&EntityValue::Null))
    })
}

/// What is in a cell, in one line, or on the page of a record in as many as it takes. It follows its value.
pub(crate) fn content(frame: CollectionFrame, cell: CellContext) -> AnyView {
    if let Some(render) = frame.column(&cell.field.id, |column| column.render) {
        return render.render(cell);
    }
    let is_formatted = frame.column(&cell.field.id, |column| column.format.as_ref().map(|_| ())).is_some();
    match cell.field.kind {
        FieldType::Checkbox if !is_formatted => checkbox(frame, cell).into_any_view(),
        FieldType::Choice { many: false, .. } | FieldType::Reference { many: false, .. } if !is_formatted => {
            one(frame, cell).into_any_view()
        }
        FieldType::Choice { .. } | FieldType::Reference { .. } if !is_formatted => {
            several(frame, cell).into_any_view()
        }
        FieldType::Text => title(frame, cell).into_any_view(),
        _ => Text(move || read(&cell, |value| text(frame, &cell.field, value)))
            .style(|| one_line().tabular_nums())
            .into_any_view(),
    }
}

/// The value that the records of a group have in common.
pub(crate) fn heading(frame: CollectionFrame, field: &Rc<Field>, by: GroupBy, value: &EntityValue) -> AnyView {
    let is_missing = Memo::new({
        let (field, value) = (Rc::clone(field), value.clone());
        move || group_text(frame, &field, by, &value).is_none()
    });
    if matches!(field.kind, FieldType::Choice { .. } | FieldType::Reference { .. }) && !untrack(|| is_missing.get()) {
        return entry(frame, field, value);
    }
    let (field, value) = (Rc::clone(field), value.clone());
    title_or_quiet(frame, move || group_name(frame, &field, by, &value), is_missing).into_any_view()
}

/// An option or a record, as it looks in cells, in headings and in the menu to pick from.
pub(super) fn entry(frame: CollectionFrame, field: &Field, id: &EntityValue) -> AnyView {
    match &field.kind {
        FieldType::Reference { .. } => person(frame, field.clone(), id.clone()).into_any_view(),
        kind => {
            let name = name(frame, field, id).unwrap_or_default().into_owned();
            chip(name, tint(kind, id), matches!(kind, FieldType::Choice { many: true, .. })).into_any_view()
        }
    }
}

pub(super) fn one(frame: CollectionFrame, cell: CellContext) -> impl View {
    let id = Memo::new({
        let cell = cell.clone();
        move || read(&cell, |value| cell.field.kind.ids(value).next().cloned())
    });
    // Another value is another chip. Moving through a table does not come here, only a change does.
    KeyedRemount::new(
        move || id.get(),
        move |id: &Option<EntityValue>| match id {
            Some(id) => entry(frame, &cell.field, id),
            None => ().into_any_view(),
        },
    )
}

/// A text. The one that names the record says so if it is missing.
fn title(frame: CollectionFrame, cell: CellContext) -> impl View {
    let is_missing = Memo::new({
        let cell = cell.clone();
        move || {
            read(&cell, |value| value.as_str().is_none_or(str::is_empty))
                && frame.table.read(|shown| shown.fields.first() == Some(&cell.field.id)) == Some(true)
        }
    });
    let says = move || match is_missing.get() {
        true => frame.say(Phrase::Untitled),
        false => read(&cell, |value| text(frame, &cell.field, value)),
    };
    title_or_quiet(frame, says, is_missing)
}

/// What a cell with an editor over it shows.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Below {
    /// What people type, in the same lines as the editor. So its place grows with it.
    Typed,
    Missing,
    Value,
}

/// What is in a cell that has an editor over it while it `is_edited`, or `missing` where there is nothing.
pub(crate) fn below_editor(
    frame: CollectionFrame,
    cell: CellContext,
    is_edited: Memo<bool>,
    is_missing: Memo<bool>,
    missing: Phrase<'static>,
) -> impl View + use<> {
    let can_grow = frame.has_long_texts() && cell.field.kind == FieldType::Text;
    let below = move || match (can_grow && is_edited.get(), is_missing.get()) {
        (true, _) => Below::Typed,
        (false, true) => Below::Missing,
        (false, false) => Below::Value,
    };
    KeyedRemount::new(below, move |below: &Below| match below {
        Below::Typed => {
            // Without something behind it, a new line at the end would not count.
            let typed = move || frame.table.editing().map(|edit| edit.text).unwrap_or_default() + "\u{200b}";
            Text(typed).style(move || long(frame)).into_any_view()
        }
        Below::Missing => {
            Text(move || frame.say(missing)).style(|| one_line().color(use_theme().text.tertiary)).into_any_view()
        }
        Below::Value => content(frame, cell.clone()),
    })
}

/// A text that steps back where it stands for something that is missing.
fn title_or_quiet(frame: CollectionFrame, text: impl Fn() -> String + 'static, is_missing: Memo<bool>) -> impl View {
    Text(text).style(move || {
        let style = if frame.has_long_texts() { long(frame) } else { one_line() };
        if is_missing.get() { style.color(use_theme().text.tertiary) } else { style }
    })
}

/// A text with the lines that people gave it, and more where it is too long for one.
fn long(frame: CollectionFrame) -> TypedStyle {
    let style = TypedStyle::new().min_width_px(0.0).white_space(WhiteSpace::PreWrap);
    style.overflow_wrap(OverflowWrap::Anywhere).line_height_ratio(frame.line_ratio())
}

/// The height of an option. Without a part of a pixel, it is the same wherever the option is.
pub(super) fn option_height(theme: &Theme) -> f32 {
    theme.scaled_control_px(20.0).round()
}

/// A single option is round and has a dot. One of several is a box, so that many of them stay calm.
fn chip(name: String, hue: Option<f32>, is_tag: bool) -> impl View {
    let dot = (!is_tag).then(|| {
        Node::new().style(move || {
            let theme = use_theme();
            let size = theme.scaled_control_px(6.0);
            TypedStyle::new().width_px(size).min_height_px(size).flex_shrink(0.0).radius(size / 2.0).bg(color(&theme, hue))
        })
    });
    Node::new()
        .style(move || {
            let theme = use_theme();
            let (height, color) = (option_height(&theme), color(&theme, hue));
            let style = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .min_height_px(height)
                .min_width_px(0.0)
                .padding_xy(if is_tag { 6.0 } else { 8.0 }, 0.0)
                .radius(if is_tag { theme.radius.sm.min(5.0) } else { height / 2.0 })
                .bg(wash(&theme, color));
            if theme.is_high_contrast() { style.border(1.0, color) } else { style }
        })
        .child(dot)
        .child(Text(name).style(|| {
            let theme = use_theme();
            one_line().color(theme.text.primary).font_size(theme.typography.caption.size).font_weight(500)
        }))
}

/// A face and a name.
fn person(frame: CollectionFrame, field: Field, id: EntityValue) -> impl View {
    let hue = tint(&field.kind, &id);
    let name = Memo::new(move || name(frame, &field, &id).unwrap_or_default().into_owned());
    Node::new()
        .style(|| TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0).min_width_px(0.0))
        .child(face(move || name.get(), hue, 18.0, None))
        .child(Text(move || name.get()).style(one_line))
}

/// The hue of the face of a record, wherever it is.
pub(crate) fn hue_of(record: &EntityId) -> Option<f32> {
    tint(&FieldType::reference(""), &EntityValue::Ref(record.clone()))
}

/// Initials in a circle of this size before the scale of the text, and a picture over them if there is one. The name
/// stands beside it.
pub(crate) fn face(
    name: impl Fn() -> String + 'static,
    hue: Option<f32>,
    size: f32,
    picture: Option<AnyView>,
) -> AnyView {
    let face = Avatar::builder()
        .name(name)
        .size(move || use_theme().scaled_control_px(size))
        .decorative(true)
        .bg(move || {
            let theme = use_theme();
            Some(wash(&theme, color(&theme, hue)))
        })
        .nv_style(move || Some(TypedStyle::new().color(use_theme().text.primary)));
    match picture {
        Some(picture) => face.picture(picture).build().into_any_view(),
        None => face.build().into_any_view(),
    }
}

/// A box that a press checks or unchecks.
fn checkbox(frame: CollectionFrame, cell: CellContext) -> impl View {
    let name = frame.title(&cell.field);
    let is_checked = Memo::new({
        let cell = cell.clone();
        move || read(&cell, |value| value.as_bool() == Some(true))
    });
    let can_change = {
        let cell = cell.clone();
        move || cell.table.rules(|rules| rules.of(&cell.field.id).is_possible())
    };
    let is_disabled = Memo::new(move || !can_change());
    let answers = Memo::new({
        let cell = cell.clone();
        move || cell.table.rules(|rules| rules.of(&cell.field.id).is_by_pointer())
    });
    let has_shift = StoredValue::new(false);
    Node::new()
        .aria(
            AriaProps::new()
                .role(AriaRole::Checkbox)
                .label(name)
                .checked(move || Some(if is_checked.get() { AriaTriState::True } else { AriaTriState::False }))
                .read_only(move || is_disabled.get()),
        )
        .style(move || {
            let theme = use_theme();
            let (size, colors) = (theme.scaled_control_px(16.0), checkbox_colors(&theme, is_checked.get(), false));
            let style = TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .width_px(size)
                .min_height_px(size)
                .flex_shrink(0.0)
                .hit_outset(reach(size, 8.0))
                .radius(theme.radius.sm.min(4.0))
                .bg(colors.bg)
                .border(colors.border_width, colors.border)
                .color(colors.fg);
            if answers.get() { style.cursor(CursorKind::Pointer) } else { style }
        })
        // A press does not say which keys are down.
        .on_pointer(InteractionEvent::PointerDown, move |cx| has_shift.set(cx.event().shift()))
        .on_press(move |cx| {
            let extends = has_shift.with_mut(std::mem::take) || cx.event().shift();
            // Where a click does not change it, the box is a part of its cell or its line as any other value. So it is with
            // Shift, which selects, and on the page of a record, where a press on a field does the same as one on its box.
            let is_part = extends || frame.is_on_page() || !untrack(|| answers.get());
            if !is_part {
                cx.stop_propagation();
                cell.set(&EntityValue::Bool(!untrack(|| is_checked.get())));
            }
        })
        .child(Show::new(move || is_checked.get(), check_mark))
}

/// The tick of a checked box, and of what is picked in a menu.
pub(super) fn check_mark() -> impl View {
    Icon::builder()
        .icon(IconSource::from_stroked_paths(16.0, 16.0, 2.0, &["M3.6 8.4l3 3 5.8-6.6"]))
        .size(IconSize::Px(12.0))
        .build()
}
