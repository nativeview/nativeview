//! Keyboard handling for [`super::MarkdownInput`]: formatting shortcuts, `Tab` / `Shift+Tab`
//! indentation, submit, undo, and mention navigation.
//!
//! `Tab`, and `Enter` / `Tab` while the mention list is open, are consumed on `KeyDown`. A plain
//! `Enter` is left to the host, which inserts `\n` natively; [`TextEditorState::bind`] turns
//! host-inserted `\n` / `\t` into the same smart edits on every platform.

use nativeview_abi::EventFlags;
use nativeview_reactive::Callback;
use nativeview_ui::text_editing::{Mentions, TextEditorState, TextKeyCommand, shortcut_letter};

use super::actions::{MarkdownFormatAction, apply_markdown_format};
use super::lines::apply_indent;

/// Applies a formatting action at the current selection.
pub(crate) fn format(state: TextEditorState, action: MarkdownFormatAction) {
    state.commit(state.peek_text(|t| apply_markdown_format(t, state.peek_selection(), action)));
}

/// The formatting action of a key chord.
fn format_action(key: &str, flags: EventFlags) -> Option<MarkdownFormatAction> {
    Some(match shortcut_letter(key, flags)? {
        ('b', false) => MarkdownFormatAction::Bold,
        ('i', false) => MarkdownFormatAction::Italic,
        ('e', false) => MarkdownFormatAction::InlineCode,
        ('k', false) => MarkdownFormatAction::Link,
        ('x', true) => MarkdownFormatAction::Strikethrough,
        ('c', true) => MarkdownFormatAction::CodeBlock,
        _ => return None,
    })
}

/// Runs the command of one key; returns whether there was one.
pub(crate) fn handle_key(
    state: TextEditorState,
    mentions: Option<&Mentions>,
    key: &str,
    flags: EventFlags,
    on_submit: Option<Callback<String>>,
) -> bool {
    if mentions.is_some_and(|m| m.handle_key(state, key, flags)) {
        return true;
    }
    if let Some(action) = format_action(key, flags) {
        format(state, action);
        return true;
    }
    let Some(command) = TextKeyCommand::from_key(key, flags) else {
        return false;
    };
    match command {
        TextKeyCommand::History(action) => state.step(action),
        TextKeyCommand::Submit => {
            if let Some(cb) = on_submit {
                let _ = cb.try_call(state.peek_text(str::to_owned));
            }
        }
        TextKeyCommand::Indent | TextKeyCommand::Outdent => {
            let outdent = command == TextKeyCommand::Outdent;
            state.commit(state.peek_text(|t| apply_indent(t, state.peek_selection(), outdent)));
        }
    }
    true
}
