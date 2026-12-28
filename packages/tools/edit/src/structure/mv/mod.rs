//! Structural `Move` operation with cross-scope capture guard (both `view!` scopes and
//! intervening Rust scopes across multiple `view!` sites), overlapping-range composition (unbraced
//! `match` arms & ancestor inline containers), no-op detection, multiline-string-safe
//! re-indentation, and exact [`MovedRange`] emission.

mod scopes;

use std::path::Path;

use nativeview_view_syntax::{ByteSpan, LexTables, SyntaxError, ViewNode};

use crate::change::{Change, Patch};
use crate::edit::EditError;
use crate::project::Project;

use super::format::{
    FocusMark, RawMove, detect_indent_unit, detect_newline, detect_sibling_sep, finalize_edit,
    line_indent, multiline_string_spans, reindent_slice,
};
use super::imports::validate_can_insert_inside;
use super::insert::{expand_inline_container_with_insert, plan_insert_snippet};
use super::locate::{LocatedNode, ParsedViewDoc, braces_of_block, find_enclosing_fn};
use super::remove::plan_remove_changes;
use super::{Placement, StructuralEdit};
use scopes::{check_cross_scope_captures, check_cross_site_rust_scopes};

/// Plans moving the `view!` node at `source_offset` to `(dest_offset, placement)`.
pub(crate) fn plan_move_in(
    src: &str,
    project: Option<&Project>,
    current_path: Option<&Path>,
    source_offset: usize,
    dest_offset: usize,
    placement: Placement,
) -> Result<StructuralEdit, EditError> {
    let tables = LexTables::tokenize(src)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let lex = tables.lex(src);
    let doc = ParsedViewDoc::parse(&lex);
    let source = doc.locate(&lex, source_offset).ok_or(EditError::NoCode)?;
    let dest = doc.locate(&lex, dest_offset).ok_or(EditError::NoCode)?;

    let src_span = source.node.span();
    let dst_span = dest.node.span();

    // 1. Reject self-move and ancestor-into-descendant.
    if src_span == dst_span {
        return Err(EditError::Structure(
            "cannot move a node relative to itself".into(),
        ));
    }
    if src_span.start <= dst_span.start && dst_span.end <= src_span.end {
        return Err(EditError::Structure(
            "cannot move a node into its own descendant".into(),
        ));
    }

    // 2. Reject moving across different `#[component]` / enclosing functions.
    let src_fn = find_enclosing_fn(&lex, src_span.start);
    let dst_fn = find_enclosing_fn(&lex, dst_span.start);
    let same_fn = match (&src_fn, &dst_fn) {
        (Some(a), Some(b)) => a.name_offset == b.name_offset,
        (None, None) => true,
        _ => false,
    };
    if !same_fn {
        return Err(EditError::Structure(
            "cannot move a node across different functions or components".into(),
        ));
    }

    // 3. Validate leaf/bounds when placing Inside*.
    if matches!(
        placement,
        Placement::InsideFirst | Placement::InsideLast | Placement::InsideAt(_)
    ) {
        validate_can_insert_inside(src, project, current_path, dest.node)?;
        if let Placement::InsideAt(idx) = placement {
            let count = match dest.node {
                ViewNode::Element(el) => el.children.as_ref().map_or(0, |b| b.children.len()),
                ViewNode::For(f) => f.body.children.len(),
                _ => 0,
            };
            if idx > count {
                return Err(EditError::Structure(format!(
                    "child index {idx} out of bounds (container has {count} children)"
                )));
            }
        }
    }

    // 4. Detect no-op moves cleanly (return empty patch).
    if is_noop_move(&source, &dest, placement) {
        return Ok(StructuralEdit {
            patch: Patch::default(),
            moves: Vec::new(),
            new_focus_offset: Some(src_span.start),
        });
    }

    // 5. Cross-scope capture guards (`for`/`if let`/`match` inside `view!` AND Rust scopes across
    //    distinct `view!` sites in the same function).
    check_cross_scope_captures(&source, &dest, placement)?;
    if source.site_idx != dest.site_idx {
        check_cross_site_rust_scopes(&lex, src_fn.as_ref(), &doc, &source, &dest)?;
    }

    let ml_spans = multiline_string_spans(&lex);
    let scope_span = doc.sites[dest.site_idx].macro_span;
    let src_indent = line_indent(src, src_span.start);

    // Special case: moving a direct child inside its own inline single-line parent
    // (`Node { A() B() }`) via `Inside*` expands the parent and relocates the child cleanly.
    if matches!(
        placement,
        Placement::InsideFirst | Placement::InsideLast | Placement::InsideAt(_)
    ) && let Some(cb) = match dest.node {
        ViewNode::Element(el) => el.children.as_ref(),
        ViewNode::For(f) => Some(&f.body),
        _ => None,
    } && cb.span == source.parent_block.span
        && let Some((open_tok, close_tok)) = braces_of_block(&lex, cb)
    {
        let open_end = lex.tokens[open_tok].end;
        let close_start = lex.tokens[close_tok].start;
        if !src[open_end..close_start].contains('\n') {
            let nl = detect_newline(src);
            let indent_unit = detect_indent_unit(src, scope_span);
            let parent_indent = line_indent(src, dst_span.start);
            let child_indent = format!("{parent_indent}{indent_unit}");
            let sep = detect_sibling_sep(&lex, cb, close_tok);
            let reindented = reindent_slice(src, src_span, src_indent, &child_indent, &ml_spans);
            let rem_len = cb.children.len() - 1;
            let insert_idx = match placement {
                Placement::InsideFirst => 0,
                Placement::InsideLast => rem_len,
                Placement::InsideAt(i) => {
                    if i > source.index_in_block {
                        i - 1
                    } else {
                        i
                    }
                }
                _ => unreachable!(),
            };
            let plan = expand_inline_container_with_insert(
                src,
                cb,
                open_end,
                close_start,
                parent_indent,
                &child_indent,
                nl,
                sep,
                insert_idx,
                &reindented,
                Some(source.index_in_block),
            );
            let mut moves = plan.extra_moves;
            moves.push(RawMove {
                change_idx: plan.inserted_change_idx,
                old_start: src_span.start,
                old_end: src_span.end,
                rel_start: plan.inserted_rel_start,
                rel_end: plan.inserted_rel_end,
            });
            let focus = FocusMark::InChange {
                change_idx: plan.inserted_change_idx,
                rel_offset: plan.inserted_rel_start,
            };
            return finalize_edit(src, plan.changes, moves, Some(focus));
        }
    }

    // General case: delete source + insert verbatim re-indented slice at destination.
    let del_changes = plan_remove_changes(&lex, &source);
    let ins_plan = plan_insert_snippet(
        &lex,
        &dest,
        scope_span,
        placement,
        &ml_spans,
        |target_indent| reindent_slice(src, src_span, src_indent, target_indent, &ml_spans),
    )?;

    // When `del_changes` and `ins_plan.changes` overlap (e.g. moving a child out of an unbraced
    // `match` arm's container to Before/After that container, or moving a descendant into an
    // enclosing inline container), compose sequentially into one combined replacement `Change`
    // while preserving exact `MovedRange`s.
    if ranges_overlap(&del_changes, &ins_plan.changes) {
        return plan_composed_overlapping_move(
            src,
            src_span,
            dst_span,
            placement,
            src_indent,
            &ml_spans,
            del_changes,
        );
    }

    let offset_idx = del_changes.len();
    let mut all_changes = del_changes;
    all_changes.extend(ins_plan.changes);

    let moved_change_idx = offset_idx + ins_plan.inserted_change_idx;
    let mut raw_moves: Vec<RawMove> = ins_plan
        .extra_moves
        .into_iter()
        .map(|mut m| {
            m.change_idx += offset_idx;
            m
        })
        .collect();
    raw_moves.push(RawMove {
        change_idx: moved_change_idx,
        old_start: src_span.start,
        old_end: src_span.end,
        rel_start: ins_plan.inserted_rel_start,
        rel_end: ins_plan.inserted_rel_end,
    });

    let focus = FocusMark::InChange {
        change_idx: moved_change_idx,
        rel_offset: ins_plan.inserted_rel_start,
    };
    finalize_edit(src, all_changes, raw_moves, Some(focus))
}

