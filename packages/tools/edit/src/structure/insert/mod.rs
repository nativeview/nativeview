//! Structural `Insert` operation and shared sibling/child snippet insertion planner reused by
//! `Move`.

mod inline;

use std::path::Path;

use nativeview_view_syntax::{ByteSpan, Lex, LexTables, SyntaxError, ViewBlock, ViewNode};

use crate::change::Change;
use crate::edit::EditError;
use crate::project::Project;

use super::format::{
    FocusMark, RawMove, SiblingSep, block_comment_spans, detect_indent_unit, detect_newline,
    detect_sibling_sep, enclosing_block_comment, finalize_edit, format_new_element, line_indent,
    line_start, multiline_string_spans, parse_and_validate_tag, reindent_slice, token_from,
    trim_cr_line_end,
};
use super::imports::{
    plan_missing_component_import, validate_can_insert_inside, validate_element_props,
};
use super::locate::{LocatedNode, ParentBlockKind, ParsedViewDoc, braces_of_block};
use super::{Placement, StructuralEdit};

pub(crate) use inline::expand_inline_container_with_insert;

/// Planned raw changes and relative snippet/child positions produced by [`plan_insert_snippet`].
pub(crate) struct InsertSnippetPlan {
    pub(crate) changes: Vec<Change>,
    pub(crate) inserted_change_idx: usize,
    pub(crate) inserted_rel_start: usize,
    pub(crate) inserted_rel_end: usize,
    pub(crate) extra_moves: Vec<RawMove>,
}

/// Element specification for [`plan_insert_in`].
pub(crate) struct InsertSpec<'a> {
    pub(crate) tag: &'a str,
    pub(crate) props: &'a [(String, String)],
    pub(crate) text: Option<&'a str>,
}

/// Plans inserting a new `view!` element at `(target_offset, placement)` with optional project
/// context for component signature validation and missing `use` import insertion.
pub(crate) fn plan_insert_in(
    src: &str,
    project: Option<&Project>,
    current_path: Option<&Path>,
    target_offset: usize,
    placement: Placement,
    spec: InsertSpec<'_>,
) -> Result<StructuralEdit, EditError> {
    let InsertSpec { tag, props, text } = spec;
    let tables = LexTables::tokenize(src)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let lex = tables.lex(src);
    let doc = ParsedViewDoc::parse(&lex);
    let target = doc.locate(&lex, target_offset).ok_or(EditError::NoCode)?;

    let (_, _) = parse_and_validate_tag(tag)?;
    validate_element_props(
        src,
        project,
        current_path,
        tag,
        props,
        text.is_some() && !is_primitive_text(tag),
    )?;
    let rendered = format_new_element(tag, props, text)?;

    if matches!(
        placement,
        Placement::InsideFirst | Placement::InsideLast | Placement::InsideAt(_)
    ) {
        validate_can_insert_inside(src, project, current_path, target.node)?;
    }

    let ml_spans = multiline_string_spans(&lex);
    let scope_span = doc.sites[target.site_idx].macro_span;
    let plan = plan_insert_snippet(&lex, &target, scope_span, placement, &ml_spans, |_indent| {
        rendered.clone()
    })?;

    let mut changes = plan.changes;
    let moves = plan.extra_moves;
    let focus_change_idx = plan.inserted_change_idx;
    if let Some(import_ch) =
        plan_missing_component_import(&lex, project, current_path, tag, target_offset)
    {
        changes.push(import_ch);
    }
    let focus = FocusMark::InChange {
        change_idx: focus_change_idx,
        rel_offset: plan.inserted_rel_start,
    };
    finalize_edit(src, changes, moves, Some(focus))
}

fn is_primitive_text(tag: &str) -> bool {
    tag.trim() == "Text"
}

/// Plans inserting an arbitrary formatted `view!` node snippet (produced by `make_snippet` given
/// the resolved indentation string) at `(dest, placement)`.
pub(crate) fn plan_insert_snippet(
    lex: &Lex<'_>,
    dest: &LocatedNode<'_>,
    scope_span: ByteSpan,
    placement: Placement,
    ml_spans: &[ByteSpan],
    make_snippet: impl FnOnce(&str) -> String,
) -> Result<InsertSnippetPlan, EditError> {
    match placement {
        Placement::Before => {
            plan_insert_sibling(lex, dest, scope_span, true, ml_spans, make_snippet)
        }
        Placement::After => {
            plan_insert_sibling(lex, dest, scope_span, false, ml_spans, make_snippet)
        }
        Placement::InsideFirst | Placement::InsideLast | Placement::InsideAt(_) => {
            plan_insert_inside(lex, dest, scope_span, placement, ml_spans, make_snippet)
        }
    }
}

