//! Shared formatting, multiline/raw-string-safe re-indentation, prop validation, element
//! rendering, and atomic patch/move offset finalization for structural `view!` edits.

use std::collections::BTreeSet;

use nativeview_view_syntax::{ByteSpan, Lex, Tok, ViewBlock, is_rust_keyword};

use crate::change::{Change, Patch};
use crate::edit::{EditError, check_value};
use crate::literal::literal_like;

use super::{MovedRange, StructuralEdit};

/// Separator punctuation style observed between sibling nodes in a `ViewBlock`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SiblingSep {
    /// Newline / whitespace separated (no `,` or `;`).
    None,
    /// Comma-separated siblings.
    Comma,
    /// Semicolon-separated siblings.
    Semi,
}

impl SiblingSep {
    #[inline]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Comma => ",",
            Self::Semi => ";",
        }
    }
}

/// Detects the dominant newline sequence (`"\r\n"` vs `"\n"`) in `src`.
#[inline]
pub(crate) fn detect_newline(src: &str) -> &'static str {
    if src.contains("\r\n") { "\r\n" } else { "\n" }
}

/// Byte offset of the start of the line containing `offset`.
#[inline]
pub(crate) fn line_start(src: &str, offset: usize) -> usize {
    src[..offset].rfind('\n').map_or(0, |i| i + 1)
}

/// Leading horizontal indentation (`' '` and `'\t'`) of the line containing `offset`.
#[inline]
pub(crate) fn line_indent(src: &str, offset: usize) -> &str {
    let ls = line_start(src, offset);
    let rest = &src[ls..];
    let n = rest
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    &rest[..n]
}

/// Infers the single-level indentation unit (`"\t"`, `"  "`, or `"    "`) from lines inside
/// `scope` (falling back to the full file `src`).
pub(crate) fn detect_indent_unit(src: &str, scope: ByteSpan) -> &'static str {
    let probe = |slice: &str| -> Option<&'static str> {
        let mut prev_spaces: Option<usize> = None;
        let mut min_delta = usize::MAX;
        let mut min_nonzero = usize::MAX;
        let mut saw_two_delta = false;
        let mut saw_four_delta = false;

        for line in slice.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.trim().is_empty() {
                continue;
            }
            if line.starts_with('\t') {
                return Some("\t");
            }
            let spaces = line.bytes().take_while(|&b| b == b' ').count();
            if spaces > 0 {
                min_nonzero = min_nonzero.min(spaces);
            }
            if let Some(prev) = prev_spaces {
                let delta = spaces.abs_diff(prev);
                if delta > 0 {
                    min_delta = min_delta.min(delta);
                    if delta == 2 {
                        saw_two_delta = true;
                    } else if delta == 4 {
                        saw_four_delta = true;
                    }
                }
            }
            prev_spaces = Some(spaces);
        }

        if saw_two_delta {
            Some("  ")
        } else if saw_four_delta {
            Some("    ")
        } else if min_delta == 2 || (min_delta == usize::MAX && min_nonzero == 2) {
            Some("  ")
        } else if min_nonzero != usize::MAX {
            Some("    ")
        } else {
            None
        }
    };

    let scoped = if scope.start < scope.end && scope.end <= src.len() {
        let s = line_start(src, scope.start);
        &src[s..scope.end]
    } else {
        ""
    };
    probe(scoped).or_else(|| probe(src)).unwrap_or("    ")
}

/// Detects whether siblings inside `block` are separated by `,`, `;`, or whitespace/newlines.
pub(crate) fn detect_sibling_sep(lex: &Lex<'_>, block: &ViewBlock, close_tok: usize) -> SiblingSep {
    for child in &block.children {
        let tok = token_from(lex, child.span().end);
        if tok < close_tok {
            if lex.is_punct(tok, b',') {
                return SiblingSep::Comma;
            }
            if lex.is_punct(tok, b';') {
                return SiblingSep::Semi;
            }
        }
    }
    SiblingSep::None
}

