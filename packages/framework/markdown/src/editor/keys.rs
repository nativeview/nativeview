//! Keyboard handling for [`super::MarkdownInput`]: formatting / history / submit shortcuts,
//! `Shift+Tab` outdent, and `@mention` list navigation.
//!
//! `Enter` and `Tab` are not handled here: hosts insert `\n` / `\t` natively (soft keyboards and
//! IMEs often without any key event), and [`super::state::EditorState::native_change`] turns
//! those insertions into smart edits on every platform.

use nativeview_abi::EventFlags;
use nativeview_reactive::Callback;

use super::actions::MarkdownFormatAction;
use super::lines::apply_indent;
use super::mentions::Mentions;
use super::state::EditorState;

/// Editor command bound to a key chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyCommand {
    Format(MarkdownFormatAction),
    Undo,
    Redo,
    Submit,
    Outdent,
}

/// Maps a key chord to an editor command. `Cmd` (Apple) and `Ctrl` are both primary modifiers;
/// chords with `Alt` (`AltGr` text input on Windows) and IME composition keys never match.
pub(crate) fn key_command(key: &str, flags: EventFlags) -> Option<KeyCommand> {
    if flags.contains(EventFlags::COMPOSING) || flags.contains(EventFlags::MOD_ALT) {
        return None;
    }
    let primary = flags.contains(EventFlags::MOD_META) || flags.contains(EventFlags::MOD_CTRL);
    let shift = flags.contains(EventFlags::MOD_SHIFT);
    if !primary {
        return (shift && key == "Tab").then_some(KeyCommand::Outdent);
    }
    if key == "Enter" {
        return Some(KeyCommand::Submit);
    }
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let format = |a| Some(KeyCommand::Format(a));
    match (c.to_ascii_lowercase(), shift) {
        ('b', false) => format(MarkdownFormatAction::Bold),
        ('i', false) => format(MarkdownFormatAction::Italic),
        ('e', false) => format(MarkdownFormatAction::InlineCode),
        ('k', false) => format(MarkdownFormatAction::Link),
        ('x', true) => format(MarkdownFormatAction::Strikethrough),
        ('c', true) => format(MarkdownFormatAction::CodeBlock),
        ('z', false) => Some(KeyCommand::Undo),
        ('z', true) | ('y', false) => Some(KeyCommand::Redo),
        _ => None,
    }
}

/// Runs `cmd` against `state`.
pub(crate) fn run_command(
    state: EditorState,
    cmd: KeyCommand,
    on_submit: Option<Callback<String>>,
) {
    match cmd {
        KeyCommand::Format(action) => state.format(action),
        KeyCommand::Undo => state.undo_redo(false),
        KeyCommand::Redo => state.undo_redo(true),
        KeyCommand::Submit => {
            if let Some(cb) = on_submit {
                let _ = cb.try_call(state.text.with_untracked(Clone::clone));
            }
        }
        KeyCommand::Outdent => {
            let edit = state
                .text
                .with_untracked(|t| apply_indent(t, state.selection.peek(), true));
            state.commit(edit);
        }
    }
}

/// Handles one `KeyDown`; returns `true` when it was consumed.
pub(crate) fn handle_key_down(
    state: EditorState,
    mentions: Option<&Mentions>,
    key: &str,
    flags: EventFlags,
    on_submit: Option<Callback<String>>,
) -> bool {
    if state.composing.peek() || flags.contains(EventFlags::COMPOSING) {
        return false;
    }
    let plain = !flags.intersects(
        EventFlags::MOD_META
            .union(EventFlags::MOD_CTRL)
            .union(EventFlags::MOD_ALT),
    );
    if plain && mentions.is_some_and(|m| m.handle_key(state, key)) {
        return true;
    }
    match key_command(key, flags) {
        Some(cmd) => {
            run_command(state, cmd, on_submit);
            true
        }
        None => false,
    }
}
