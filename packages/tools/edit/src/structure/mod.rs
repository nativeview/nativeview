//! Parsed `view!` forest, persistent [`ElementId`] tracking across edits, and line-level
//! [`PlaceMove`] derivation for Tier-2 state preservation.

mod identity;
mod tree;

use std::collections::BTreeMap;

use nativeview_view_syntax::{ByteSpan, LexTables, Tok};

use crate::change::LineIndex;

pub use identity::{ElementId, ElementMap, MovedRange};
pub use tree::{ParsedSite, TreeNode, TreeNodeId, ViewForest, ViewNodeKind};

/// One line-level moved source segment in 1-based rustc display-width columns (matching
/// `nativeview_abi::PlaceMove` and [`core::panic::Location::column`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceMove {
    /// 1-based line in the new text.
    pub new_line: u32,
    /// Inclusive 1-based start column on `new_line`.
    pub new_col_from: u32,
    /// Inclusive 1-based end column on `new_line`.
    pub new_col_to: u32,
    /// 1-based line in the old text.
    pub old_line: u32,
    /// Signed column shift (`new_col - old_col`), so `old_col = new_col - col_delta`.
    pub col_delta: i32,
}

impl PlaceMove {
    /// Maps `(line, col)` in the new text back to `(old_line, old_col)` if covered by this segment.
    #[inline]
    pub fn map_to_old(&self, line: u32, col: u32) -> Option<(u32, u32)> {
        if self.new_line != line || col < self.new_col_from || col > self.new_col_to {
            return None;
        }
        let old_col = i64::from(col) - i64::from(self.col_delta);
        let old_col = u32::try_from(old_col).ok()?;
        (old_col >= 1).then_some((self.old_line, old_col))
    }
}

/// Computes exact line-level [`PlaceMove`] segments (in 1-based rustc display-width columns) from
/// matched `(old_span, new_span)` element pairs between `built_text` and `now_text`.
///
/// - Uses precomputed [`LineIndex`] tables for O(log L + line_len) position lookups.
/// - Processes narrower (inner) spans before outer spans and tracks BOTH claimed new-column ranges
///   and claimed old-column ranges so no old source slot can ever be mapped to two distinct new
///   locations.
/// - Pairs lines by exact prefix/suffix content match (never blindly zipping mismatched lines of
///   equal-line-count containers).
/// - Handles distinct first-line column delta vs body-line indent delta and preserves
///   `col_delta = 0` on continuation lines inside multiline/raw string literals (`Tok::Str |
///   Tok::RawStr` via `Lex`).
pub fn compute_place_moves(
    built_text: &str,
    now_text: &str,
    pairs: &[(ByteSpan, ByteSpan)],
) -> Vec<PlaceMove> {
    if pairs.is_empty() {
        return Vec::new();
    }
    let old_idx = LineIndex::new(built_text);
    let new_idx = LineIndex::new(now_text);
    let old_ml = multiline_string_spans(built_text);
    let new_ml = multiline_string_spans(now_text);

    // Narrowest new_span first so inner moved elements take precedence over enclosing wrappers.
    let mut sorted: Vec<(ByteSpan, ByteSpan)> = pairs
        .iter()
        .copied()
        .filter(|(o, n)| {
            o.start < o.end
                && n.start < n.end
                && o.end <= built_text.len()
                && n.end <= now_text.len()
                && built_text.is_char_boundary(o.start)
                && built_text.is_char_boundary(o.end)
                && now_text.is_char_boundary(n.start)
                && now_text.is_char_boundary(n.end)
        })
        .collect();
    sorted.sort_by_key(|(_, n)| (n.len(), n.start));

    let mut new_covered: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
    let mut old_covered: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
    let mut out: Vec<PlaceMove> = Vec::new();

    for (old_span, new_span) in sorted {
        let old_lines = split_span_lines(built_text, &old_idx, old_span);
        let new_lines = split_span_lines(now_text, &new_idx, new_span);
        let paired = pair_lines(
            built_text, now_text, &old_lines, &new_lines, &old_ml, &new_ml,
        );
        for ((old_idx_in_span, new_idx_in_span), (old_line, old_s, old_e), (new_line, new_s, new_e)) in
            paired
        {
            let old_in_str = old_idx_in_span > 0 && is_strictly_inside(&old_ml, old_s);
            let new_in_str = new_idx_in_span > 0 && is_strictly_inside(&new_ml, new_s);
            let in_str = old_in_str && new_in_str;
            let old_cs = if old_in_str || old_idx_in_span == 0 {
                old_s
            } else {
                skip_horiz_ws(built_text, old_s, old_e)
            };
            let new_cs = if new_in_str || new_idx_in_span == 0 {
                new_s
            } else {
                skip_horiz_ws(now_text, new_s, new_e)
            };
            if old_cs >= old_e || new_cs >= new_e {
                continue;
            }
            let old_slice = &built_text[old_cs..old_e];
            let new_slice = &now_text[new_cs..new_e];
            let old_col_from = old_idx.col_on_line(built_text, old_line, old_cs);
            let new_col_from = new_idx.col_on_line(now_text, new_line, new_cs);
            let new_col_to = new_idx
                .col_on_line(now_text, new_line, new_e)
                .saturating_sub(1)
                .max(new_col_from);

            if old_slice == new_slice {
                let delta = if in_str {
                    0
                } else {
                    (i64::from(new_col_from) - i64::from(old_col_from)) as i32
                };
                emit_uncovered(
                    &mut new_covered,
                    &mut old_covered,
                    &mut out,
                    new_line,
                    new_col_from,
                    new_col_to,
                    old_line,
                    delta,
                );
            } else {
                let prefix_len = common_prefix_bytes(old_slice, new_slice);
                if prefix_len > 0 {
                    let p_end_col = new_idx
                        .col_on_line(now_text, new_line, new_cs + prefix_len)
                        .saturating_sub(1)
                        .max(new_col_from);
                    let delta = if in_str {
                        0
                    } else {
                        (i64::from(new_col_from) - i64::from(old_col_from)) as i32
                    };
                    emit_uncovered(
                        &mut new_covered,
                        &mut old_covered,
                        &mut out,
                        new_line,
                        new_col_from,
                        p_end_col,
                        old_line,
                        delta,
                    );
                }
                let suffix_len =
                    common_suffix_bytes(&old_slice[prefix_len..], &new_slice[prefix_len..]);
                if suffix_len > 0 {
                    let old_suf_col = old_idx.col_on_line(built_text, old_line, old_e - suffix_len);
                    let new_suf_col = new_idx.col_on_line(now_text, new_line, new_e - suffix_len);
                    let delta = (i64::from(new_suf_col) - i64::from(old_suf_col)) as i32;
                    emit_uncovered(
                        &mut new_covered,
                        &mut old_covered,
                        &mut out,
                        new_line,
                        new_suf_col,
                        new_col_to,
                        old_line,
                        delta,
                    );
                }
            }
        }
    }

    out.sort_by_key(|m| (m.new_line, m.new_col_from));
    out
}