/// First token index whose start byte offset is `>= offset`.
#[inline]
pub(crate) fn token_from(lex: &Lex<'_>, offset: usize) -> usize {
    lex.tokens.partition_point(|t| t.start < offset)
}

/// Collects byte spans of every multiline string / raw-string / byte-string / C-string literal
/// (`Tok::Str | Tok::RawStr | Tok::OtherLit` containing `"` and `\n`) in `lex`.
pub(crate) fn multiline_string_spans(lex: &Lex<'_>) -> Vec<ByteSpan> {
    let mut out = Vec::new();
    for i in 0..lex.len() {
        if matches!(lex.kind(i), Tok::Str | Tok::RawStr | Tok::OtherLit) {
            let sp = lex.span(i);
            let text = sp.slice(lex.src);
            if text.contains('\n') && (lex.kind(i) != Tok::OtherLit || text.contains('"')) {
                out.push(sp);
            }
        }
    }
    out
}

/// Scans inter-token trivia gaps in `lex` to return sorted byte spans of every nested `/* ... */`
/// block comment (never confused by `//` line comments or string literals).
pub(crate) fn block_comment_spans(lex: &Lex<'_>) -> Vec<ByteSpan> {
    let mut out = Vec::new();
    let mut prev_end = 0usize;
    for i in 0..=lex.len() {
        let gap_end = if i < lex.len() {
            lex.tokens[i].start
        } else {
            lex.src.len()
        };
        if gap_end > prev_end {
            scan_gap_block_comments(lex.src, prev_end, gap_end, &mut out);
        }
        if i < lex.len() {
            prev_end = lex.tokens[i].end;
        }
    }
    out
}

fn scan_gap_block_comments(src: &str, start: usize, end: usize, out: &mut Vec<ByteSpan>) {
    let bytes = src.as_bytes();
    let mut i = start;
    while i + 1 < end {
        if bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < end && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let c_start = i;
            let mut depth = 1usize;
            i += 2;
            while i + 1 < end && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(ByteSpan::new(c_start, if depth == 0 { i } else { end }));
            continue;
        }
        i += 1;
    }
}

/// End of the line starting at `from`, stripping a trailing `\r` if present.
#[inline]
pub(crate) fn trim_cr_line_end(src: &str, from: usize) -> usize {
    let raw = src[from..].find('\n').map_or(src.len(), |i| from + i);
    if raw > from && src.as_bytes()[raw - 1] == b'\r' {
        raw - 1
    } else {
        raw
    }
}

/// Returns the block comment span strictly enclosing `offset`, if any.
#[inline]
pub(crate) fn enclosing_block_comment(spans: &[ByteSpan], offset: usize) -> Option<ByteSpan> {
    let idx = spans.partition_point(|s| s.start < offset);
    if idx > 0 && offset < spans[idx - 1].end {
        Some(spans[idx - 1])
    } else {
        None
    }
}

/// Returns `true` when `offset` sits strictly inside one of the sorted `spans`.
#[inline]
pub(crate) fn is_strictly_inside(spans: &[ByteSpan], offset: usize) -> bool {
    let idx = spans.partition_point(|s| s.start < offset);
    idx > 0 && offset < spans[idx - 1].end
}

/// One verbatim copied segment produced by [`reindent_with_map`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct CopiedSeg {
    old_start: usize,
    old_end: usize,
    out_start: usize,
}

/// Piecewise byte-offset map from pre-edit offsets inside a re-indented slice to relative byte
/// offsets inside the re-indented output string.
#[derive(Debug, Clone, Default)]
pub(crate) struct ReindentMap {
    segs: Vec<CopiedSeg>,
    out_len: usize,
}

