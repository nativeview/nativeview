//! Keyboard handling for [`super::MarkdownInput`]: formatting / history / submit shortcuts,
//! `Tab` / `Shift+Tab` indentation, and `@mention` list navigation and completion.
//!
//! `Tab`, and `Enter` / `Tab` while the mention list is open, are consumed on `KeyDown`. A plain
//! `Enter` is left to the host, which inserts `\n` natively; soft keyboards and IMEs often send
//! no key event at all, so [`super::state::EditorState::native_change`] turns host-inserted
//! `\n` / `\t` into the same smart edits on every platform.

use nativeview_abi::EventFlags;
use nativeview_reactive::Callback;

use super::actions::MarkdownFormatAction;
use super::lines::apply_indent;
use super::mentions::Mentions;
use super::state::{ENTER_INSERTS, EditorState, TAB_INSERTS};

/// Editor command bound to a key chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyCommand {
    Format(MarkdownFormatAction),
    Undo,
    Redo,
    Submit,
    Indent,
    Outdent,
}

/// Modifier of the [`super::MarkdownInput`] shortcuts (`B`, `I`, `E`, `K`, `Z`, `Enter`, ...):
/// `Cmd` on macOS / iOS (leaving `Ctrl+B` / `Ctrl+E` / `Ctrl+K` to the system text bindings),
/// `Ctrl` elsewhere, and either one on the Web (the visitor's OS is not known at build time).
pub const MARKDOWN_SHORTCUT_MODIFIER: EventFlags =
    if cfg!(any(target_os = "macos", target_os = "ios")) {
        EventFlags::MOD_META
    } else if cfg!(target_arch = "wasm32") {
        EventFlags::MOD_META.union(EventFlags::MOD_CTRL)
    } else {
        EventFlags::MOD_CTRL
    };

/// Maps a key chord to an editor command. Chords with `Alt` (`AltGr` text input on Windows) and
/// IME composition keys never match.
pub(crate) fn key_command(key: &str, flags: EventFlags) -> Option<KeyCommand> {
    if flags.contains(EventFlags::COMPOSING) || flags.contains(EventFlags::MOD_ALT) {
        return None;
    }
    let shift = flags.contains(EventFlags::MOD_SHIFT);
    if !flags.intersects(MARKDOWN_SHORTCUT_MODIFIER) {
        if flags.intersects(EventFlags::MOD_META.union(EventFlags::MOD_CTRL)) || key != "Tab" {
            return None;
        }
        return Some(if shift {
            KeyCommand::Outdent
        } else {
            KeyCommand::Indent
        });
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
        KeyCommand::Indent | KeyCommand::Outdent => {
            let outdent = cmd == KeyCommand::Outdent;
            let edit = state
                .text
                .with_untracked(|t| apply_indent(t, state.selection.peek(), outdent));
            state.commit(edit);
        }
    }
}

/// Handles one `KeyDown`; returns `true` when it was consumed (the caller then prevents the
/// host default and stops propagation).
pub(crate) fn handle_key_down(
    state: EditorState,
    mentions: Option<&Mentions>,
    key: &str,
    flags: EventFlags,
    on_submit: Option<Callback<String>>,
) -> bool {
    state.key_down();
    if state.composing.peek() || flags.contains(EventFlags::COMPOSING) {
        return false;
    }
    let plain = !flags.intersects(
        EventFlags::MOD_META
            .union(EventFlags::MOD_CTRL)
            .union(EventFlags::MOD_ALT)
            .union(EventFlags::MOD_SHIFT),
    );
    // Only unmodified `Tab` / `Enter` insert text by host default; `Shift+Tab` moves focus and
    // `Cmd/Ctrl+Enter` submits, so those never arm the echo guard.
    let inserts = match key {
        "Tab" if plain => TAB_INSERTS,
        "Enter" if plain => ENTER_INSERTS,
        _ => &[],
    };
    state.key_command(inserts, |s| {
        if plain && mentions.is_some_and(|m| m.handle_key(s, key)) {
            return true;
        }
        key_command(key, flags).is_some_and(|cmd| {
            run_command(s, cmd, on_submit);
            true
        })
    })
}