fn multiline_string_spans(src: &str) -> Vec<ByteSpan> {
    let Ok(tables) = LexTables::tokenize(src) else {
        return Vec::new();
    };
    let lex = tables.lex(src);
    let mut spans = Vec::new();
    for i in 0..lex.len() {
        if matches!(lex.kind(i), Tok::Str | Tok::RawStr) {
            let sp = lex.span(i);
            if sp.slice(src).contains('\n') {
                spans.push(sp);
            }
        }
    }
    spans
}

#[inline]
fn is_strictly_inside(spans: &[ByteSpan], offset: usize) -> bool {
    let idx = spans.partition_point(|s| s.start < offset);
    idx > 0 && offset < spans[idx - 1].end
}

fn split_span_lines(text: &str, idx: &LineIndex, span: ByteSpan) -> Vec<(u32, usize, usize)> {
    let mut line = idx.position(text, span.start).0;
    let mut out = Vec::new();
    let mut pos = span.start;
    while pos <= span.end {
        let nl = text[pos..span.end].find('\n');
        let raw_end = nl.map_or(span.end, |rel| pos + rel);
        let seg_end = if raw_end > pos && text.as_bytes()[raw_end - 1] == b'\r' {
            raw_end - 1
        } else {
            raw_end
        };
        out.push((line, pos, seg_end));
        match nl {
            Some(rel) => {
                pos += rel + 1;
                line += 1;
            }
            None => break,
        }
    }
    out
}