fn ranges_overlap(a: &[Change], b: &[Change]) -> bool {
    for ca in a {
        for cb in b {
            let disjoint = ca.range.end <= cb.range.start || cb.range.end <= ca.range.start;
            if !disjoint {
                return true;
            }
        }
    }
    false
}

/// Applies `del_changes` first in memory, plans insertion of the verbatim original `source` onto
/// the post-deletion tree, and composes both steps into one non-overlapping `Change` with exact
/// original-to-final `MovedRange`s.
fn plan_composed_overlapping_move(
    src: &str,
    src_span: ByteSpan,
    dst_span: ByteSpan,
    placement: Placement,
    src_indent: &str,
    ml_spans: &[ByteSpan],
    mut del_changes: Vec<Change>,
) -> Result<StructuralEdit, EditError> {
    del_changes.sort_by_key(|c| (c.range.start, c.range.end));
    let del_patch = Patch::new(del_changes.clone());
    let src1 = del_patch.apply(src);

    let dst_start1 = map_forward(&del_changes, dst_span.start);
    let tables1 = LexTables::tokenize(&src1)
        .map_err(|e| EditError::Syntax(SyntaxError::from(e).to_string()))?;
    let lex1 = tables1.lex(&src1);
    let doc1 = ParsedViewDoc::parse(&lex1);
    let dest1 = doc1.locate(&lex1, dst_start1).ok_or(EditError::NoCode)?;
    let ml_spans1 = multiline_string_spans(&lex1);
    let scope_span1 = doc1.sites[dest1.site_idx].macro_span;

    let ins_plan1 = plan_insert_snippet(
        &lex1,
        &dest1,
        scope_span1,
        placement,
        &ml_spans1,
        |target_indent| reindent_slice(src, src_span, src_indent, target_indent, ml_spans),
    )?;

    let mut ins_indexed: Vec<(usize, Change)> = ins_plan1.changes.into_iter().enumerate().collect();
    ins_indexed.sort_by_key(|(_, c)| (c.range.start, c.range.end));
    let mut post_starts1 = vec![0usize; ins_indexed.len()];
    let mut delta1: isize = 0;
    for (orig_idx, c) in &ins_indexed {
        post_starts1[*orig_idx] = (c.range.start as isize + delta1) as usize;
        delta1 += c.with.len() as isize - c.range.len() as isize;
    }
    let ins_changes_sorted: Vec<Change> = ins_indexed.into_iter().map(|(_, c)| c).collect();
    let src2 = Patch::new(ins_changes_sorted.clone()).apply(&src1);

    let mut old_lo = del_changes.iter().map(|c| c.range.start).min().unwrap_or(0);
    let mut old_hi = del_changes.iter().map(|c| c.range.end).max().unwrap_or(0);
    for c in &ins_changes_sorted {
        old_lo = old_lo.min(map_backward(&del_changes, c.range.start));
        old_hi = old_hi.max(map_backward(&del_changes, c.range.end));
    }
    let total_delta = src2.len() as isize - src.len() as isize;
    let new_hi = (old_hi as isize + total_delta) as usize;

    let moved_base = post_starts1[ins_plan1.inserted_change_idx];
    let moved_start = moved_base + ins_plan1.inserted_rel_start;
    let moved_end = moved_base + ins_plan1.inserted_rel_end;

    let mut raw_moves: Vec<RawMove> = ins_plan1
        .extra_moves
        .into_iter()
        .map(|m| {
            let base = post_starts1[m.change_idx];
            RawMove {
                change_idx: 0,
                old_start: map_backward(&del_changes, m.old_start),
                old_end: map_backward(&del_changes, m.old_end),
                rel_start: base + m.rel_start - old_lo,
                rel_end: base + m.rel_end - old_lo,
            }
        })
        .collect();
    raw_moves.push(RawMove {
        change_idx: 0,
        old_start: src_span.start,
        old_end: src_span.end,
        rel_start: moved_start - old_lo,
        rel_end: moved_end - old_lo,
    });

    finalize_edit(
        src,
        vec![Change::new(old_lo..old_hi, src2[old_lo..new_hi].to_owned())],
        raw_moves,
        Some(FocusMark::InChange {
            change_idx: 0,
            rel_offset: moved_start - old_lo,
        }),
    )
}