fn plan_insert_sibling(
    lex: &Lex<'_>,
    dest: &LocatedNode<'_>,
    scope_span: ByteSpan,
    before: bool,
    ml_spans: &[ByteSpan],
    make_snippet: impl FnOnce(&str) -> String,
) -> Result<InsertSnippetPlan, EditError> {
    let src = lex.src;
    let nl = detect_newline(src);
    let indent_unit = detect_indent_unit(src, scope_span);
    let target_span = dest.node.span();

    // Unbraced `match` arm (`Pat => Target()`): wrap both nodes in `{ ... }`, preserving Target's
    // `ElementId` via `MovedRange`.
    if let ParentBlockKind::MatchArm {
        match_node,
        arm_idx,
        braced: None,
    } = dest.parent_kind
    {
        let arm_span = match_node.arms[arm_idx].span;
        let arm_indent = line_indent(src, arm_span.start);
        let child_indent = format!("{arm_indent}{indent_unit}");
        let orig_indent = line_indent(src, target_span.start);
        let reindented_dest =
            reindent_slice(src, target_span, orig_indent, &child_indent, ml_spans);
        let snippet = make_snippet(&child_indent);

        let mut out = String::new();
        out.push('{');
        out.push_str(nl);
        let (ins_start, ins_end, dest_start, dest_end);
        if before {
            out.push_str(&child_indent);
            ins_start = out.len();
            out.push_str(&snippet);
            ins_end = out.len();
            out.push_str(nl);
            out.push_str(&child_indent);
            dest_start = out.len();
            out.push_str(&reindented_dest);
            dest_end = out.len();
        } else {
            out.push_str(&child_indent);
            dest_start = out.len();
            out.push_str(&reindented_dest);
            dest_end = out.len();
            out.push_str(nl);
            out.push_str(&child_indent);
            ins_start = out.len();
            out.push_str(&snippet);
            ins_end = out.len();
        }
        out.push_str(nl);
        out.push_str(arm_indent);
        out.push('}');

        return Ok(InsertSnippetPlan {
            changes: vec![Change::new(target_span.start..target_span.end, out)],
            inserted_change_idx: 0,
            inserted_rel_start: ins_start,
            inserted_rel_end: ins_end,
            extra_moves: vec![RawMove {
                change_idx: 0,
                old_start: target_span.start,
                old_end: target_span.end,
                rel_start: dest_start,
                rel_end: dest_end,
            }],
        });
    }

    let (open_tok, close_tok) = dest.parent_kind.braces().ok_or_else(|| {
        EditError::Structure("cannot insert sibling inside unbraced block".into())
    })?;
    let block_inner = &src[lex.tokens[open_tok].end..lex.tokens[close_tok].start];
    let sep = detect_sibling_sep(lex, dest.parent_block, close_tok);
    let is_inline_block = !block_inner.contains('\n');

    if is_inline_block {
        let snippet = make_snippet("");
        return Ok(inline::insert_inline_sibling(
            lex, dest, close_tok, before, sep, &snippet,
        ));
    }

    // Multiline block.
    let target_indent = line_indent(src, target_span.start);
    let snippet = make_snippet(target_indent);

    if before {
        let ls = line_start(src, target_span.start);
        let only_ws_before = src[ls..target_span.start]
            .bytes()
            .all(|b| b == b' ' || b == b'\t');
        if only_ws_before {
            let text = format!("{snippet}{}{nl}{target_indent}", sep.as_str());
            return Ok(InsertSnippetPlan {
                changes: vec![Change::new(target_span.start..target_span.start, text)],
                inserted_change_idx: 0,
                inserted_rel_start: 0,
                inserted_rel_end: snippet.len(),
                extra_moves: Vec::new(),
            });
        }
        let text = format!("{snippet}{} ", sep.as_str());
        return Ok(InsertSnippetPlan {
            changes: vec![Change::new(target_span.start..target_span.start, text)],
            inserted_change_idx: 0,
            inserted_rel_start: 0,
            inserted_rel_end: snippet.len(),
            extra_moves: Vec::new(),
        });
    }

    // `After` in multiline block: preserve any trailing `,`/`;`, trailing `// comment`, and
    // multiline `/* ... */` block comments on `dest`'s final line.
    let tok_after = token_from(lex, target_span.end);
    let sep_tok = (tok_after < close_tok
        && ((sep == SiblingSep::Comma && lex.is_punct(tok_after, b','))
            || (sep == SiblingSep::Semi && lex.is_punct(tok_after, b';')))
        && !src[target_span.end..lex.tokens[tok_after].start].contains('\n'))
    .then_some(tok_after);
    let after_sep = sep_tok.map_or(target_span.end, |t| lex.tokens[t].end);

    let mut line_end = trim_cr_line_end(src, after_sep);
    let block_comments = block_comment_spans(lex);
    while let Some(bc) = enclosing_block_comment(&block_comments, line_end) {
        let next_tok = token_from(lex, bc.end);
        let bc_line_end = trim_cr_line_end(src, bc.end);
        if next_tok < lex.len() && lex.tokens[next_tok].start < bc_line_end {
            let prefix = format!("{nl}{target_indent}");
            let text = format!("{prefix}{snippet}{}", sep.as_str());
            return Ok(InsertSnippetPlan {
                changes: vec![Change::new(bc.end..bc.end, text)],
                inserted_change_idx: 0,
                inserted_rel_start: prefix.len(),
                inserted_rel_end: prefix.len() + snippet.len(),
                extra_moves: Vec::new(),
            });
        }
        line_end = bc_line_end;
    }

    let next_tok = token_from(lex, after_sep);
    if next_tok < lex.len() && lex.tokens[next_tok].start < line_end {
        return Ok(inline::insert_inline_sibling(
            lex, dest, close_tok, false, sep, &snippet,
        ));
    }

    let trailing_sep = if sep_tok.is_some() { sep.as_str() } else { "" };
    if sep != SiblingSep::None && sep_tok.is_none() {
        if target_span.end == line_end {
            let prefix = format!("{}{nl}{target_indent}", sep.as_str());
            let text = format!("{prefix}{snippet}");
            return Ok(InsertSnippetPlan {
                changes: vec![Change::new(line_end..line_end, text)],
                inserted_change_idx: 0,
                inserted_rel_start: prefix.len(),
                inserted_rel_end: prefix.len() + snippet.len(),
                extra_moves: Vec::new(),
            });
        }
        let prefix = format!("{nl}{target_indent}");
        let text = format!("{prefix}{snippet}");
        return Ok(InsertSnippetPlan {
            changes: vec![
                Change::new(target_span.end..target_span.end, sep.as_str()),
                Change::new(line_end..line_end, text),
            ],
            inserted_change_idx: 1,
            inserted_rel_start: prefix.len(),
            inserted_rel_end: prefix.len() + snippet.len(),
            extra_moves: Vec::new(),
        });
    }

    let prefix = format!("{nl}{target_indent}");
    let text = format!("{prefix}{snippet}{trailing_sep}");
    Ok(InsertSnippetPlan {
        changes: vec![Change::new(line_end..line_end, text)],
        inserted_change_idx: 0,
        inserted_rel_start: prefix.len(),
        inserted_rel_end: prefix.len() + snippet.len(),
        extra_moves: Vec::new(),
    })
}