impl ReindentMap {
    /// Maps an original source byte offset inside the re-indented slice to its exact relative byte
    /// offset inside the re-indented string.
    pub(crate) fn map(&self, old_offset: usize) -> usize {
        for seg in &self.segs {
            if old_offset < seg.old_start {
                return seg.out_start;
            }
            if old_offset <= seg.old_end {
                return seg.out_start + (old_offset - seg.old_start);
            }
        }
        self.out_len
    }
}

/// Re-indents `src[span.start..span.end]` from `from_indent` to `to_indent`, NEVER modifying
/// indentation on lines whose start offset lies strictly inside a multiline string literal
/// (`Tok::Str | Tok::RawStr`).
///
/// Line 0 of `span` starts at `span.start` (callers place `to_indent` before line 0 if `span`
/// starts at a non-whitespace token; set `reindent_first_line = true` when `span.start` begins at a
/// line start with leading whitespace).
pub(crate) fn reindent_with_map(
    src: &str,
    span: ByteSpan,
    from_indent: &str,
    to_indent: &str,
    ml_spans: &[ByteSpan],
    reindent_first_line: bool,
) -> (String, ReindentMap) {
    let raw = &src[span.start..span.end];
    let mut out = String::with_capacity(raw.len() + 32);
    let mut segs = Vec::new();
    let mut rel = 0usize;
    let mut line_idx = 0usize;

    while rel < raw.len() {
        let next_nl = raw[rel..].find('\n').map(|i| rel + i + 1);
        let end_rel = next_nl.unwrap_or(raw.len());
        let line = &raw[rel..end_rel];
        let abs = span.start + rel;

        let keep_verbatim =
            (line_idx == 0 && !reindent_first_line) || is_strictly_inside(ml_spans, abs);

        if keep_verbatim {
            let out_start = out.len();
            out.push_str(line);
            segs.push(CopiedSeg {
                old_start: abs,
                old_end: abs + line.len(),
                out_start,
            });
        } else {
            let content_end = line.trim_end_matches(['\r', '\n']).len();
            if line[..content_end].bytes().all(|b| b == b' ' || b == b'\t') {
                // Blank line: emit only line ending (no trailing horizontal whitespace).
                let out_start = out.len();
                out.push_str(&line[content_end..]);
                segs.push(CopiedSeg {
                    old_start: abs + content_end,
                    old_end: abs + line.len(),
                    out_start,
                });
            } else {
                let ws_len = line[..content_end]
                    .bytes()
                    .take_while(|&b| b == b' ' || b == b'\t')
                    .count();
                let strip = strip_indent_bytes(&line[..ws_len], from_indent);
                out.push_str(to_indent);
                let out_start = out.len();
                out.push_str(&line[strip..]);
                segs.push(CopiedSeg {
                    old_start: abs + strip,
                    old_end: abs + line.len(),
                    out_start,
                });
            }
        }

        rel = end_rel;
        line_idx += 1;
    }

    let out_len = out.len();
    (out, ReindentMap { segs, out_len })
}

/// Convenience wrapper around [`reindent_with_map`] when only the re-indented string is needed.
pub(crate) fn reindent_slice(
    src: &str,
    span: ByteSpan,
    from_indent: &str,
    to_indent: &str,
    ml_spans: &[ByteSpan],
) -> String {
    reindent_with_map(src, span, from_indent, to_indent, ml_spans, false).0
}

fn strip_indent_bytes(ws: &str, from_indent: &str) -> usize {
    if ws.starts_with(from_indent) {
        return from_indent.len();
    }
    // Strip matching visual indentation columns up to `from_indent`'s width (tab = 4 cols).
    let target_cols: usize = from_indent
        .bytes()
        .map(|b| if b == b'\t' { 4 } else { 1 })
        .sum();
    let mut cols = 0usize;
    let mut bytes = 0usize;
    for b in ws.bytes() {
        let w = if b == b'\t' { 4 } else { 1 };
        if cols + w > target_cols {
            break;
        }
        cols += w;
        bytes += 1;
    }
    bytes
}