fn map_forward(changes: &[Change], offset: usize) -> usize {
    let mut delta: isize = 0;
    for c in changes {
        if c.range.end <= offset {
            delta += c.with.len() as isize - c.range.len() as isize;
        } else if c.range.start < offset {
            return (c.range.start as isize + delta) as usize;
        } else {
            break;
        }
    }
    (offset as isize + delta) as usize
}

fn map_backward(changes: &[Change], offset_after: usize) -> usize {
    let mut delta: isize = 0;
    for c in changes {
        let new_start = (c.range.start as isize + delta) as usize;
        let new_end = new_start + c.with.len();
        if new_end <= offset_after {
            delta += c.with.len() as isize - c.range.len() as isize;
        } else if new_start < offset_after {
            return c.range.start;
        } else {
            break;
        }
    }
    (offset_after as isize - delta) as usize
}

fn is_noop_move(source: &LocatedNode<'_>, dest: &LocatedNode<'_>, placement: Placement) -> bool {
    if source.parent_block.span == dest.parent_block.span {
        match placement {
            Placement::Before if source.index_in_block + 1 == dest.index_in_block => return true,
            Placement::After if dest.index_in_block + 1 == source.index_in_block => return true,
            _ => {}
        }
    }
    let dest_children = match dest.node {
        ViewNode::Element(el) => el.children.as_ref(),
        ViewNode::For(f) => Some(&f.body),
        _ => None,
    };
    if let Some(cb) = dest_children
        && cb.span == source.parent_block.span
    {
        match placement {
            Placement::InsideFirst => return source.index_in_block == 0,
            Placement::InsideLast => return source.index_in_block + 1 == cb.children.len(),
            Placement::InsideAt(i) => {
                return i == source.index_in_block || i == source.index_in_block + 1;
            }
            Placement::Before | Placement::After => {}
        }
    }
    false
}
