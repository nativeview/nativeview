//! Structural `Wrap` and `Unwrap` operations with multiline-string-safe indentation, comment
//! preservation, safety guards, unbraced `match` arm handling, and exact [`MovedRange`]s.

use std::path::Path;

use nativeview_view_syntax::{ByteSpan, LexTables, SyntaxError, ViewArg, ViewNode};

use crate::change::Change;
use crate::edit::EditError;
use crate::project::Project;

use super::StructuralEdit;
use super::format::{
    FocusMark, RawMove, detect_indent_unit, detect_newline, finalize_edit, format_wrapper_header,
    line_indent, multiline_string_spans, parse_and_validate_tag, reindent_slice, reindent_with_map,
};
use super::imports::{plan_missing_component_import, validate_element_props};
use super::locate::{ParentBlockKind, ParsedViewDoc, braces_of_block};

/// Plans wrapping the `view!` node at `target_offset` inside `tag(props...) { ... }`.
pub(crate) fn plan_wrap_in(
    src: &str,
    project: Option<&Project>,
    current_path: Option<&Path>,
    target_offset: usize,
    tag: &str,
    props: &[(String, String)],
) -> Result<StructuralEdit, EditError> {
    let tables = LexTables::tokenize(src)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let lex = tables.lex(src);
    let doc = ParsedViewDoc::parse(&lex);
    let target = doc.locate(&lex, target_offset).ok_or(EditError::NoCode)?;

    let (leading_colon, segs) = parse_and_validate_tag(tag)?;
    let is_unqualified = !leading_colon && segs.len() == 1;
    if is_unqualified && matches!(segs[0].as_str(), "Text" | "LeafNode") {
        return Err(EditError::Structure(format!(
            "cannot wrap in leaf `{}`",
            segs[0]
        )));
    }
    validate_element_props(src, project, current_path, tag, props, true)?;

    let target_span = target.node.span();
    let scope_span = doc.sites[target.site_idx].macro_span;
    let nl = detect_newline(src);
    let indent_unit = detect_indent_unit(src, scope_span);
    let base_indent = line_indent(src, target_span.start);
    let inner_indent = format!("{base_indent}{indent_unit}");
    let ml_spans = multiline_string_spans(&lex);

    let reindented_target = reindent_slice(src, target_span, base_indent, &inner_indent, &ml_spans);
    let header = format_wrapper_header(tag, props);
    let prefix = format!("{header} {{{nl}{inner_indent}");
    let replacement = format!("{prefix}{reindented_target}{nl}{base_indent}}}");

    let mut changes = vec![Change::new(target_span.start..target_span.end, replacement)];
    let raw_moves = vec![RawMove {
        change_idx: 0,
        old_start: target_span.start,
        old_end: target_span.end,
        rel_start: prefix.len(),
        rel_end: prefix.len() + reindented_target.len(),
    }];
    if let Some(import_ch) =
        plan_missing_component_import(&lex, project, current_path, tag, target_offset)
    {
        changes.push(import_ch);
    }

    finalize_edit(
        src,
        changes,
        raw_moves,
        Some(FocusMark::InChange {
            change_idx: 0,
            rel_offset: 0,
        }),
    )
}

