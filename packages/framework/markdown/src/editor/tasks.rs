//! [`toggle_task_checkbox`]: flips the `n`-th GFM task item's checkbox in Markdown source.

use super::edit::line_end;
use super::highlight::parse_fence_line;
use super::lines::{ListMarker, parse_line_prefix};

/// Sets the checkbox of the `task_index`-th task list item (`- [ ]` / `- [x]`, zero-based,
/// document order, including items nested in lists and blockquotes) to `checked`.
///
/// Task-like lines inside fenced code blocks are not counted, so indices match the rendered
/// [`crate::MarkdownView`] checkboxes. Returns `None` when there is no such item or it already
/// has the requested state.
#[must_use]
pub fn toggle_task_checkbox(source: &str, task_index: usize, checked: bool) -> Option<String> {
    let mut fence: Option<(u8, usize)> = None;
    let mut seen = 0usize;
    let mut pos = 0usize;
    loop {
        let le = line_end(source, pos);
        let line = &source[pos..le];
        let fence_line = parse_fence_line(line);
        match (fence, fence_line) {
            (Some((ch, n)), Some((c2, n2, rest)))
                if c2 == ch && n2 >= n && rest.trim().is_empty() =>
            {
                fence = None;
            }
            (Some(_), _) => {}
            (None, Some((ch, n, _))) => fence = Some((ch, n)),
            (None, None) => {
                let p = parse_line_prefix(line);
                if let ListMarker::Task { checked: was, .. } = p.marker {
                    if seen == task_index {
                        if was == checked {
                            return None;
                        }
                        // Marker layout: `<bullet> [<state>]`; the state byte sits 3 bytes in.
                        let at = pos + p.marker_start + 3;
                        let mut out = String::with_capacity(source.len());
                        out.push_str(&source[..at]);
                        out.push(if checked { 'x' } else { ' ' });
                        out.push_str(&source[at + 1..]);
                        return Some(out);
                    }
                    seen += 1;
                }
            }
        }
        let nl = source.as_bytes()[le..].iter().position(|&b| b == b'\n')?;
        pos = le + nl + 1;
    }
}
