//! Myers O(ND) shortest-edit-script unified diff formatter for `nv add --diff`.

use std::path::Path;

const CONTEXT_LINES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOp<'a> {
    Equal(&'a str),
    Delete(&'a str),
    Insert(&'a str),
}

/// Computes the shortest edit script between `old` and `new` line slices via Myers' O(ND)
/// algorithm.
fn myers_diff<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<EditOp<'a>> {
    let n = old.len();
    let m = new.len();
    if n == 0 {
        return new.iter().map(|&l| EditOp::Insert(l)).collect();
    }
    if m == 0 {
        return old.iter().map(|&l| EditOp::Delete(l)).collect();
    }

    let max = n + m;
    let offset = max as isize;
    let mut v = vec![0isize; 2 * max + 1];
    let mut trace: Vec<Vec<isize>> = Vec::new();

    'outer: for d in 0..=max {
        trace.push(v.clone());
        let d_i = d as isize;
        let mut k = -d_i;
        while k <= d_i {
            let idx = (k + offset) as usize;
            let mut x = if k == -d_i || (k != d_i && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k;
            while (x as usize) < n && (y as usize) < m && old[x as usize] == new[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if (x as usize) >= n && (y as usize) >= m {
                break 'outer;
            }
            k += 2;
        }
    }

    let mut ops = Vec::with_capacity(n + m);
    let mut x = n as isize;
    let mut y = m as isize;
    for d in (1..trace.len()).rev() {
        let prev_v = &trace[d];
        let d_i = d as isize;
        let k = x - y;
        let prev_k = if k == -d_i
            || (k != d_i && prev_v[(k - 1 + offset) as usize] < prev_v[(k + 1 + offset) as usize])
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = prev_v[(prev_k + offset) as usize];
        let prev_y = prev_x - prev_k;

        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push(EditOp::Equal(old[x as usize]));
        }
        if x == prev_x {
            y -= 1;
            ops.push(EditOp::Insert(new[y as usize]));
        } else {
            x -= 1;
            ops.push(EditOp::Delete(old[x as usize]));
        }
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        ops.push(EditOp::Equal(old[x as usize]));
    }
    ops.reverse();
    ops
}

/// Formats a standard unified diff with Myers shortest-edit hunks (`@@ -a,b +c,d @@`) and 3 lines
/// of surrounding context.
pub fn format_unified_diff(path: &Path, existing: &str, incoming: &str) -> String {
    if existing == incoming {
        return format!("--- {}\n(unchanged)\n", path.display());
    }
    let old_lines: Vec<&str> = existing.lines().collect();
    let new_lines: Vec<&str> = incoming.lines().collect();
    let ops = myers_diff(&old_lines, &new_lines);

    // Collect indices of non-Equal ops and group them into context-merged hunks.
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
        return out;
    }

    // Precompute 1-based (old_line, new_line) cursor before each op.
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

    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::format_unified_diff;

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
}
