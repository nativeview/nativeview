//! Three-way line merge `(base, local, upstream)` built directly on the linear-space Myers diff
//! engine ([`super::diff::myers_diff`]).
//!
//! Non-overlapping edits on `local` and `upstream` merge cleanly; identical edits on both sides
//! collapse without false conflicts; overlapping conflicting edits emit standard
//! `<<<<<<< local` / `=======` / `>>>>>>> upstream` conflict markers and never silently drop
//! local customizations.

use std::ops::Range;

use super::diff::{myers_diff, EditOp};

/// Result of a three-way line merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeResult {
    /// Merged UTF-8 text (containing standard conflict markers if `conflicts > 0`).
    pub text: String,
    /// Number of conflicting hunks emitted.
    pub conflicts: usize,
}

impl MergeResult {
    /// Returns `true` when the merge completed with zero conflicts.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.conflicts == 0
    }
}

#[derive(Debug, Clone)]
struct Hunk<'a> {
    base: Range<usize>,
    lines: Vec<&'a str>,
}

/// Converts a Myers edit script from `base` -> `target` into sorted, non-overlapping [`Hunk`]s
/// keyed by line ranges in `base`.
fn extract_hunks<'a>(ops: &[EditOp<'a>]) -> Vec<Hunk<'a>> {
    let mut hunks = Vec::new();
    let mut base_idx = 0usize;
    let mut open: Option<Hunk<'a>> = None;

    for &op in ops {
        match op {
            EditOp::Equal(_) => {
                if let Some(h) = open.take() {
                    hunks.push(h);
                }
                base_idx += 1;
            }
            EditOp::Delete(_) => {
                let h = open.get_or_insert_with(|| Hunk {
                    base: base_idx..base_idx,
                    lines: Vec::new(),
                });
                base_idx += 1;
                h.base.end = base_idx;
            }
            EditOp::Insert(line) => {
                let h = open.get_or_insert_with(|| Hunk {
                    base: base_idx..base_idx,
                    lines: Vec::new(),
                });
                h.lines.push(line);
            }
        }
    }
    if let Some(h) = open {
        hunks.push(h);
    }
    hunks
}

/// Returns `true` when hunk `h` overlaps or collides with the active cluster span `span`.
fn overlaps_span(span: &Range<usize>, h: &Hunk<'_>) -> bool {
    if span.start == span.end && h.base.start == h.base.end {
        span.start == h.base.start
    } else if span.start == span.end {
        h.base.start <= span.start && span.start < h.base.end
    } else if h.base.start == h.base.end {
        span.start < h.base.start && h.base.start < span.end
    } else {
        span.start < h.base.end && h.base.start < span.end
    }
}

/// Reconstructs one side's lines across `base[span]` by applying its sorted non-overlapping hunks.
fn apply_hunks_in_span<'a>(
    base: &[&'a str],
    span: &Range<usize>,
    hunks: &[&Hunk<'a>],
) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut cursor = span.start;
    for h in hunks {
        if h.base.start > cursor {
            out.extend_from_slice(&base[cursor..h.base.start]);
        }
        out.extend_from_slice(&h.lines);
        cursor = h.base.end;
    }
    if cursor < span.end {
        out.extend_from_slice(&base[cursor..span.end]);
    }
    out
}

/// Returns `true` when `text` contains unresolved three-way merge conflict markers
/// (`<<<<<<<`, `=======`, `>>>>>>>`) so `nv add --update` refuses to run again until resolved.
#[must_use]
pub fn has_conflict_markers(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim_end_matches('\r');
        trimmed.starts_with("<<<<<<< ")
            || trimmed == "<<<<<<<"
            || trimmed == "======="
            || trimmed.starts_with(">>>>>>> ")
            || trimmed == ">>>>>>>"
    })
}

/// Detects the dominant line ending of `text` (CRLF only if CRLF lines strictly outnumber
/// LF-only lines), falling back to `fallback` when `text` has no newlines.
fn dominant_line_ending(text: &str, fallback: &str) -> &'static str {
    let crlf = text.matches("\r\n").count();
    let total_lf = text.matches('\n').count();
    if total_lf > 0 {
        let lf_only = total_lf - crlf;
        return if crlf > lf_only { "\r\n" } else { "\n" };
    }
    let fb_crlf = fallback.matches("\r\n").count();
    let fb_total = fallback.matches('\n').count();
    if fb_total > 0 && fb_crlf > fb_total - fb_crlf {
        "\r\n"
    } else {
        "\n"
    }
}

