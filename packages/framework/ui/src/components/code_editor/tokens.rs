//! Syntax token spans ([`CodeTokenKind`], [`CodeSpan`], [`resolve_line_spans`]), selection
//! range ([`CodeSelection`]), configuration ([`CodeEditorConfig`]), and keyboard outcome
//! ([`CodeEditorAction`]) shared by [`super::CodeEditorState`] and [`super::CodeEditor`].

use std::ops::Range;

use nativeview_abi::ColorRgba;

use crate::theme::Syntax;

/// Semantic syntax token kind resolved directly against [`crate::theme::Syntax`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CodeTokenKind {
    /// Unhighlighted plain source text.
    #[default]
    Plain,
    /// Language keyword (`fn`, `let`, `if`, `match`, `struct`).
    Keyword,
    /// Type, struct, enum, or trait identifier.
    TypeName,
    /// String or character literal.
    String,
    /// Line or block comment.
    Comment,
    /// Numeric literal.
    Number,
    /// Function or method identifier.
    Function,
    /// Macro invocation identifier.
    MacroName,
    /// Attribute or annotation (`#[derive(...)]`).
    Attribute,
    /// Operator or delimiter punctuation.
    Punctuation,
    /// Diff insertion foreground.
    DiffAdd,
    /// Diff deletion foreground.
    DiffDel,
}

impl CodeTokenKind {
    /// Resolves this token kind to its foreground color in `syntax`.
    #[inline]
    pub const fn color(self, syntax: &Syntax) -> ColorRgba {
        match self {
            Self::Plain => syntax.plain,
            Self::Keyword => syntax.keyword,
            Self::TypeName => syntax.type_name,
            Self::String => syntax.string,
            Self::Comment => syntax.comment,
            Self::Number => syntax.number,
            Self::Function => syntax.function,
            Self::MacroName => syntax.macro_name,
            Self::Attribute => syntax.attribute,
            Self::Punctuation => syntax.punctuation,
            Self::DiffAdd => syntax.diff_add,
            Self::DiffDel => syntax.diff_del,
        }
    }
}

/// Byte-range syntax token span relative to the start of a single line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeSpan {
    /// Inclusive line-relative UTF-8 byte start offset.
    pub start_byte: usize,
    /// Exclusive line-relative UTF-8 byte end offset.
    pub end_byte: usize,
    /// Semantic token kind mapped against [`Syntax`].
    pub kind: CodeTokenKind,
}

impl CodeSpan {
    /// Creates a new line-relative syntax span.
    #[inline]
    pub const fn new(start_byte: usize, end_byte: usize, kind: CodeTokenKind) -> Self {
        Self { start_byte, end_byte, kind }
    }
}

/// Normalizes caller-provided `raw_spans` into non-overlapping, UTF-8-aligned, gap-filled spans
/// covering `0..line.len()` inside caller-owned `out`.
pub fn resolve_line_spans(line: &str, raw_spans: &[CodeSpan], out: &mut Vec<CodeSpan>) {
    out.clear();
    let len = line.len();
    if len == 0 {
        return;
    }
    if raw_spans.is_empty() {
        out.push(CodeSpan::new(0, len, CodeTokenKind::Plain));
        return;
    }
    let mut sorted: Vec<CodeSpan> = raw_spans
        .iter()
        .copied()
        .filter_map(|s| {
            let mut a = s.start_byte.min(len);
            let mut b = s.end_byte.min(len);
            while a > 0 && !line.is_char_boundary(a) { a -= 1; }
            while b < len && !line.is_char_boundary(b) { b += 1; }
            (a < b).then_some(CodeSpan::new(a, b, s.kind))
        })
        .collect();
    sorted.sort_by_key(|s| (s.start_byte, s.end_byte));
    let mut cursor = 0usize;
    for span in sorted {
        let start = span.start_byte.max(cursor);
        let end = span.end_byte;
        if start >= end {
            continue;
        }
        if start > cursor {
            out.push(CodeSpan::new(cursor, start, CodeTokenKind::Plain));
        }
        out.push(CodeSpan::new(start, end, span.kind));
        cursor = end;
    }
    if cursor < len {
        out.push(CodeSpan::new(cursor, len, CodeTokenKind::Plain));
    }
}

/// Active editor caret / selection range expressed in UTF-8 document byte offsets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CodeSelection {
    /// Stationary selection anchor byte offset.
    pub anchor_byte: usize,
    /// Moving caret (focus) byte offset.
    pub focus_byte: usize,
}

impl CodeSelection {
    /// Creates a collapsed caret selection at `byte`.
    #[inline] pub const fn caret(byte: usize) -> Self { Self { anchor_byte: byte, focus_byte: byte } }
    /// Returns `true` when anchor and focus coincide (no text selected).
    #[inline] pub const fn is_collapsed(self) -> bool { self.anchor_byte == self.focus_byte }
    /// Lower byte bound (`min(anchor, focus)`).
    #[inline] pub const fn start_byte(self) -> usize {
        if self.anchor_byte <= self.focus_byte { self.anchor_byte } else { self.focus_byte }
    }
    /// Upper byte bound (`max(anchor, focus)`).
    #[inline] pub const fn end_byte(self) -> usize {
        if self.anchor_byte >= self.focus_byte { self.anchor_byte } else { self.focus_byte }
    }
    /// Ordered byte range `start_byte()..end_byte()`.
    #[inline] pub const fn range(self) -> Range<usize> { self.start_byte()..self.end_byte() }
}

/// Configuration for [`super::CodeEditorState`] indentation, paging, and mutability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeEditorConfig {
    /// Number of spaces per indent stop (default `4`).
    pub tab_width: usize,
    /// When `true`, `Tab` inserts spaces instead of `'\t'` (default `true`).
    pub use_spaces: bool,
    /// When `true`, `Enter` preserves leading whitespace of the current line (default `true`).
    pub auto_indent: bool,
    /// When `true`, editing commands are ignored while cursor/selection navigation stays enabled.
    pub read_only: bool,
    /// Number of lines stepped by `PageUp` / `PageDown` (default `20`).
    pub page_lines: usize,
}

impl Default for CodeEditorConfig {
    fn default() -> Self {
        Self { tab_width: 4, use_spaces: true, auto_indent: true, read_only: false, page_lines: 20 }
    }
}

/// Outcome returned by [`super::CodeEditorState::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeEditorAction {
    /// Key was not handled by the editor.
    None,
    /// Caret moved without modifying document content.
    CursorMoved,
    /// Selection range changed without modifying document content.
    SelectionChanged,
    /// Document text was edited (or undone/redone).
    ContentChanged,
}