/// Validates a `view!` element/component tag path (e.g. `"Node"`, `"ui::Card"`, `"::crate::Badge"`)
/// and returns `(leading_colon, segments)`.
pub(crate) fn parse_and_validate_tag(tag: &str) -> Result<(bool, Vec<String>), EditError> {
    let trimmed = tag.trim();
    if trimmed.is_empty() {
        return Err(EditError::Structure("element tag cannot be empty".into()));
    }
    let (leading_colon, rest) = match trimmed.strip_prefix("::") {
        Some(r) => (true, r),
        None => (false, trimmed),
    };
    let mut segments = Vec::new();
    for seg in rest.split("::") {
        if seg.is_empty() {
            return Err(EditError::Structure(format!(
                "invalid element tag `{trimmed}`"
            )));
        }
        let ok_path_kw = matches!(seg, "crate" | "self" | "super");
        if !ok_path_kw && (is_rust_keyword(seg) || syn::parse_str::<syn::Ident>(seg).is_err()) {
            return Err(EditError::Structure(format!(
                "invalid identifier `{seg}` in element tag `{trimmed}`"
            )));
        }
        segments.push(seg.to_owned());
    }
    if matches!(
        segments.last().map(String::as_str),
        None | Some("crate" | "self" | "super")
    ) {
        return Err(EditError::Structure(format!(
            "element tag `{trimmed}` must end with an element or component name"
        )));
    }
    Ok((leading_colon, segments))
}

/// Validates prop names (unique valid Rust idents) and prop expression syntax via [`check_value`].
pub(crate) fn validate_props_syntax(props: &[(String, String)]) -> Result<(), EditError> {
    let mut seen = BTreeSet::new();
    for (name, value) in props {
        if name.is_empty() || is_rust_keyword(name) || syn::parse_str::<syn::Ident>(name).is_err() {
            return Err(EditError::Structure(format!(
                "`{name}` is not a valid prop name"
            )));
        }
        if !seen.insert(name.as_str()) {
            return Err(EditError::Structure(format!("duplicate prop `{name}`")));
        }
        check_value(value)?;
    }
    Ok(())
}

/// Formats a static Rust string literal for `view!` text, escaping `{` / `}` so it never becomes
/// an unintended interpolation.
pub(crate) fn format_view_text_literal(text: &str) -> String {
    let escaped = text.replace('{', "{{").replace('}', "}}");
    literal_like("\"\"", &escaped)
}

/// Renders a newly inserted `view!` element with optional named props and optional text content.
pub(crate) fn format_new_element(
    tag: &str,
    props: &[(String, String)],
    text: Option<&str>,
) -> Result<String, EditError> {
    let (_, segs) = parse_and_validate_tag(tag)?;
    let leaf = segs.last().map(String::as_str).unwrap_or("");
    let is_unqualified = segs.len() == 1 && !tag.trim().starts_with("::");

    if is_unqualified && leaf == "LeafNode" && text.is_some() {
        return Err(EditError::Structure(
            "`LeafNode` cannot contain text or children".into(),
        ));
    }

    let mut args = Vec::new();
    if is_unqualified && leaf == "Text" {
        if let Some(t) = text {
            args.push(format_view_text_literal(t));
        }
        for (k, v) in props {
            args.push(format!("{k}: {}", v.trim()));
        }
        return Ok(format!("{}({})", tag.trim(), args.join(", ")));
    }

    for (k, v) in props {
        args.push(format!("{k}: {}", v.trim()));
    }
    let header = if args.is_empty() {
        tag.trim().to_owned()
    } else {
        format!("{}({})", tag.trim(), args.join(", "))
    };

    if let Some(t) = text {
        let lit = format_view_text_literal(t);
        Ok(format!("{header} {{ {lit} }}"))
    } else if args.is_empty() {
        if is_unqualified && leaf == "Node" {
            Ok(format!("{header} {{}}"))
        } else {
            Ok(format!("{header}()"))
        }
    } else {
        Ok(header)
    }
}