/// Performs a three-way line merge of `(base, local, upstream)` reusing linear-space Myers diff.
#[must_use]
pub fn three_way_merge(base: &str, local: &str, upstream: &str) -> MergeResult {
    if local == upstream {
        return MergeResult {
            text: local.to_owned(),
            conflicts: 0,
        };
    }
    if base == local {
        return MergeResult {
            text: upstream.to_owned(),
            conflicts: 0,
        };
    }
    if base == upstream {
        return MergeResult {
            text: local.to_owned(),
            conflicts: 0,
        };
    }

    let nl = dominant_line_ending(local, base);
    let trailing_nl = local.ends_with('\n') || (local.is_empty() && upstream.ends_with('\n'));

    let base_lines: Vec<&str> = base.lines().collect();
    let local_lines: Vec<&str> = local.lines().collect();
    let upstream_lines: Vec<&str> = upstream.lines().collect();

    let local_ops = myers_diff(&base_lines, &local_lines);
    let upstream_ops = myers_diff(&base_lines, &upstream_lines);
    let local_hunks = extract_hunks(&local_ops);
    let upstream_hunks = extract_hunks(&upstream_ops);

    let mut out_lines: Vec<&str> = Vec::with_capacity(local_lines.len().max(upstream_lines.len()));
    let mut conflicts = 0usize;
    let mut cursor = 0usize;
    let mut li = 0usize;
    let mut ui = 0usize;

    while li < local_hunks.len() || ui < upstream_hunks.len() {
        let take_local = match (local_hunks.get(li), upstream_hunks.get(ui)) {
            (Some(l), Some(u)) => {
                (l.base.start, l.base.end) <= (u.base.start, u.base.end)
            }
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };

        let mut span = if take_local {
            local_hunks[li].base.clone()
        } else {
            upstream_hunks[ui].base.clone()
        };
        let mut l_cluster: Vec<&Hunk<'_>> = Vec::new();
        let mut u_cluster: Vec<&Hunk<'_>> = Vec::new();
        if take_local {
            l_cluster.push(&local_hunks[li]);
            li += 1;
        } else {
            u_cluster.push(&upstream_hunks[ui]);
            ui += 1;
        }

        // Expand the connected overlap component across both sides.
        loop {
            let mut grew = false;
            while li < local_hunks.len() && overlaps_span(&span, &local_hunks[li]) {
                span.start = span.start.min(local_hunks[li].base.start);
                span.end = span.end.max(local_hunks[li].base.end);
                l_cluster.push(&local_hunks[li]);
                li += 1;
                grew = true;
            }
            while ui < upstream_hunks.len() && overlaps_span(&span, &upstream_hunks[ui]) {
                span.start = span.start.min(upstream_hunks[ui].base.start);
                span.end = span.end.max(upstream_hunks[ui].base.end);
                u_cluster.push(&upstream_hunks[ui]);
                ui += 1;
                grew = true;
            }
            if !grew {
                break;
            }
        }

        if span.start > cursor {
            out_lines.extend_from_slice(&base_lines[cursor..span.start]);
        }

        if l_cluster.is_empty() {
            let chunk = apply_hunks_in_span(&base_lines, &span, &u_cluster);
            out_lines.extend(chunk);
        } else if u_cluster.is_empty() {
            let chunk = apply_hunks_in_span(&base_lines, &span, &l_cluster);
            out_lines.extend(chunk);
        } else {
            let l_chunk = apply_hunks_in_span(&base_lines, &span, &l_cluster);
            let u_chunk = apply_hunks_in_span(&base_lines, &span, &u_cluster);
            if l_chunk == u_chunk {
                out_lines.extend(l_chunk);
            } else {
                conflicts += 1;
                out_lines.push("<<<<<<< local");
                out_lines.extend(l_chunk);
                out_lines.push("=======");
                out_lines.extend(u_chunk);
                out_lines.push(">>>>>>> upstream");
            }
        }
        cursor = span.end;
    }

    if cursor < base_lines.len() {
        out_lines.extend_from_slice(&base_lines[cursor..]);
    }

    let mut text = out_lines.join(nl);
    if trailing_nl && !text.is_empty() {
        text.push_str(nl);
    }
    MergeResult { text, conflicts }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_overlapping_local_and_upstream_edits_merge_cleanly() {
        let base = "line 1\nline 2\nline 3\nline 4\nline 5\n";
        let local = "line 1 (local)\nline 2\nline 3\nline 4\nline 5\n";
        let upstream = "line 1\nline 2\nline 3\nline 4\nline 5 (upstream)\n";
        let merged = three_way_merge(base, local, upstream);
        assert!(merged.is_clean(), "expected 0 conflicts: {merged:?}");
        assert_eq!(
            merged.text,
            "line 1 (local)\nline 2\nline 3\nline 4\nline 5 (upstream)\n"
        );
    }

    #[test]
    fn identical_concurrent_edits_collapse_without_conflict() {
        let base = "a\nb\nc\n";
        let local = "a\nB_BOTH\nc\n";
        let upstream = "a\nB_BOTH\nc\n";
        let merged = three_way_merge(base, local, upstream);
        assert!(merged.is_clean());
        assert_eq!(merged.text, "a\nB_BOTH\nc\n");
    }

    #[test]
    fn overlapping_conflicting_edits_emit_standard_conflict_markers() {
        let base = "fn btn() {\n    class: \"bg-primary px-4\"\n}\n";
        let local = "fn btn() {\n    class: \"bg-accent px-6\"\n}\n";
        let upstream = "fn btn() {\n    class: \"bg-primary px-4 rounded-lg\"\n}\n";
        let merged = three_way_merge(base, local, upstream);
        assert_eq!(merged.conflicts, 1);
        assert_eq!(
            merged.text,
            "fn btn() {\n<<<<<<< local\n    class: \"bg-accent px-6\"\n=======\n    class: \"bg-primary px-4 rounded-lg\"\n>>>>>>> upstream\n}\n"
        );
    }

    #[test]
    fn pure_insertions_at_same_point_conflict_when_different_and_merge_when_distinct() {
        let base = "a\nb\nc\n";
        let local = "top_local\na\nb\nc\n";
        let upstream = "a\nb\nc\nbottom_upstream\n";
        let clean = three_way_merge(base, local, upstream);
        assert!(clean.is_clean());
        assert_eq!(clean.text, "top_local\na\nb\nc\nbottom_upstream\n");

        let upstream_same = "top_upstream\na\nb\nc\n";
        let conflicted = three_way_merge(base, local, upstream_same);
        assert_eq!(conflicted.conflicts, 1);
        assert!(conflicted.text.contains("<<<<<<< local\ntop_local\n=======\ntop_upstream\n>>>>>>> upstream"));
    }

    #[test]
    fn multiple_separate_conflicts_are_counted_accurately() {
        let base = "a\nb\nc\nd\ne\n";
        let local = "a_l\nb\nc\nd\ne_l\n";
        let upstream = "a_u\nb\nc\nd\ne_u\n";
        let merged = three_way_merge(base, local, upstream);
        assert_eq!(merged.conflicts, 2);
        assert_eq!(merged.text.matches("<<<<<<< local").count(), 2);
        assert!(has_conflict_markers(&merged.text));
        assert!(!has_conflict_markers("fn clean() {}\n"));
    }

    #[test]
    fn merge_preserves_lf_when_single_line_or_upstream_has_crlf() {
        let base = "a\nb\nc\nd\n";
        let local = "a_local\r\nb\nc\nd\n";
        let upstream = "a\r\nb\r\nc\r\nd_up\r\n";
        let merged = three_way_merge(base, local, upstream);
        assert!(merged.is_clean());
        assert!(
            !merged.text.contains("\r\n"),
            "predominantly-LF file must not flip to CRLF: {:?}",
            merged.text
        );
        assert_eq!(merged.text, "a_local\nb\nc\nd_up\n");

        let crlf_base = "a\r\nb\r\nc\r\n";
        let crlf_local = "a_local\r\nb\r\nc\r\n";
        let crlf_up = "a\nb\nc_up\n";
        let crlf_merged = three_way_merge(crlf_base, crlf_local, crlf_up);
        assert!(crlf_merged.is_clean());
        assert_eq!(crlf_merged.text, "a_local\r\nb\r\nc_up\r\n");
    }
}
