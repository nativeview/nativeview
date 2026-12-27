//! Linear-space Myers O(ND) shortest-edit-script unified diff formatter for `nv add --diff`.
//!
//! Uses Eugene Myers' divide-and-conquer middle-snake algorithm (`O(N + M)` memory regardless of
//! edit distance) and reports line-ending / trailing-newline-only differences explicitly.

use std::path::Path;

const CONTEXT_LINES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditOp<'a> {
    Equal(&'a str),
    Delete(&'a str),
    Insert(&'a str),
}

/// Finds the middle snake `(x_start, y_start, x_end, y_end)` of a shortest edit script between
/// non-empty `old` and `new` slices in `O(N + M)` space using bidirectional Myers search.
///
/// The returned box satisfies `x_start <= x_end <= old.len()`, `y_start <= y_end <= new.len()`,
/// and strictly shrinks at least one subproblem so recursion always terminates.
fn find_middle_snake(
    old: &[&str],
    new: &[&str],
    vf: &mut [isize],
    vb: &mut [isize],
) -> (usize, usize, usize, usize) {
    let n = old.len() as isize;
    let m = new.len() as isize;
    let delta = n - m;
    let odd = delta & 1 != 0;
    let max_d = (n + m + 1) / 2;
    let offset = max_d + 1;

    vf[(offset + 1) as usize] = 0;
    vb[(offset + 1) as usize] = n;

    for d in 0..=max_d {
        // Forward step along diagonals k = -d, -d+2, ..., d.
        let mut k = -d;
        while k <= d {
            let down = k == -d
                || (k != d
                    && vf[(offset + k - 1) as usize] < vf[(offset + k + 1) as usize]);
            let prev_k = if down { k + 1 } else { k - 1 };
            let prev_x = if d == 0 {
                0
            } else {
                vf[(offset + prev_k) as usize]
            };
            let prev_y = prev_x - prev_k;

            let mut x = if d == 0 {
                0
            } else if down {
                prev_x
            } else {
                prev_x + 1
            };
            let mut y = x - k;
            while x < n && y < m && old[x as usize] == new[y as usize] {
                x += 1;
                y += 1;
            }
            vf[(offset + k) as usize] = x;

            if odd && k >= delta - (d - 1) && k <= delta + (d - 1) {
                let back_x = vb[(offset + k - delta) as usize];
                if x >= back_x {
                    return (
                        prev_x.max(0) as usize,
                        prev_y.max(0) as usize,
                        x as usize,
                        y as usize,
                    );
                }
            }
            k += 2;
        }

        // Backward step along shifted diagonals c = k - delta in -d..=d.
        let mut c = -d;
        while c <= d {
            let up = c == d
                || (c != -d
                    && vb[(offset + c - 1) as usize] < vb[(offset + c + 1) as usize]);
            let prev_c = if up { c - 1 } else { c + 1 };
            let next_x = if d == 0 {
                n
            } else {
                vb[(offset + prev_c) as usize]
            };
            let next_y = next_x - (prev_c + delta);

            let mut x = if d == 0 {
                n
            } else if up {
                next_x
            } else {
                next_x - 1
            };
            let mut y = x - (c + delta);
            while x > 0 && y > 0 && old[(x - 1) as usize] == new[(y - 1) as usize] {
                x -= 1;
                y -= 1;
            }
            vb[(offset + c) as usize] = x;

            let k = c + delta;
            if !odd && k >= -d && k <= d {
                let fwd_x = vf[(offset + k) as usize];
                if fwd_x >= x {
                    return (
                        x as usize,
                        y as usize,
                        next_x.min(n) as usize,
                        next_y.min(m) as usize,
                    );
                }
            }
            c += 2;
        }
    }

    (0, 0, old.len(), new.len())
}

fn myers_rec<'a>(
    old: &[&'a str],
    new: &[&'a str],
    vf: &mut [isize],
    vb: &mut [isize],
    out: &mut Vec<EditOp<'a>>,
) {
    // Strip common prefix and suffix in linear time before allocating any recursion work.
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(a, b)| a == b)
        .count();
    for &line in &old[..prefix] {
        out.push(EditOp::Equal(line));
    }
    let old = &old[prefix..];
    let new = &new[prefix..];

    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old_mid = &old[..old.len() - suffix];
    let new_mid = &new[..new.len() - suffix];

    if old_mid.is_empty() {
        for &line in new_mid {
            out.push(EditOp::Insert(line));
        }
    } else if new_mid.is_empty() {
        for &line in old_mid {
            out.push(EditOp::Delete(line));
        }
    } else if old_mid.len() == 1 {
        let needle = old_mid[0];
        if let Some(pos) = new_mid.iter().position(|&l| l == needle) {
            for &line in &new_mid[..pos] {
                out.push(EditOp::Insert(line));
            }
            out.push(EditOp::Equal(needle));
            for &line in &new_mid[pos + 1..] {
                out.push(EditOp::Insert(line));
            }
        } else {
            out.push(EditOp::Delete(needle));
            for &line in new_mid {
                out.push(EditOp::Insert(line));
            }
        }
    } else if new_mid.len() == 1 {
        let needle = new_mid[0];
        if let Some(pos) = old_mid.iter().position(|&l| l == needle) {
            for &line in &old_mid[..pos] {
                out.push(EditOp::Delete(line));
            }
            out.push(EditOp::Equal(needle));
            for &line in &old_mid[pos + 1..] {
                out.push(EditOp::Delete(line));
            }
        } else {
            for &line in old_mid {
                out.push(EditOp::Delete(line));
            }
            out.push(EditOp::Insert(needle));
        }
    } else {
        let (x, y, u, v) = find_middle_snake(old_mid, new_mid, vf, vb);
        if (x == 0 && y == 0 && u == old_mid.len() && v == new_mid.len())
            || (x == u && y == v)
        {
            // Defensive fallback if both slices are completely disjoint at base boundary.
            for &line in old_mid {
                out.push(EditOp::Delete(line));
            }
            for &line in new_mid {
                out.push(EditOp::Insert(line));
            }
        } else {
            myers_rec(&old_mid[..x], &new_mid[..y], vf, vb, out);
            // Emit the middle snake: either a single edit + diagonal or pure diagonal.
            let mut sx = x;
            let mut sy = y;
            let dx = u - x;
            let dy = v - y;
            if dx > dy {
                // Single delete then diagonal (if prefix matches), or diagonal then delete.
                if sx < u && sy < v && old_mid[sx] == new_mid[sy] {
                    while sx < u && sy < v && old_mid[sx] == new_mid[sy] {
                        out.push(EditOp::Equal(old_mid[sx]));
                        sx += 1;
                        sy += 1;
                    }
                    while sx < u {
                        out.push(EditOp::Delete(old_mid[sx]));
                        sx += 1;
                    }
                } else {
                    out.push(EditOp::Delete(old_mid[sx]));
                    sx += 1;
                    while sx < u && sy < v {
                        out.push(EditOp::Equal(old_mid[sx]));
                        sx += 1;
                        sy += 1;
                    }
                }
            } else if dy > dx {
                if sx < u && sy < v && old_mid[sx] == new_mid[sy] {
                    while sx < u && sy < v && old_mid[sx] == new_mid[sy] {
                        out.push(EditOp::Equal(old_mid[sx]));
                        sx += 1;
                        sy += 1;
                    }
                    while sy < v {
                        out.push(EditOp::Insert(new_mid[sy]));
                        sy += 1;
                    }
                } else {
                    out.push(EditOp::Insert(new_mid[sy]));
                    sy += 1;
                    while sx < u && sy < v {
                        out.push(EditOp::Equal(old_mid[sx]));
                        sx += 1;
                        sy += 1;
                    }
                }
            } else {
                while sx < u && sy < v {
                    out.push(EditOp::Equal(old_mid[sx]));
                    sx += 1;
                    sy += 1;
                }
            }
            myers_rec(&old_mid[u..], &new_mid[v..], vf, vb, out);
        }
    }

    for &line in &old[old.len() - suffix..] {
        out.push(EditOp::Equal(line));
    }
}

/// Computes a shortest edit script between `old` and `new` line slices in `O(N + M)` space.
pub(super) fn myers_diff<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<EditOp<'a>> {
    let max_d = (old.len() + new.len()).div_ceil(2);
    let buf_len = 2 * max_d + 4;
    let mut vf = vec![0isize; buf_len];
    let mut vb = vec![0isize; buf_len];
    let mut ops = Vec::with_capacity(old.len() + new.len());
    myers_rec(old, new, &mut vf, &mut vb, &mut ops);
    normalize_deletes_before_inserts(&mut ops);
    ops
}

/// Orders every maximal contiguous run of `Delete` / `Insert` operations with all deletions
/// before insertions, matching standard unified-diff presentation without changing edit distance.
fn normalize_deletes_before_inserts(ops: &mut [EditOp<'_>]) {
    let mut i = 0;
    while i < ops.len() {
        if matches!(ops[i], EditOp::Equal(_)) {
            i += 1;
            continue;
        }
        let start = i;
        while i < ops.len() && !matches!(ops[i], EditOp::Equal(_)) {
            i += 1;
        }
        ops[start..i].sort_by_key(|op| match op {
            EditOp::Delete(_) => 0u8,
            EditOp::Insert(_) => 1u8,
            EditOp::Equal(_) => 2u8,
        });
    }
}

fn append_line_ending_notes(
    out: &mut String,
    existing: &str,
    incoming: &str,
    content_changed: bool,
) {
    let old_crlf = existing.contains("\r\n");
    let new_crlf = incoming.contains("\r\n");
    let old_nl = existing.ends_with('\n');
    let new_nl = incoming.ends_with('\n');
    if old_crlf != new_crlf {
        let from = if old_crlf { "CRLF" } else { "LF" };
        let to = if new_crlf { "CRLF" } else { "LF" };
        out.push_str(&format!("(line endings differ: {from} -> {to})\n"));
    }
    if old_nl != new_nl {
        out.push_str(if old_nl {
            "\\ Trailing newline removed at end of file\n"
        } else {
            "\\ Trailing newline added at end of file\n"
        });
    }
    if !content_changed && old_crlf == new_crlf && old_nl == new_nl {
        out.push_str("(line-ending differences only)\n");
    }
}

/// Formats a standard unified diff with linear-space Myers shortest-edit hunks (`@@ -a,b +c,d @@`)
/// and 3 lines of surrounding context, explicitly reporting line-ending and trailing-newline
/// differences both standalone and alongside content hunks.
pub fn format_unified_diff(path: &Path, existing: &str, incoming: &str) -> String {
    if existing == incoming {
        return format!("--- {}\n(unchanged)\n", path.display());
    }
    let old_lines: Vec<&str> = existing.lines().collect();
    let new_lines: Vec<&str> = incoming.lines().collect();
    let ops = myers_diff(&old_lines, &new_lines);

    let change_indices: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(i, op)| (!matches!(op, EditOp::Equal(_))).then_some(i))
        .collect();

    let mut out = format!(
        "--- {} (local)\n+++ {} (registry)\n",
        path.display(),
        path.display()
    );
    if change_indices.is_empty() {
        append_line_ending_notes(&mut out, existing, incoming, false);
        return out;
    }

    let mut old_pos = Vec::with_capacity(ops.len() + 1);
    let mut new_pos = Vec::with_capacity(ops.len() + 1);
    let (mut o, mut n) = (1usize, 1usize);
    for op in &ops {
        old_pos.push(o);
        new_pos.push(n);
        match op {
            EditOp::Equal(_) => {
                o += 1;
                n += 1;
            }
            EditOp::Delete(_) => o += 1,
            EditOp::Insert(_) => n += 1,
        }
    }
    old_pos.push(o);
    new_pos.push(n);

    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for idx in change_indices {
        let start = idx.saturating_sub(CONTEXT_LINES);
        let end = (idx + CONTEXT_LINES + 1).min(ops.len());
        if let Some(last) = hunks.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            hunks.push((start, end));
        }
    }

    for (start, end) in hunks {
        let old_count = old_pos[end] - old_pos[start];
        let new_count = new_pos[end] - new_pos[start];
        let old_start = if old_count == 0 {
            old_pos[start].saturating_sub(1)
        } else {
            old_pos[start]
        };
        let new_start = if new_count == 0 {
            new_pos[start].saturating_sub(1)
        } else {
            new_pos[start]
        };
        out.push_str(&format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
        ));
        for op in &ops[start..end] {
            match op {
                EditOp::Equal(l) => {
                    out.push(' ');
                    out.push_str(l);
                    out.push('\n');
                }
                EditOp::Delete(l) => {
                    out.push('-');
                    out.push_str(l);
                    out.push('\n');
                }
                EditOp::Insert(l) => {
                    out.push('+');
                    out.push_str(l);
                    out.push('\n');
                }
            }
        }
    }

    append_line_ending_notes(&mut out, existing, incoming, true);
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{format_unified_diff, myers_diff, EditOp};

    #[test]
    fn inserting_one_line_at_top_does_not_mark_rest_of_file_changed() {
        let old = (1..=20)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = format!("inserted header\n{old}");
        let diff = format_unified_diff(Path::new("src/ui/button.rs"), &old, &new);

        assert!(diff.contains("@@ -1,3 +1,4 @@"), "diff:\n{diff}");
        assert!(diff.contains("+inserted header\n"), "diff:\n{diff}");
        assert!(diff.contains(" line 1\n line 2\n line 3\n"), "diff:\n{diff}");
        assert!(!diff.contains("-line"), "must have zero deletions:\n{diff}");
        assert!(!diff.contains("line 10"), "distant lines must not appear:\n{diff}");
    }

    #[test]
    fn deleting_one_line_in_middle_emits_single_deletion_with_context() {
        let old = (1..=15)
            .map(|i| format!("row {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = (1..=15)
            .filter(|&i| i != 8)
            .map(|i| format!("row {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let diff = format_unified_diff(Path::new("a.rs"), &old, &new);

        assert!(diff.contains("-row 8\n"), "diff:\n{diff}");
        assert!(!diff.contains("+row"), "must have zero insertions:\n{diff}");
        assert!(diff.contains(" row 5\n row 6\n row 7\n-row 8\n row 9\n row 10\n row 11\n"));
    }

    #[test]
    fn distant_changes_emit_separate_hunks() {
        let mut lines: Vec<String> = (1..=30).map(|i| format!("l{i}")).collect();
        let old = lines.join("\n");
        lines[1] = "l2_changed".to_owned();
        lines[27] = "l28_changed".to_owned();
        let new = lines.join("\n");
        let diff = format_unified_diff(Path::new("multi.rs"), &old, &new);

        assert_eq!(diff.matches("@@ ").count(), 2, "expected 2 hunks:\n{diff}");
        assert!(diff.contains("-l2\n+l2_changed\n"));
        assert!(diff.contains("-l28\n+l28_changed\n"));
        assert!(!diff.contains("l15"), "middle untouched lines omitted:\n{diff}");
    }

    #[test]
    fn unchanged_file_reports_unchanged() {
        let diff = format_unified_diff(Path::new("same.rs"), "a\nb\n", "a\nb\n");
        assert!(diff.contains("(unchanged)"));
    }

    #[test]
    fn crlf_and_trailing_newline_differences_are_reported_explicitly() {
        let crlf_diff = format_unified_diff(Path::new("eol.rs"), "a\r\nb\r\n", "a\nb\n");
        assert!(
            crlf_diff.contains("CRLF -> LF"),
            "expected explicit CRLF note:\n{crlf_diff}"
        );

        let nl_diff = format_unified_diff(Path::new("nl.rs"), "a\nb", "a\nb\n");
        assert!(
            nl_diff.contains("Trailing newline added"),
            "expected explicit trailing-newline note:\n{nl_diff}"
        );

        let mixed_crlf = format_unified_diff(Path::new("mixed.rs"), "a\r\nb\r\n", "a\nc\n");
        assert!(mixed_crlf.contains("-b\n+c\n"), "content hunk:\n{mixed_crlf}");
        assert!(
            mixed_crlf.contains("CRLF -> LF"),
            "mixed content + CRLF diff must still report CRLF change:\n{mixed_crlf}"
        );

        let mixed_nl = format_unified_diff(Path::new("mixed_nl.rs"), "a\nb", "a\nc\n");
        assert!(mixed_nl.contains("-b\n+c\n"), "content hunk:\n{mixed_nl}");
        assert!(
            mixed_nl.contains("Trailing newline added"),
            "mixed content + trailing-newline diff must still report trailing newline:\n{mixed_nl}"
        );
    }

    #[test]
    fn linear_space_myers_reconstructs_exact_sequences_and_handles_large_files() {
        let cases: &[(&[&str], &[&str])] = &[
            (&["a", "b", "c", "a", "b", "b", "a"], &["c", "b", "a", "b", "a", "c"]),
            (&["x", "y", "z"], &["a", "b", "c"]),
            (&["a", "b", "c", "d"], &["d", "c", "b", "a"]),
            (&["a", "a", "b"], &["a", "b", "b", "a"]),
        ];
        for &(old, new) in cases {
            let ops = myers_diff(old, new);
            let rec_old: Vec<&str> = ops
                .iter()
                .filter_map(|op| match op {
                    EditOp::Equal(s) | EditOp::Delete(s) => Some(*s),
                    EditOp::Insert(_) => None,
                })
                .collect();
            let rec_new: Vec<&str> = ops
                .iter()
                .filter_map(|op| match op {
                    EditOp::Equal(s) | EditOp::Insert(s) => Some(*s),
                    EditOp::Delete(_) => None,
                })
                .collect();
            assert_eq!(rec_old, old);
            assert_eq!(rec_new, new);
        }

        // 2,500-line disjoint/sparse diff finishes quickly in O(N+M) memory (no O(D^2) blowup).
        let old_big: Vec<String> = (0..2500).map(|i| format!("old_line_{i}")).collect();
        let mut new_big = old_big.clone();
        for i in (0..2500).step_by(5) {
            new_big[i] = format!("new_line_{i}");
        }
        let old_refs: Vec<&str> = old_big.iter().map(String::as_str).collect();
        let new_refs: Vec<&str> = new_big.iter().map(String::as_str).collect();
        let ops = myers_diff(&old_refs, &new_refs);
        let edits = ops
            .iter()
            .filter(|op| !matches!(op, EditOp::Equal(_)))
            .count();
        assert_eq!(edits, 1000, "500 replacements = 500 deletes + 500 inserts");
    }
}
