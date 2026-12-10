//! [`toggle_task_checkbox`]: flips the `n`-th GFM task item's checkbox in Markdown source.

use nativeview_mdx::{Block, DirectiveBlock, Frontmatter, parse_markdown_body};

/// Visits the 1-based source line of every GFM task item in `blocks`, including items nested
/// inside lists, blockquotes, directives, and MDX components.
pub(crate) fn visit_task_lines(blocks: &[Block], f: &mut impl FnMut(usize)) {
    for block in blocks {
        match block {
            Block::List { items, .. } => {
                for item in items {
                    if item.checked.is_some() {
                        f(item.line);
                    }
                    visit_task_lines(&item.blocks, f);
                }
            }
            Block::Blockquote { blocks, .. }
            | Block::Directive(
                DirectiveBlock::Callout { blocks, .. }
                | DirectiveBlock::Demo { blocks, .. }
                | DirectiveBlock::Custom { blocks, .. },
            ) => visit_task_lines(blocks, f),
            Block::Directive(DirectiveBlock::Tabs { items, .. }) => {
                items.iter().for_each(|i| visit_task_lines(&i.blocks, f));
            }
            Block::Directive(DirectiveBlock::Steps { items, .. }) => {
                items.iter().for_each(|i| visit_task_lines(&i.blocks, f));
            }
            Block::Directive(DirectiveBlock::Cards { items, .. }) => {
                items.iter().for_each(|i| visit_task_lines(&i.blocks, f));
            }
            Block::Component(comp) => visit_task_lines(&comp.children, f),
            _ => {}
        }
    }
}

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
    let parsed = parse_markdown_body(source, 1, &Frontmatter::default(), "");
    let mut lines = Vec::new();
    visit_task_lines(&parsed.blocks, &mut |line| lines.push(line));
    lines.sort_unstable();
    let line = *lines.get(task_index)?;
    let start = source
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum::<usize>();
    let text = source[start..].split('\n').next().unwrap_or_default();
    let (state, was) = checkbox_state(text)?;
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

/// `(state_byte_offset, checked)` of the task checkbox on a task item's first line: the first
/// `[ ]` / `[x]` / `[X]` after the blockquote markers and list markers (`-`, `*`, `+`, `N.`,
/// `N)`) followed by spaces or tabs.
fn checkbox_state(line: &str) -> Option<(usize, bool)> {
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
                return match bytes[i + 1] {
                    b' ' => Some((i + 1, false)),
                    b'x' | b'X' => Some((i + 1, true)),
                    _ => None,
                };
            }
            _ => return None,
        }
    }
}
