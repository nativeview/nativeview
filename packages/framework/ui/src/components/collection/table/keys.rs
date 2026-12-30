//! Keys that only a table has. All others are in [`commands`](super::act::commands).

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Memo, untrack};
use nativeview_tables::tables::Interaction;
use nativeview_view::{Modifier, TypedEventModifier};

use super::Sheet;
use crate::components::collection::act::gives_up;
use crate::shortcuts::use_is_apple_platform;

/// What screen readers say about the keys.
pub(super) const SHORTCUTS: &str =
    "Alt+ArrowDown Alt+ArrowLeft Alt+ArrowRight Alt+Shift+ArrowLeft Alt+Shift+ArrowRight Alt+Shift+ArrowUp \
     Alt+Shift+ArrowDown";

/// | Keys | What they do |
/// | --- | --- |
/// | Alt ↓ | Open the menu of the column |
/// | ⌘ Enter, Ctrl Enter | Add a record to the group around the cursor |
/// | ⌘ ⌫, Ctrl Delete | Delete the selected records |
/// | Escape, Back | Let go of what is dragged, or close the menu |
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
            let is_done = if sheet.is_dragged() {
                // All others wait until people let go.
                let is_left = gives_up(ev.key());
                if is_left {
                    sheet.let_go();
                }
                is_left
            } else if sheet.has_menu() {
                // What means something in the menu never comes here.
                let is_left = gives_up(ev.key()) || ev.key() == "Tab";
                if is_left {
                    sheet.close_menu();
                    sheet.frame.focus();
                }
                is_left
            } else {
                match (ev.key(), primary, ev.alt(), ev.shift()) {
                    ("ArrowDown", false, true, false) => sheet.open_menu_at_cursor(),
                    ("Enter", true, false, false) => table.add_near(sheet.cursor_line()).is_some(),
                    ("Backspace" | "Delete", true, false, false) => table.delete(),
                    _ => false,
                }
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

    /// Whether something else has the keys: a menu, or a drag that has to end first.
    pub(super) fn is_busy(self) -> bool {
        self.is_dragged() || self.has_menu()
    }
}
