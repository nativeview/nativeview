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

/// Shared UTF-8 char-boundary floor helper clamping `idx` to `0..=s.len()`.
#[inline]
pub(super) fn floor_char_boundary(s: &str, idx: usize) -> usize {
    s.floor_char_boundary(idx.min(s.len()))
}

/// Shared UTF-8 char-boundary ceiling helper clamping `idx` to `0..=s.len()`.
#[inline]
pub(super) fn ceil_char_boundary(s: &str, idx: usize) -> usize {
    s.ceil_char_boundary(idx.min(s.len()))
}

/// Normalizes caller-provided `raw_spans` into non-overlapping, UTF-8-aligned, gap-filled spans
/// covering `0..line.len()` inside caller-owned `out`.
///
/// Uses a zero-allocation fast path when `raw_spans` are already valid, UTF-8-aligned, and
/// sorted without overlaps.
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

    // Zero-allocation fast path when spans are already valid, aligned, and non-overlapping.
    let mut prev_end = 0usize;
    let fast_valid = raw_spans.iter().all(|s| {
        let ok = s.start_byte < s.end_byte
            && s.end_byte <= len
            && s.start_byte >= prev_end
            && line.is_char_boundary(s.start_byte)
            && line.is_char_boundary(s.end_byte);
        prev_end = s.end_byte;
        ok
    });
    if fast_valid {
        let mut cursor = 0usize;
        for &span in raw_spans {
            if span.start_byte > cursor {
                out.push(CodeSpan::new(cursor, span.start_byte, CodeTokenKind::Plain));
            }
            out.push(span);
            cursor = span.end_byte;
        }
        if cursor < len {
            out.push(CodeSpan::new(cursor, len, CodeTokenKind::Plain));
        }
        return;
    }

    let mut sorted: Vec<CodeSpan> = raw_spans
        .iter()
        .copied()
        .filter_map(|s| {
            // Reject inverted, empty, or past-end spans BEFORE char-boundary snapping so
            // mid-UTF-8 empty/inverted spans can never expand to cover a character.
            if s.start_byte >= s.end_byte || s.start_byte >= len {
                return None;
            }
            let a = floor_char_boundary(line, s.start_byte);
            let b = ceil_char_boundary(line, s.end_byte);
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

/// Rendered text segment combining a resolved syntax span with active selection state.
#[cfg(feature = "virtual-list")]
#[derive(Clone, PartialEq, Eq)]
pub(super) struct RenderedSegment {
    pub(super) text: String,
    pub(super) kind: CodeTokenKind,
    pub(super) selected: bool,
}

/// Splits pre-resolved syntax `spans` against an optional line-relative selection range without
/// re-invoking the line tokenizer.
#[cfg(feature = "virtual-list")]
pub(super) fn build_line_segments_from_spans(
    line: &str,
    spans: &[CodeSpan],
    sel_range: Option<(usize, usize)>,
) -> Vec<RenderedSegment> {
    if line.is_empty() {
        return Vec::new();
    }
    let clamped_sel = sel_range.and_then(|(a, b)| {
        let sa = floor_char_boundary(line, a);
        let sb = floor_char_boundary(line, b);
        (sa < sb).then_some((sa, sb))
    });
    let mut out = Vec::with_capacity(spans.len() + 2);
    for &span in spans {
        match clamped_sel {
            Some((sa, sb)) if sa < span.end_byte && sb > span.start_byte => {
                if span.start_byte < sa {
                    out.push(RenderedSegment {
                        text: line[span.start_byte..sa].to_owned(),
                        kind: span.kind,
                        selected: false,
                    });
                }
                let mid_a = span.start_byte.max(sa);
                let mid_b = span.end_byte.min(sb);
                if mid_a < mid_b {
                    out.push(RenderedSegment {
                        text: line[mid_a..mid_b].to_owned(),
                        kind: span.kind,
                        selected: true,
                    });
                }
                if sb < span.end_byte {
                    out.push(RenderedSegment {
                        text: line[sb..span.end_byte].to_owned(),
                        kind: span.kind,
                        selected: false,
                    });
                }
            }
            _ => {
                out.push(RenderedSegment {
                    text: line[span.start_byte..span.end_byte].to_owned(),
                    kind: span.kind,
                    selected: false,
                });
            }
        }
    }
    out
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
    /// When `true`, `Tab`/`Shift+Tab` indents/outdents unless `Escape` or `Ctrl+M` enables focus
    /// movement (WCAG 2.1.2 keyboard escape). When `false`, `Tab` always moves focus out.
    pub tab_inserts_indent: bool,
    /// Number of lines stepped by `PageUp` / `PageDown` (default `20`).
    pub page_lines: usize,
}

impl Default for CodeEditorConfig {
    fn default() -> Self {
        Self {
            tab_width: 4,
            use_spaces: true,
            auto_indent: true,
            read_only: false,
            tab_inserts_indent: true,
            page_lines: 20,
        }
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
    /// `Escape` or `Ctrl+M` toggled Tab focus-escape mode (WCAG 2.1.2).
    TabFocusModeToggled,
}
