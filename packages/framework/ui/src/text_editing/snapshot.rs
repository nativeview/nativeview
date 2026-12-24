//! [`TextSnapshot`]: a text with its selection, which is what every edit produces and every undo
//! step keeps, plus the UTF-8 helpers edits are written with.

use nativeview_text_input::TextSelection;

/// A text with the selection that is active in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSnapshot {
    /// The whole text.
    pub text: String,
    /// Selection (UTF-8 byte offsets into [`Self::text`]).
    pub selection: TextSelection,
}

impl TextSnapshot {
    /// Creates a snapshot from `text` and `selection`.
    #[must_use]
    #[inline]
    pub const fn new(text: String, selection: TextSelection) -> Self {
        Self { text, selection }
    }

    /// Creates a snapshot with a collapsed caret at `caret`.
    #[must_use]
    #[inline]
    pub fn caret(text: String, caret: usize) -> Self {
        Self::new(text, TextSelection::collapsed(to_u32(caret)))
    }

    /// Creates a snapshot selecting `start..end`.
    #[must_use]
    #[inline]
    pub fn range(text: String, start: usize, end: usize) -> Self {
        Self::new(text, TextSelection::new(to_u32(start), to_u32(end)))
    }

    /// Reverses a non-empty forward selection when `rev` (a backward user selection stays
    /// backward through an edit).
    #[must_use]
    #[inline]
    pub fn directed(mut self, rev: bool) -> Self {
        let TextSelection { anchor, focus } = self.selection;
        if rev && anchor < focus {
            self.selection = TextSelection::new(focus, anchor);
        }
        self
    }
}

/// Saturating `usize` to `u32` offset conversion, for [`TextSelection`].
#[must_use]
#[inline]
pub fn to_u32(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Clamps `sel` to `text` char boundaries and returns ordered `(start, end)` byte offsets.
#[must_use]
#[inline]
pub fn selected_range(text: &str, sel: TextSelection) -> (usize, usize) {
    let (a, b) = sel.clamp(text).ordered();
    (a as usize, b as usize)
}

/// Returns `text[..start] + insert + text[end..]` with a single allocation.
#[must_use]
pub fn splice(text: &str, start: usize, end: usize, insert: &str) -> String {
    let mut out = String::with_capacity(text.len() - (end - start) + insert.len());
    out.push_str(&text[..start]);
    out.push_str(insert);
    out.push_str(&text[end..]);
    out
}

/// Byte offset of the start of the line containing `pos`.
#[must_use]
#[inline]
pub fn line_start(text: &str, pos: usize) -> usize {
    text.as_bytes()[..pos]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1)
}

/// Byte offset of the end of the line containing `pos` (excluding `\n` and a trailing `\r`).
#[must_use]
#[inline]
pub fn line_end(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    let nl = bytes[pos..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(text.len(), |i| pos + i);
    if nl > pos && bytes[nl - 1] == b'\r' {
        nl - 1
    } else {
        nl
    }
}

/// Detects whether `next` equals `prev` with one range `s..e` replaced by exactly `inserted`,
/// returning `(s, e)` in `prev`.
///
/// `caret_hints` are candidate post-insertion caret offsets in `next` (the host-reported caret,
/// and the pre-edit selection start + `inserted.len()`); they disambiguate repeated characters
/// (`"a\n|\n"`). Falls back to a common prefix / suffix diff. Zero allocations.
#[must_use]
pub fn locate_insertion(
    prev: &str,
    next: &str,
    inserted: &str,
    caret_hints: [usize; 2],
) -> Option<(usize, usize)> {
    let n = inserted.len();
    if next.len() < n || next.len() > prev.len() + n {
        return None;
    }
    let removed = prev.len() + n - next.len();
    let check = |c: usize| -> Option<(usize, usize)> {
        let s = c.checked_sub(n)?;
        (c <= next.len()
            && s + removed <= prev.len()
            && next.as_bytes()[s..c] == *inserted.as_bytes()
            && prev.as_bytes()[..s] == next.as_bytes()[..s]
            && prev.as_bytes()[s + removed..] == next.as_bytes()[c..])
            .then_some((s, s + removed))
    };
    if let Some(found) = caret_hints.into_iter().find_map(check) {
        return Some(found);
    }
    let prefix = prev
        .bytes()
        .zip(next.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    check(prefix + n)
}

/// Estimated caret after a native edit when the host did not report a selection: the end of
/// the changed region in `next`.
#[must_use]
pub fn caret_after_change(prev: &str, next: &str) -> usize {
    let (a, b) = (prev.as_bytes(), next.as_bytes());
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let max_suffix = a.len().min(b.len()) - prefix;
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    next.floor_char_boundary(b.len() - suffix)
}