/// Formats a wrapper header (`Node`, `Node(class: "p-4")`, `Card(title: "X")`).
pub(crate) fn format_wrapper_header(tag: &str, props: &[(String, String)]) -> String {
    if props.is_empty() {
        tag.trim().to_owned()
    } else {
        let args: Vec<String> = props
            .iter()
            .map(|(k, v)| format!("{k}: {}", v.trim()))
            .collect();
        format!("{}({})", tag.trim(), args.join(", "))
    }
}

/// A pre-finalization moved range anchored relative to one `Change`'s replacement string.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RawMove {
    pub(crate) change_idx: usize,
    pub(crate) old_start: usize,
    pub(crate) old_end: usize,
    pub(crate) rel_start: usize,
    pub(crate) rel_end: usize,
}

/// Where the post-edit focus offset sits relative to a change.
#[derive(Debug, Clone, Copy)]
pub(crate) enum FocusMark {
    /// Relative byte offset inside `changes[change_idx].with`.
    InChange {
        change_idx: usize,
        rel_offset: usize,
    },
}

/// Sorts `changes` into a valid non-overlapping [`Patch`] and resolves all [`RawMove`]s and
/// [`FocusMark`] into exact post-patch byte coordinates (accounting for every earlier change, such
/// as an auto-added `use` import at the top of the file).
pub(crate) fn finalize_edit(
    src: &str,
    changes: Vec<Change>,
    raw_moves: Vec<RawMove>,
    focus: Option<FocusMark>,
) -> Result<StructuralEdit, EditError> {
    let mut indexed: Vec<(usize, Change)> = changes.into_iter().enumerate().collect();
    indexed.sort_by_key(|(_, c)| (c.range.start, c.range.end));

    // Validate bounds and UTF-8 char boundaries BEFORE slicing or overlap checks.
    for (_, c) in &indexed {
        if c.range.start > c.range.end
            || c.range.end > src.len()
            || !src.is_char_boundary(c.range.start)
            || !src.is_char_boundary(c.range.end)
        {
            return Err(EditError::Structure(
                "internal error: structural patch out of bounds".into(),
            ));
        }
    }

    // Verify changes are strictly non-overlapping.
    for pair in indexed.windows(2) {
        if pair[0].1.range.end > pair[1].1.range.start {
            return Err(EditError::Structure(
                "internal error: overlapping structural edit ranges".into(),
            ));
        }
    }

    // Compute exact post-patch start offset of each original change index.
    let mut post_starts = vec![0usize; indexed.len()];
    let mut delta: isize = 0;
    for (orig_idx, c) in &indexed {
        let start = (c.range.start as isize + delta) as usize;
        post_starts[*orig_idx] = start;
        delta += c.with.len() as isize - c.range.len() as isize;
    }

    let sorted_changes: Vec<Change> = indexed
        .into_iter()
        .map(|(_, c)| c)
        .filter(|c| src[c.range.clone()] != c.with)
        .collect();
    let patch = Patch::new(sorted_changes);
    if !patch.fits(src) {
        return Err(EditError::Structure(
            "internal error: structural patch out of bounds".into(),
        ));
    }

    let moves: Vec<MovedRange> = raw_moves
        .into_iter()
        .map(|m| {
            let base = post_starts[m.change_idx];
            MovedRange {
                old_start: m.old_start,
                old_end: m.old_end,
                new_start: base + m.rel_start,
                new_end: base + m.rel_end,
            }
        })
        .collect();

    let new_focus_offset = focus.map(|f| match f {
        FocusMark::InChange {
            change_idx,
            rel_offset,
        } => post_starts[change_idx] + rel_offset,
    });

    Ok(StructuralEdit {
        patch,
        moves,
        new_focus_offset,
    })
}