/// Plans unwrapping the container element at `target_offset`, hoisting its children and inner
/// comments up one level with multiline-string-safe dedent and exact [`MovedRange`] per child.
pub(crate) fn plan_unwrap_in(
    src: &str,
    target_offset: usize,
    force: bool,
) -> Result<StructuralEdit, EditError> {
    let tables = LexTables::tokenize(src)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let lex = tables.lex(src);
    let doc = ParsedViewDoc::parse(&lex);
    let target = doc.locate(&lex, target_offset).ok_or(EditError::NoCode)?;

    let ViewNode::Element(el) = target.node else {
        return Err(EditError::Structure(
            "cannot unwrap a non-element node".into(),
        ));
    };
    if el.is_primitive() && matches!(el.tag_name(), "Text" | "LeafNode") {
        return Err(EditError::Structure(format!(
            "cannot unwrap leaf `{}`",
            el.tag_name()
        )));
    }
    let Some(ref cb) = el.children else {
        return Err(EditError::Structure(
            "cannot unwrap container with no children; use remove instead".into(),
        ));
    };
    if cb.children.is_empty() {
        return Err(EditError::Structure(
            "cannot unwrap empty container; use remove instead".into(),
        ));
    }

    if !force {
        check_unwrappable_without_force(el)?;
    }

    let (open_tok, close_tok) = braces_of_block(&lex, cb).ok_or_else(|| {
        EditError::Structure("cannot locate `{ ... }` delimiters of container".into())
    })?;
    let open_end = lex.tokens[open_tok].end;
    let close_start = lex.tokens[close_tok].start;
    let target_span = el.span;
    let base_indent = line_indent(src, target_span.start);
    let ml_spans = multiline_string_spans(&lex);

    // Unbraced `match` arm with > 1 hoisted children: keep `{ ... }` braces so the match arm stays
    // valid Rust (`Pat => { Child1() Child2() }`), simply stripping the outer `Node(...) ` header!
    let is_unbraced_match_multi = matches!(
        target.parent_kind,
        ParentBlockKind::MatchArm { braced: None, .. }
    ) && cb.children.len() > 1;

    if is_unbraced_match_multi {
        let open_start = lex.tokens[open_tok].start;
        let replacement = src[open_start..target_span.end].to_owned();
        let raw_moves: Vec<RawMove> = cb
            .children
            .iter()
            .map(|c| {
                let sp = c.span();
                RawMove {
                    change_idx: 0,
                    old_start: sp.start,
                    old_end: sp.end,
                    rel_start: sp.start - open_start,
                    rel_end: sp.end - open_start,
                }
            })
            .collect();
        let first_rel = raw_moves[0].rel_start;
        return finalize_edit(
            src,
            vec![Change::new(target_span.start..target_span.end, replacement)],
            raw_moves,
            Some(FocusMark::InChange {
                change_idx: 0,
                rel_offset: first_rel,
            }),
        );
    }

    let is_unbraced_match_single = matches!(
        target.parent_kind,
        ParentBlockKind::MatchArm { braced: None, .. }
    ) && cb.children.len() == 1;

    let inner_raw = &src[open_end..close_start];
    if !inner_raw.contains('\n') {
        // Inline container (`Node { A() B() }`): hoist trimmed inner content directly.
        let lead_ws = inner_raw.len() - inner_raw.trim_start().len();
        let mut trimmed = inner_raw.trim();
        if is_unbraced_match_single {
            trimmed = trimmed.trim_end_matches([',', ';']).trim_end();
        }
        let content_start = open_end + lead_ws;
        let raw_moves: Vec<RawMove> = cb
            .children
            .iter()
            .map(|c| {
                let sp = c.span();
                RawMove {
                    change_idx: 0,
                    old_start: sp.start,
                    old_end: sp.end,
                    rel_start: sp.start - content_start,
                    rel_end: sp.end - content_start,
                }
            })
            .collect();
        let first_rel = raw_moves[0].rel_start;
        return finalize_edit(
            src,
            vec![Change::new(target_span.start..target_span.end, trimmed)],
            raw_moves,
            Some(FocusMark::InChange {
                change_idx: 0,
                rel_offset: first_rel,
            }),
        );
    }

    // Multiline container: slice inner body cleanly preserving all inner comments, dedent by one
    // level (multiline-string-safe), and emit exact `MovedRange` per hoisted child!
    let slice_start = trim_leading_open_brace_newline(src, open_end, close_start);
    let mut slice_end = trim_trailing_close_brace_ws(src, slice_start, close_start);
    if is_unbraced_match_single {
        slice_end = strip_sole_child_trailing_sep(src, cb.children[0].span().end, slice_end);
    }

    // Strip leading horizontal whitespace on the very first hoisted line because `target_span.start`
    // already sits after `base_indent`!
    let first_line_ws = src[slice_start..slice_end]
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let trimmed_start = slice_start + first_line_ws;
    let inner_indent = line_indent(src, cb.children[0].span().start);
    let fallback_indent;
    let effective_from = if inner_indent.len() > base_indent.len() {
        inner_indent
    } else {
        let unit = detect_indent_unit(src, doc.sites[target.site_idx].macro_span);
        fallback_indent = format!("{base_indent}{unit}");
        fallback_indent.as_str()
    };

    let (hoisted, map) = reindent_with_map(
        src,
        ByteSpan::new(trimmed_start, slice_end),
        effective_from,
        base_indent,
        &ml_spans,
        false,
    );

    let raw_moves: Vec<RawMove> = cb
        .children
        .iter()
        .map(|c| {
            let sp = c.span();
            RawMove {
                change_idx: 0,
                old_start: sp.start,
                old_end: sp.end,
                rel_start: map.map(sp.start),
                rel_end: map.map(sp.end),
            }
        })
        .collect();
    let first_rel = raw_moves[0].rel_start;

    finalize_edit(
        src,
        vec![Change::new(target_span.start..target_span.end, hoisted)],
        raw_moves,
        Some(FocusMark::InChange {
            change_idx: 0,
            rel_offset: first_rel,
        }),
    )
}

