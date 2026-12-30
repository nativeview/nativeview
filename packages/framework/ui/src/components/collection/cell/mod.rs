//! What a cell shows, and how it is edited. Every layout uses this.

mod color;
mod date;
mod icon;
mod input;
mod options;
mod several;
mod text;
mod value;

pub(crate) use icon::icon;
pub(crate) use text::{Words, group_name, is_empty, text};
pub(crate) use value::{below_editor, content, face, heading, hue_of};

use nativeview_abi::{FlexAlign, InteractionEvent, ValidatedEvent};
use nativeview_collection_view::prelude::{Field, FieldType, UseTable};
use nativeview_primitives::is_ime_composition_event;
use nativeview_reactive::{Callback, Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, View, use_style_env};

use super::act::gives_up;
use super::{CellContext, CollectionFrame};
use crate::theme::use_theme;

/// Room at both ends of a cell. An editor leaves the same, so that a text does not move when it is edited.
pub(crate) const CELL_PADDING: f32 = 10.0;

/// Whether the values of a field stand at the end of the line.
pub(crate) fn is_end_aligned(frame: CollectionFrame, field: &Field) -> bool {
    let is_number = matches!(field.kind, FieldType::Number | FieldType::Integer);
    frame.column(&field.id, |column| column.is_end_aligned).unwrap_or(is_number)
}

/// The editor of the cell that is edited, to put into that cell. It covers the cell, and needs one that is
/// `position: relative`. `anchor` is the test id of the cell; the editor is `{anchor}-editor`.
///
/// When people are done, it gives the focus to the node with [`CollectionFrame::takes_focus`].
pub(crate) fn editor(frame: CollectionFrame, cell: CellContext, anchor: &str) -> AnyView {
    if let Some(editor) = frame.column(&cell.field.id, |column| column.editor) {
        return own(frame, cell, editor, format!("{anchor}-editor")).into_any_view();
    }
    match cell.field.kind {
        FieldType::Choice { .. } | FieldType::Reference { .. } => options::editor(frame, cell, anchor).into_any_view(),
        FieldType::Date | FieldType::DateTime => date::editor(frame, cell, anchor).into_any_view(),
        _ => input::editor(frame, cell, anchor).into_any_view(),
    }
}

/// The editor of an app. It lies in the cell as all others do, and does not have to know about the table around it.
fn own(frame: CollectionFrame, cell: CellContext, editor: Callback<CellContext, AnyView>, id: String) -> impl View {
    let edited = cell.clone();
    cover(cell.table, id)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if !cx.is_default_prevented() && !is_ime_composition_event(ev) && ends(frame, &edited, ev) {
                cx.prevent_default();
            }
        })
        .child(editor.render(cell))
}

/// Does what the keys mean that end every edit, and says whether this was one of them.
pub(crate) fn ends(frame: CollectionFrame, cell: &CellContext, key: &ValidatedEvent<'_>) -> bool {
    match key.key() {
        "Tab" => commit(frame, cell, false, key.shift()),
        name if gives_up(name) => cancel(frame, cell),
        _ => return false,
    }
    true
}

/// Covers a cell while it is edited. What people do in there is not meant for the table around it.
///
/// It hears of presses only to stop them. Without a role that says so, it is a button for screen readers, and they do not
/// look for a field in a button.
fn cover(table: UseTable, id: String) -> Node {
    let is_refused = Memo::new(move || table.editing().is_some_and(|edit| edit.is_refused));
    Node::new()
        .debug_id(id.clone())
        .test_id(id)
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .style(move || {
            let theme = use_theme();
            let line = if is_refused.get() { theme.status.danger.border } else { theme.border.focus };
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .z_index(1)
                .flex_row()
                .align_items(FlexAlign::Center)
                .bg(theme.surface.base)
                .outline(2.0, line)
                .outline_offset(-2.0)
        })
        .on_key(InteractionEvent::KeyDown, |cx| cx.stop_propagation())
        .on_pointer(InteractionEvent::PointerDown, |cx| cx.stop_propagation())
        .on_press(|cx| cx.stop_propagation())
        .on_paste(|cx| cx.stop_propagation())
}

/// Whether an editor with something to pick takes the focus. On a screen that people touch, that opens a keyboard above
/// what there is to pick. It waits until they tap the field, unless they started the edit with a key.
fn takes_focus(table: UseTable) -> bool {
    untrack(|| !use_style_env().coarse_pointer || table.editing().is_some_and(|edit| edit.is_by_key))
}

/// Whether this cell is still the one that is edited. Hosts can report the end of an edit twice, for example as a key
/// and as the text that it submits.
fn is_edited(cell: &CellContext) -> bool {
    cell.table.is_edited(&cell.record, &cell.field.id)
}

/// Writes what is in the editor and goes to the next cell, as [`UseTable::commit`] does. If the cell cannot hold it,
/// the editor stays.
///
/// [`UseTable::commit`]: nativeview_collection_view::prelude::UseTable::commit
fn commit(frame: CollectionFrame, cell: &CellContext, down: bool, back: bool) {
    if is_edited(cell) && cell.table.commit(down, back) {
        frame.edited(&cell.record);
    }
}

/// Leaves the cell as it was.
fn cancel(frame: CollectionFrame, cell: &CellContext) {
    if is_edited(cell) {
        cell.table.cancel();
        frame.edited(&cell.record);
    }
}
