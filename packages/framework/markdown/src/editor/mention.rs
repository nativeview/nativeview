//! `@mention` query detection and completion.

use nativeview_text_input::TextSelection;

use super::edit::{MarkdownEdit, to_u32};

/// Detects an active `@mention` query ending at `cursor`, returning `(at_byte_index, query)`.
///
/// Only triggers when `@` sits at the start of the buffer or after whitespace / opening
/// punctuation, and the query contains only handle characters (alphanumeric, `_`, `-`, `.`).
#[must_use]
pub fn active_mention_query(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let end = text.floor_char_boundary(cursor.min(text.len()));
    let before = &text[..end];
    let at_idx = before.rfind('@')?;
    let query = &before[at_idx + 1..];
    if !query
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return None;
    }
    if at_idx > 0 {
        let prev = before[..at_idx].chars().next_back()?;
        if !(prev.is_whitespace() || matches!(prev, '(' | '[' | '{' | '>' | ':')) {
            return None;
        }
    }
    Some((at_idx, query))
}

/// Replaces the `@query` spanning `at_byte_index..cursor` with `@handle ` and places the caret
/// after the trailing space.
#[must_use]
pub fn apply_mention_completion(
    text: &str,
    at_byte_index: usize,
    cursor: usize,
    handle: &str,
) -> MarkdownEdit {
    let start = text.floor_char_boundary(at_byte_index.min(text.len()));
    let end = text.floor_char_boundary(cursor.min(text.len())).max(start);
    let clean = handle.trim().trim_start_matches('@');
    let mut out = String::with_capacity(text.len() + clean.len() + 2);
    out.push_str(&text[..start]);
    out.push('@');
    out.push_str(clean);
    out.push(' ');
    let caret = to_u32(out.len());
    out.push_str(&text[end..]);
    MarkdownEdit::new(out, TextSelection::collapsed(caret))
}