fn plan_insert_inside(
    lex: &Lex<'_>,
    dest: &LocatedNode<'_>,
    scope_span: ByteSpan,
    placement: Placement,
    ml_spans: &[ByteSpan],
    make_snippet: impl FnOnce(&str) -> String,
) -> Result<InsertSnippetPlan, EditError> {
    let src = lex.src;
    let nl = detect_newline(src);
    let indent_unit = detect_indent_unit(src, scope_span);
    let target_span = dest.node.span();
    let parent_indent = line_indent(src, target_span.start);
    let child_indent = format!("{parent_indent}{indent_unit}");

    let children_block: Option<&ViewBlock> = match dest.node {
        ViewNode::Element(el) => el.children.as_ref(),
        ViewNode::For(f) => Some(&f.body),
        _ => None,
    };

    let existing_len = children_block.map_or(0, |cb| cb.children.len());
    let insert_idx = match placement {
        Placement::InsideFirst => 0,
        Placement::InsideLast => existing_len,
        Placement::InsideAt(i) => {
            if i > existing_len {
                return Err(EditError::Structure(format!(
                    "child index {i} out of bounds (container has {existing_len} children)"
                )));
            }
            i
        }
        Placement::Before | Placement::After => unreachable!(),
    };

    // Case 1: element has no `{ ... }` block yet (`Node(class: "p-4")`).
    let Some(cb) = children_block else {
        let snippet = make_snippet(&child_indent);
        let prefix = format!(" {{{nl}{child_indent}");
        let text = format!("{prefix}{snippet}{nl}{parent_indent}}}");
        return Ok(InsertSnippetPlan {
            changes: vec![Change::new(target_span.end..target_span.end, text)],
            inserted_change_idx: 0,
            inserted_rel_start: prefix.len(),
            inserted_rel_end: prefix.len() + snippet.len(),
            extra_moves: Vec::new(),
        });
    };

    let (open_tok, close_tok) = braces_of_block(lex, cb).ok_or_else(|| {
        EditError::Structure("cannot locate `{ ... }` delimiters of container".into())
    })?;
    let open_end = lex.tokens[open_tok].end;
    let close_start = lex.tokens[close_tok].start;
    let inner = &src[open_end..close_start];

    // Case 2: empty container `{}` / `{ }` / `{\n    // comment\n}` / `{\n /* multi\n */ }`.
    if cb.children.is_empty() {
        let snippet = make_snippet(&child_indent);
        if inner.trim().is_empty() {
            let prefix = format!("{nl}{child_indent}");
            let text = format!("{prefix}{snippet}{nl}{parent_indent}");
            return Ok(InsertSnippetPlan {
                changes: vec![Change::new(open_end..close_start, text)],
                inserted_change_idx: 0,
                inserted_rel_start: prefix.len(),
                inserted_rel_end: prefix.len() + snippet.len(),
                extra_moves: Vec::new(),
            });
        }
        if !inner.contains('\n') {
            let prefix = format!("{nl}{child_indent}{}{nl}{child_indent}", inner.trim());
            let text = format!("{prefix}{snippet}{nl}{parent_indent}");
            return Ok(InsertSnippetPlan {
                changes: vec![Change::new(open_end..close_start, text)],
                inserted_change_idx: 0,
                inserted_rel_start: prefix.len(),
                inserted_rel_end: prefix.len() + snippet.len(),
                extra_moves: Vec::new(),
            });
        }
        let close_ls = line_start(src, close_start);
        let block_comments = block_comment_spans(lex);
        if let Some(bc) = enclosing_block_comment(&block_comments, close_ls) {
            let prefix = format!("{nl}{child_indent}");
            let text = format!("{prefix}{snippet}{nl}{parent_indent}");
            let range = if src[bc.end..close_start].trim().is_empty() {
                bc.end..close_start
            } else {
                close_start..close_start
            };
            return Ok(InsertSnippetPlan {
                changes: vec![Change::new(range, text)],
                inserted_change_idx: 0,
                inserted_rel_start: prefix.len(),
                inserted_rel_end: prefix.len() + snippet.len(),
                extra_moves: Vec::new(),
            });
        }
        let text = format!("{child_indent}{snippet}{nl}");
        return Ok(InsertSnippetPlan {
            changes: vec![Change::new(close_ls..close_ls, text)],
            inserted_change_idx: 0,
            inserted_rel_start: child_indent.len(),
            inserted_rel_end: child_indent.len() + snippet.len(),
            extra_moves: Vec::new(),
        });
    }

    // Case 3: inline non-empty container (`Node { Child() }`): expand cleanly to multiline.
    if !inner.contains('\n') {
        let sep = detect_sibling_sep(lex, cb, close_tok);
        let snippet = make_snippet(&child_indent);
        return Ok(expand_inline_container_with_insert(
            src,
            cb,
            open_end,
            close_start,
            parent_indent,
            &child_indent,
            nl,
            sep,
            insert_idx,
            &snippet,
            None,
        ));
    }

    // Case 4: multiline container with children — reduce to sibling insertion.
    let child_parent_kind = match dest.node {
        ViewNode::Element(el) => ParentBlockKind::ElementChildren {
            element: el,
            open_tok,
            close_tok,
        },
        ViewNode::For(f) => ParentBlockKind::ForBody {
            for_node: f,
            open_tok,
            close_tok,
        },
        _ => unreachable!(),
    };
    if insert_idx < cb.children.len() {
        let child_loc = LocatedNode {
            site_idx: dest.site_idx,
            node: &cb.children[insert_idx],
            parent_block: cb,
            index_in_block: insert_idx,
            parent_kind: child_parent_kind,
            ancestors: Vec::new(),
        };
        plan_insert_sibling(lex, &child_loc, scope_span, true, ml_spans, make_snippet)
    } else {
        let last_idx = cb.children.len() - 1;
        let child_loc = LocatedNode {
            site_idx: dest.site_idx,
            node: &cb.children[last_idx],
            parent_block: cb,
            index_in_block: last_idx,
            parent_kind: child_parent_kind,
            ancestors: Vec::new(),
        };
        plan_insert_sibling(lex, &child_loc, scope_span, false, ml_spans, make_snippet)
    }
}
