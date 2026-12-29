//! Keyboard shortcut dispatch (`Cmd/Ctrl+F`, `Enter`/`F3`, `Shift+Enter`/`Shift+F3`,
//! `Cmd/Ctrl+G`, `Escape`) and programmatic focus restoration modifiers for
//! [`super::VirtualFindController`].

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, NodeId, ValidatedEvent};
use nativeview_reactive::untrack;
use nativeview_tables::tables::{FocusRequestToken, Interaction};
use nativeview_view::{EventCx, Modifier, MountCx, TypedEventModifier, table_effect};

use super::controller::VirtualFindController;

/// Returns `true` for IME composition or dead-key events that must never trigger shortcuts.
#[inline]
pub(crate) fn is_ime_key_event(ev: &ValidatedEvent<'_>) -> bool {
    ev.is_composing() || ev.key_code() == 229 || matches!(ev.key(), "Process" | "Dead")
}

/// Handles standard find-in-page keyboard shortcuts on a `KeyDown` event, returning `true` when
/// consumed:
///
/// - `Cmd/Ctrl+F` (no `Alt`/`Shift`): opens find and requests input focus.
/// - `Enter` (while open and focus is not on an interactive activation control) / `F3` (while
///   open): advances to the next match (`Shift` = previous match).
/// - `Cmd/Ctrl+G` (while open): advances to the next match (`Shift` = previous match).
/// - Plain `Escape` (while open, non-repeat, no modifiers): closes find and restores container
///   focus.
///
/// Always ignores events while IME composition (`is_composing()`, `key_code == 229`, `"Process"`,
/// `"Dead"`) is active, and degrades cleanly to `false` if `find`'s scope has been disposed.
pub fn handle_find_key_event(
    find: VirtualFindController,
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
) -> bool {
    let ev = cx.event();
    if is_ime_key_event(ev) {
        return false;
    }
    let key = ev.key();

    // Cmd/Ctrl+F opens find regardless of current open state.
    if ev.has_primary_modifier() && !ev.alt() && !ev.shift() && key.eq_ignore_ascii_case("f") {
        find.open();
        cx.prevent_default();
        cx.stop_propagation();
        return true;
    }

    if !untrack(|| find.is_open().try_read()).unwrap_or(false) {
        return false;
    }

    // Plain Escape closes find and restores focus to the bound container.
    if key == "Escape"
        && !ev.repeat()
        && !ev.has_primary_modifier()
        && !ev.alt()
        && !ev.shift()
    {
        find.close();
        cx.prevent_default();
        cx.stop_propagation();
        return true;
    }

    // Cmd/Ctrl+G / Cmd/Ctrl+Shift+G navigates matches (standard macOS/browser shortcut).
    if ev.has_primary_modifier() && !ev.alt() && key.eq_ignore_ascii_case("g") {
        if ev.shift() {
            let _ = find.prev_match();
        } else {
            let _ = find.next_match();
        }
        cx.prevent_default();
        cx.stop_propagation();
        return true;
    }

    // F3 / Shift+F3 always navigates while open; Enter / Shift+Enter yields when focus rests on
    // an interactive activation control (button, link, option, checkbox, etc.).
    let is_nav_key = key == "F3" || (key == "Enter" && !ev.in_interactive_control());
    if !ev.has_primary_modifier() && !ev.alt() && is_nav_key {
        if ev.shift() {
            let _ = find.prev_match();
        } else {
            let _ = find.next_match();
        }
        cx.prevent_default();
        cx.stop_propagation();
        return true;
    }

    false
}

/// Composable [`Modifier`] binding find-in-page keyboard shortcuts and automatic `Escape` focus
/// restoration onto a list or container node.
#[derive(Clone, Copy)]
pub struct VirtualFindKeyModifier {
    find: VirtualFindController,
}

impl VirtualFindKeyModifier {
    /// Creates a keyboard shortcut & focus-restoration modifier bound to `find`.
    #[inline]
    pub const fn new(find: VirtualFindController) -> Self {
        Self { find }
    }
}

impl Modifier for VirtualFindKeyModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let find = self.find;
        let key_mod = TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |ev_cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                let _ = handle_find_key_event(find, ev_cx);
            }),
        };
        key_mod.apply(cx, node);

        let restore_tok = find.restore_focus_token();
        table_effect(
            move || restore_tok.try_read().unwrap_or(FocusRequestToken::None),
            |tx, target, &tok: &FocusRequestToken| {
                if tok.is_some() {
                    tx.edit::<Interaction>(target).focus_request(tok);
                }
            },
        )
        .apply(cx, node);
    }
}

/// Composable [`Modifier`] focusing an attached find input whenever [`VirtualFindController::open`]
/// is invoked.
#[derive(Clone, Copy)]
pub struct VirtualFindInputFocusModifier {
    find: VirtualFindController,
}

impl VirtualFindInputFocusModifier {
    /// Creates an input focus modifier bound to `find`.
    #[inline]
    pub const fn new(find: VirtualFindController) -> Self {
        Self { find }
    }
}

impl Modifier for VirtualFindInputFocusModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let focus_tok = self.find.focus_input_token();
        table_effect(
            move || focus_tok.try_read().unwrap_or(FocusRequestToken::None),
            |tx, target, &tok: &FocusRequestToken| {
                if tok.is_some() {
                    tx.edit::<Interaction>(target).focus_request(tok);
                }
            },
        )
        .apply(cx, node);
    }
}