/// Pairs matching leading/trailing lines of an element's old and new spans by content equality
/// (never blindly zipping mismatched interior lines when line counts happen to be equal).
///
/// Only the element's own header line (`prefix == 0`) permits a partial prefix match (e.g.
/// `Node(class: "p-2") {` -> `Node(class: "p-4") {`) because the enclosing element identity itself
/// already matched.
fn pair_lines(
    built_text: &str,
    now_text: &str,
    old_lines: &[(u32, usize, usize)],
    new_lines: &[(u32, usize, usize)],
    old_ml: &[ByteSpan],
    new_ml: &[ByteSpan],
) -> Vec<((usize, usize), (u32, usize, usize), (u32, usize, usize))> {
    fn line_key<'a>(text: &'a str, ml: &[ByteSpan], k: usize, s: usize, e: usize) -> &'a str {
        if k == 0 || (k > 0 && is_strictly_inside(ml, s)) {
            &text[s..e]
        } else {
            &text[skip_horiz_ws(text, s, e)..e]
        }
    }
    let mut out = Vec::new();
    let min_len = old_lines.len().min(new_lines.len());
    let mut prefix = 0usize;
    while prefix < min_len {
        let (_, os, oe) = old_lines[prefix];
        let (_, ns, ne) = new_lines[prefix];
        let ok = line_key(built_text, old_ml, prefix, os, oe);
        let nk = line_key(now_text, new_ml, prefix, ns, ne);
        if ok == nk || (prefix == 0 && common_prefix_bytes(ok, nk) > 0) {
            out.push(((prefix, prefix), old_lines[prefix], new_lines[prefix]));
            prefix += 1;
        } else {
            break;
        }
    }
    let mut suffix = 0usize;
    while prefix + suffix < min_len {
        let oi = old_lines.len() - 1 - suffix;
        let ni = new_lines.len() - 1 - suffix;
        let (_, os, oe) = old_lines[oi];
        let (_, ns, ne) = new_lines[ni];
        if line_key(built_text, old_ml, oi, os, oe) == line_key(now_text, new_ml, ni, ns, ne) {
            out.push(((oi, ni), old_lines[oi], new_lines[ni]));
            suffix += 1;
        } else {
            break;
        }
    }
    out
}

#[inline]
fn skip_horiz_ws(text: &str, mut start: usize, end: usize) -> usize {
    let bytes = text.as_bytes();
    while start < end && matches!(bytes[start], b' ' | b'\t') {
        start += 1;
    }
    start
}

fn common_prefix_bytes(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .map(|(c, _)| c.len_utf8())
        .sum()
}

fn common_suffix_bytes(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(c, _)| c.len_utf8())
        .sum()
}

fn subtract_intervals(from: u32, to: u32, existing: &[(u32, u32)]) -> Vec<(u32, u32)> {
    if from > to {
        return Vec::new();
    }
    let mut pieces = vec![(from, to)];
    for &(cf, ct) in existing {
        let mut next = Vec::with_capacity(pieces.len());
        for (pf, pt) in pieces {
            if pt < cf || pf > ct {
                next.push((pf, pt));
            } else {
                if pf < cf {
                    next.push((pf, cf - 1));
                }
                if pt > ct {
                    next.push((ct + 1, pt));
                }
            }
        }
        pieces = next;
    }
    pieces
}

#[allow(clippy::too_many_arguments)]
fn emit_uncovered(
    new_covered: &mut BTreeMap<u32, Vec<(u32, u32)>>,
    old_covered: &mut BTreeMap<u32, Vec<(u32, u32)>>,
    out: &mut Vec<PlaceMove>,
    new_line: u32,
    from: u32,
    to: u32,
    old_line: u32,
    col_delta: i32,
) {
    if from > to {
        return;
    }
    let new_ranges = new_covered.entry(new_line).or_default();
    let new_pieces = subtract_intervals(from, to, new_ranges);
    if new_pieces.is_empty() {
        return;
    }
    let old_ranges = old_covered.entry(old_line).or_default();
    for (pf, pt) in new_pieces {
        let old_f = i64::from(pf) - i64::from(col_delta);
        let old_t = i64::from(pt) - i64::from(col_delta);
        if old_t < 1 {
            continue;
        }
        let clamped_old_f = old_f.max(1) as u32;
        let Ok(clamped_old_t) = u32::try_from(old_t) else {
            continue;
        };
        let old_pieces = subtract_intervals(clamped_old_f, clamped_old_t, old_ranges);
        for (opf, opt) in old_pieces {
            let Ok(nf) = u32::try_from(i64::from(opf) + i64::from(col_delta)) else {
                continue;
            };
            let Ok(nt) = u32::try_from(i64::from(opt) + i64::from(col_delta)) else {
                continue;
            };
            if nf <= nt {
                out.push(PlaceMove {
                    new_line,
                    new_col_from: nf,
                    new_col_to: nt,
                    old_line,
                    col_delta,
                });
                new_ranges.push((nf, nt));
                old_ranges.push((opf, opt));
            }
        }
    }
    new_ranges.sort_unstable();
    old_ranges.sort_unstable();
}
