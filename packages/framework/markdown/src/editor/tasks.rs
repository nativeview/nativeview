//! [`toggle_task_checkbox`]: flips the `n`-th GFM task item's checkbox in Markdown source.

use nativeview_mdx::{Frontmatter, parse_markdown_body};

use crate::blocks::tasks::visit_tasks;

/// Sets the checkbox of the `task_index`-th task list item (zero-based, document order,
/// including ordered items and items nested in lists, blockquotes, and directives) to
/// `checked`.
///
/// Task items are found with the same `nativeview-mdx` parse that [`crate::MarkdownView`]
/// renders, so indices always match its checkboxes (task-like lines in fenced or indented code
/// are not counted). Returns `None` when there is no such item or it already has the requested
/// state.
#[must_use]
pub fn toggle_task_checkbox(source: &str, task_index: usize, checked: bool) -> Option<String> {
    toggle_task_checkbox_with_demo_fallback(source, task_index, checked, true)
}

/// [`toggle_task_checkbox`] numbering tasks like a [`crate::MarkdownView`] that renders
/// `:::demo` / `<LiveDemo>` fallback blocks only when `demo_fallback` is set (no
/// [`crate::MarkdownHostContext`] renders the demos).
pub(crate) fn toggle_task_checkbox_with_demo_fallback(
    source: &str,
    task_index: usize,
    checked: bool,
    demo_fallback: bool,
) -> Option<String> {
    let parsed = parse_markdown_body(source, 1, &Frontmatter::default(), "");
    // Tasks sharing a source line (`- [ ] - [x] nested`) are visited consecutively, so the
    // target's occurrence on its line is the length of the same-line run ending at it.
    let (mut seen, mut run, mut target) = (0usize, (0usize, 0usize), None);
    visit_tasks(&parsed.blocks, demo_fallback, &mut |item| {
        run = if seen > 0 && run.0 == item.line {
            (item.line, run.1 + 1)
        } else {
            (item.line, 0)
        };
        if seen == task_index {
            target = Some(run);
        }
        seen += 1;
    });
    let (line, occurrence) = target?;
    let start = source
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum::<usize>();
    let text = source[start..].split('\n').next().unwrap_or_default();
    let (state, was) = checkbox_state(text, occurrence)?;
    if was == checked {
        return None;
    }
    let at = start + state;
    let mut out = String::with_capacity(source.len());
    out.push_str(&source[..at]);
    out.push(if checked { 'x' } else { ' ' });
    out.push_str(&source[at + 1..]);
    Some(out)
}

/// `(state_byte_offset, checked)` of the `occurrence`-th (zero-based) task checkbox on a task
/// item's first line: the `[ ]` / `[x]` / `[X]` markers in the leading run of blockquote markers,
/// list markers (`-`, `*`, `+`, `N.`, `N)`), and checkboxes separated by spaces or tabs.
fn checkbox_state(line: &str, mut occurrence: usize) -> Option<(usize, bool)> {
    let bytes = line.as_bytes();
    let ws = |mut i: usize| {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        i
    };
    let mut i = ws(0);
    loop {
        match bytes.get(i)? {
            b'>' => i = ws(i + 1),
            b'-' | b'*' | b'+' => i = ws(i + 1),
            b'0'..=b'9' => {
                let d = i + bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
                if !matches!(bytes.get(d), Some(b'.' | b')')) {
                    return None;
                }
                i = ws(d + 1);
            }
            b'[' if bytes.get(i + 2) == Some(&b']') => {
                let was = match bytes[i + 1] {
                    b' ' => false,
                    b'x' | b'X' => true,
                    _ => return None,
                };
                if occurrence == 0 {
                    return Some((i + 1, was));
                }
                occurrence -= 1;
                i = ws(i + 3);
            }
            _ => return None,
        }
    }
}
