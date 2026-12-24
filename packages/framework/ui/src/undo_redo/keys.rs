//! Undo and redo keyboard shortcuts.

use nativeview_abi::event::ValidatedEvent;

use super::UndoRedoHandle;

/// Undo/redo keyboard action matched by [`match_undo_redo_key`] / [`handle_undo_redo_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoRedoKeyAction {
    /// Undo (`Cmd+Z` / `Ctrl+Z`).
    Undo,
    /// Redo (`Cmd+Shift+Z` / `Ctrl+Shift+Z` / `Ctrl+Y`).
    Redo,
}

impl UndoRedoKeyAction {
    /// The action of a letter pressed together with a platform's shortcut modifier: `Z` undoes,
    /// `Shift+Z` and `Y` redo.
    #[inline]
    pub const fn from_letter(letter: char, shift: bool) -> Option<Self> {
        match (letter.to_ascii_lowercase(), shift) {
            ('z', false) => Some(Self::Undo),
            ('z', true) | ('y', false) => Some(Self::Redo),
            _ => None,
        }
    }
}

/// Pure, zero-allocation matcher for standard undo/redo keybindings:
/// - `Cmd+Z` / `Ctrl+Z` (without Shift/Alt) -> [`UndoRedoKeyAction::Undo`]
/// - `Cmd+Shift+Z` / `Ctrl+Shift+Z` / `Ctrl+Y` (without Alt) -> [`UndoRedoKeyAction::Redo`]
/// - Always returns `None` while `is_composing` is `true` so active IME compositions are never
///   corrupted.
#[inline]
pub fn match_undo_redo_key(
    key: &str,
    meta: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
    is_composing: bool,
) -> Option<UndoRedoKeyAction> {
    if is_composing || alt {
        return None;
    }
    // Exactly one of the two, so that `Ctrl+Cmd+Z` stays free for the app.
    if meta == ctrl {
        return None;
    }
    let mut chars = key.chars();
    let (Some(letter), None) = (chars.next(), chars.next()) else {
        return None;
    };
    // `Cmd+Y` is not a redo shortcut on any platform.
    if meta && letter.eq_ignore_ascii_case(&'y') {
        return None;
    }
    UndoRedoKeyAction::from_letter(letter, shift)
}

/// Handles a key-down [`ValidatedEvent`] against a reactive [`UndoRedoHandle<T>`], executing
/// `undo()` or `redo()` when matched and respecting `ev.is_composing()`.
///
/// Returns `Some(action)` when a matching undo/redo shortcut executed and moved the history cursor,
/// or `None` when ignored, composing, or at the history boundary.
pub fn handle_undo_redo_key<T: Clone + 'static>(
    handle: UndoRedoHandle<T>,
    ev: &ValidatedEvent<'_>,
) -> Option<UndoRedoKeyAction> {
    let action = match_undo_redo_key(
        ev.key(),
        ev.meta(),
        ev.ctrl(),
        ev.shift(),
        ev.alt(),
        ev.is_composing(),
    )?;
    let moved = match action {
        UndoRedoKeyAction::Undo => handle.undo(),
        UndoRedoKeyAction::Redo => handle.redo(),
    };
    moved.then_some(action)
}