fn check_unwrappable_without_force(
    el: &nativeview_view_syntax::ElementNode,
) -> Result<(), EditError> {
    if !el.is_primitive() || el.tag_name() != "Node" {
        return Err(EditError::Structure(format!(
            "container `{}` is not a plain `Node` (pass `force = true` to unwrap)",
            el.tag_name()
        )));
    }
    if !el.attrs.is_empty() {
        return Err(EditError::Structure(
            "container has outer attributes (pass `force = true` to unwrap)".into(),
        ));
    }
    for arg in el.args.iter().flatten() {
        if let ViewArg::Named { name, .. } = arg {
            if name.starts_with("on_") {
                return Err(EditError::Structure(format!(
                    "container has event handler `{name}` (pass `force = true` to unwrap)"
                )));
            }
            if matches!(name.as_str(), "test_id" | "key" | "ref") {
                return Err(EditError::Structure(format!(
                    "container has `{name}` prop (pass `force = true` to unwrap)"
                )));
            }
        }
    }
    Ok(())
}

/// Skips horizontal whitespace and the single newline immediately after `{`, preserving any
/// comment that sits on the same line as `{` (e.g. `Node { // inner comment\n`).
fn trim_leading_open_brace_newline(src: &str, open_end: usize, close_start: usize) -> usize {
    let mut cur = open_end;
    let bytes = src.as_bytes();
    while cur < close_start && matches!(bytes[cur], b' ' | b'\t') {
        cur += 1;
    }
    if cur < close_start && bytes[cur] == b'\r' {
        cur += 1;
    }
    if cur < close_start && bytes[cur] == b'\n' {
        cur + 1
    } else {
        open_end
    }
}

/// Trims trailing indentation and the single newline directly preceding `}` (preserving any inner
/// comments on earlier lines).
fn trim_trailing_close_brace_ws(src: &str, start: usize, close_start: usize) -> usize {
    let mut end = close_start;
    let bytes = src.as_bytes();
    while end > start && matches!(bytes[end - 1], b' ' | b'\t') {
        end -= 1;
    }
    if end > start && bytes[end - 1] == b'\n' {
        end -= 1;
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
    }
    end
}

/// Strips a trailing `,`/`;` separator (and preceding spaces) after the sole child when hoisting
/// directly into an unbraced `match` arm (`Pat => Node { Child(), },` -> `Pat => Child(),`).
fn strip_sole_child_trailing_sep(src: &str, child_end: usize, slice_end: usize) -> usize {
    let mut end = slice_end;
    let bytes = src.as_bytes();
    while end > child_end && matches!(bytes[end - 1], b' ' | b'\t') {
        end -= 1;
    }
    if end > child_end && matches!(bytes[end - 1], b',' | b';') {
        end -= 1;
        while end > child_end && matches!(bytes[end - 1], b' ' | b'\t') {
            end -= 1;
        }
        return end;
    }
    slice_end
}
