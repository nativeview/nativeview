//! Keys that only a table has. All others are in [`commands`](super::act::commands).

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_query::EntityValue;
use nativeview_reactive::{Memo, untrack};
use nativeview_tables::tables::Interaction;
use nativeview_view::{Modifier, TypedEventModifier};

use super::Sheet;
use crate::components::collection::act::gives_up;
use crate::shortcuts::use_is_apple_platform;

/// What screen readers say about the keys.
pub(super) const SHORTCUTS: &str =
    "Alt+ArrowDown Alt+ArrowLeft Alt+ArrowRight Alt+Shift+ArrowLeft Alt+Shift+ArrowRight";

/// | Keys | What they do |
/// | --- | --- |
/// | Alt ↓ | Open the menu of the column |
/// | ⌘ Enter, Ctrl Enter | Add a record to the group around the cursor |
/// | ⌘ ⌫, Ctrl Delete | Delete the selected records |
/// | Escape, Back | Let go of what is dragged |
pub(super) fn keys(sheet: Sheet) -> impl Modifier {
    let is_apple = Memo::new(use_is_apple_platform);
    let table = sheet.frame.table;
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.in_text_input() || untrack(|| table.editing()).is_some() {
                return;
            }
            let primary = if untrack(|| is_apple.get()) { ev.meta() } else { ev.ctrl() };
            let is_done = match (ev.key(), primary, ev.alt(), ev.shift()) {
                (key, false, false, false) if gives_up(key) && sheet.is_dragged() => {
                    sheet.let_go();
                    true
                }
                ("ArrowDown", false, true, false) => sheet.open_menu_at_cursor(),
                ("Enter", true, false, false) => sheet.add_here(),
                ("Backspace" | "Delete", true, false, false) => table.delete(),
                _ => false,
            };
            if is_done {
                cx.prevent_default();
                cx.stop_propagation();
            }
        }),
    }
}

impl Sheet {
    /// The line of the cursor.
    fn cursor_line(self) -> Option<usize> {
        untrack(|| {
            let cursor = self.selected.get()?.cursor;
            self.frame.table.read(|shown| shown.outline.line_of(cursor.record)).flatten()
        })
    }

    /// The path of the closest group around a line that is open.
    fn group_around(self, line: usize) -> Option<Vec<EntityValue>> {
        (0..=line).rev().find_map(|line| self.group_at(line)).filter(|(_, is_open)| *is_open).map(|(path, _)| path)
    }

    /// Adds a record next to the ones around the cursor.
    fn add_here(self) -> bool {
        let is_grouped = untrack(|| self.frame.table.spec().with(|spec| !spec.groups.is_empty()));
        let path = match self.cursor_line().filter(|_| is_grouped) {
            Some(line) => self.group_around(line).unwrap_or_default(),
            None => Vec::new(),
        };
        self.frame.table.add_record(&path).is_some()
    }
}
