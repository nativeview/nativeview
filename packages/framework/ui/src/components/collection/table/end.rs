//! What stands below the records: a line that adds one, and the totals.

use nativeview_abi::FlexAlign;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_view::{AriaProps, Node, Show, Text, View};
use nativeview_virtual_list::RecycledCell;

use super::boxes::cell_box;
use super::{Sheet, counted, heading};
use crate::components::collection::Phrase;
use crate::components::collection::cell::is_end_aligned;
use crate::components::collection::parts as shared;
use crate::theme::{Theme, use_theme};

/// The line that adds a record. All of it can be pressed.
pub(super) fn adds(sheet: Sheet, slot: RecycledCell, is_first: bool) -> impl View {
    let id = move || is_first.then(|| sheet.frame.id(format_args!("add")));
    Node::new()
        .debug_id(id)
        .test_id(id)
        .aria(AriaProps::new().role(AriaRole::GridCell))
        .with(counted(slot))
        .with(super::pointer::hovers(sheet, slot))
        .style(move || {
            let theme = use_theme();
            let is_hovered =
                sheet.hovered.get().is_some() && sheet.hovered.get() == slot.cell.get().map(|cell| cell.row);
            cell_box(sheet, &theme, is_first, false)
                .bg(shared::shaded(&theme, if is_hovered { 7 } else { 0 }))
                .color(if is_hovered { theme.text.primary } else { theme.text.secondary })
                .cursor(CursorKind::Pointer)
        })
        .on_press(move |_| {
            sheet.frame.table.add_record(&[]);
        })
        .child(is_first.then(|| {
            let says = Text(move || sheet.frame.say(Phrase::New));
            // The whole line can be pressed. This says so.
            Node::new()
                .aria(AriaProps::new().role(AriaRole::Button))
                .style(|| {
                    TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0).min_width_px(0.0)
                })
                .child(shared::line_icon(shared::PLUS, 14.0))
                .child(says.style(shared::one_line))
        }))
}

/// What all records add up to.
pub(super) fn totals(sheet: Sheet, slot: RecycledCell, is_first: bool) -> impl View {
    let (frame, table) = (sheet.frame, sheet.frame.table);
    let text = move || {
        let column = slot.cell.get().map_or(0, |cell| cell.col);
        let totals = table.view().read(|view| heading::totals(sheet, column, &view.root()));
        heading::written(sheet, column, &totals.unwrap_or_default())
    };
    let count = Memo::new(move || table.view().read(|view| view.root().len()).unwrap_or(0));
    let id = move || slot.in_use().map(|cell| frame.id(format_args!("total-{}", cell.col)));
    let has_own = Memo::new(move || !text().is_empty());
    // A total stands below the numbers it is made of.
    let is_at_end = Memo::new(move || {
        !is_first || (has_own.get() && sheet.column(0).is_some_and(|field| is_end_aligned(frame, &field)))
    });
    Node::new()
        .debug_id(id)
        .test_id(id)
        .aria(AriaProps::new().role(if is_first { AriaRole::RowHeader } else { AriaRole::GridCell }))
        .with(counted(slot))
        .style(move || {
            let theme = use_theme();
            cell_box(sheet, &theme, is_first, is_at_end.get()).font_weight(550)
        })
        .child(is_first.then(|| {
            // The footer says how many records there are. Without one, this is the place for it. What the column itself
            // adds up to comes first.
            let says = move || {
                if frame.look.get().is_footer_hidden {
                    shared::records(frame, count.get())
                } else {
                    (frame.say(Phrase::Totals), String::new())
                }
            };
            Show::new(move || !has_own.get(), move || {
                let style = |theme: &Theme| TypedStyle::new().font_size(theme.typography.ui.size).min_width_px(0.0);
                shared::fact(None, says, style)
            })
        }))
        .child(heading::total(text))
}
