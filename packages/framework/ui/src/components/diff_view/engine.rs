//! Pure headless line-level and Unicode word-level diff engine with prefix/suffix fast-path
//! trimming, Myers shortest-edit-script computation, hunk grouping, and collapsible unchanged
//! context ranges.

use crate::components::primitives::DiffSpanKind;

/// Classification of a single row in a [`DiffHunk`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffRowKind {
    /// Unchanged line present in both inputs.
    Context,
    /// Line present only in the new input.
    Added,
    /// Line present only in the old input.
    Removed,
    /// Paired old/new modification carrying inline word-level segments.
    Modified,
}

/// One inline word/token segment produced by [`compute_inline_diff`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineDiffSegment {
    /// UTF-8 text slice for this segment.
    pub text: String,
    /// Semantic change kind (`Unchanged`, `Inserted`, or `Deleted`).
    pub kind: DiffSpanKind,
}

/// One logical row in a [`DiffHunk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    /// Row classification.
    pub kind: DiffRowKind,
    /// 1-based line number in the old input, when applicable.
    pub old_line: Option<usize>,
    /// 1-based line number in the new input, when applicable.
    pub new_line: Option<usize>,
    /// Line text from the old input (`Context`, `Removed`, or `Modified`).
    pub old_text: Option<String>,
    /// Line text from the new input (`Context`, `Added`, or `Modified`).
    pub new_text: Option<String>,
    /// Word-level segments for the old side of a `Modified` row.
    pub old_segments: Vec<InlineDiffSegment>,
    /// Word-level segments for the new side of a `Modified` row.
    pub new_segments: Vec<InlineDiffSegment>,
}

/// One contiguous change hunk with surrounding unchanged context lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    /// Zero-based index of this hunk within its [`DiffDocument`].
    pub index: usize,
    /// 1-based starting line number in the old input.
    pub old_start: usize,
    /// Number of old-input lines spanned by this hunk.
    pub old_count: usize,
    /// 1-based starting line number in the new input.
    pub new_start: usize,
    /// Number of new-input lines spanned by this hunk.
    pub new_count: usize,
    /// Ordered rows belonging to this hunk.
    pub rows: Vec<DiffRow>,
}

/// A collapsible run of unchanged lines outside hunk context windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollapsedRange {
    /// Zero-based identifier used by [`super::DiffViewState`] to track expansion.
    pub id: usize,
    /// Hidden unchanged rows revealed when expanded.
    pub rows: Vec<DiffRow>,
}

/// Top-level structural block in a [`DiffDocument`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffBlock {
    /// A visible change hunk.
    Hunk(DiffHunk),
    /// A collapsible unchanged context range.
    Collapsed(CollapsedRange),
}

/// Aggregate summary statistics for a [`DiffDocument`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiffStats {
    /// Number of added lines (including the new side of `Modified` rows).
    pub added_lines: usize,
    /// Number of removed lines (including the old side of `Modified` rows).
    pub removed_lines: usize,
    /// Total number of change hunks.
    pub hunk_count: usize,
}

/// Structured line & inline diff document ready for unified or split rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffDocument {
    /// Ordered hunks and collapsible unchanged blocks.
    pub blocks: Vec<DiffBlock>,
    /// Aggregate summary counts.
    pub stats: DiffStats,
    /// Number of unchanged context lines preserved around each hunk.
    pub context_lines: usize,
}

impl DiffDocument {
    /// Returns the total count of added lines.
    #[inline]
    pub const fn added_lines(&self) -> usize {
        self.stats.added_lines
    }

    /// Returns the total count of removed lines.
    #[inline]
    pub const fn removed_lines(&self) -> usize {
        self.stats.removed_lines
    }

    /// Returns the total number of change hunks.
    #[inline]
    pub const fn hunk_count(&self) -> usize {
        self.stats.hunk_count
    }

    /// Returns `true` when there are no added or removed lines.
    #[inline]
    pub const fn is_unchanged(&self) -> bool {
        self.stats.hunk_count == 0
    }

    /// Iterates over all visible [`DiffHunk`]s in order.
    pub fn hunks(&self) -> impl Iterator<Item = &DiffHunk> {
        self.blocks.iter().filter_map(|b| match b {
            DiffBlock::Hunk(h) => Some(h),
            DiffBlock::Collapsed(_) => None,
        })
    }

    /// Returns the total number of collapsible unchanged blocks.
    pub fn collapsed_count(&self) -> usize {
        self.blocks
            .iter()
            .filter(|b| matches!(b, DiffBlock::Collapsed(_)))
            .count()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOp {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

/// Upper bound on Myers edit distance before falling back to linear delete+insert so adversarial
/// huge inputs stay bounded in both time and memory.
const MAX_MYERS_D: usize = 2048;

fn split_lines(input: &str) -> Vec<&str> {
    if input.is_empty() {
        return Vec::new();
    }
    input
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

/// Tokenizes `input` into Unicode-safe word, whitespace, and punctuation slices.
fn tokenize_words(input: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut iter = input.char_indices().peekable();
    while let Some((start, ch)) = iter.next() {
        if ch.is_alphanumeric() || ch == '_' {
            let mut end = start + ch.len_utf8();
            while let Some(&(idx, next_ch)) = iter.peek() {
                if next_ch.is_alphanumeric() || next_ch == '_' {
                    end = idx + next_ch.len_utf8();
                    let _ = iter.next();
                } else {
                    break;
                }
            }
            tokens.push(&input[start..end]);
        } else if ch.is_whitespace() {
            let mut end = start + ch.len_utf8();
            while let Some(&(idx, next_ch)) = iter.peek() {
                if next_ch.is_whitespace() {
                    end = idx + next_ch.len_utf8();
                    let _ = iter.next();
                } else {
                    break;
                }
            }
            tokens.push(&input[start..end]);
        } else {
            let end = start + ch.len_utf8();
            tokens.push(&input[start..end]);
        }
    }
    tokens
}

/// Myers O((N+M)D) shortest edit script with common-prefix/suffix fast-path trimming.
fn diff_slices<T: PartialEq>(old: &[T], new: &[T]) -> Vec<EditOp> {
    let mut prefix = 0usize;
    let min_len = old.len().min(new.len());
    while prefix < min_len && old[prefix] == new[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    let max_suffix = min_len - prefix;
    while suffix < max_suffix && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix] {
        suffix += 1;
    }

    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid = &new[prefix..new.len() - suffix];

    let mut ops = Vec::with_capacity(old.len().max(new.len()));
    for i in 0..prefix {
        ops.push(EditOp::Equal(i, i));
    }

    if !old_mid.is_empty() || !new_mid.is_empty() {
        let mid_ops = myers_mid(old_mid, new_mid);
        for op in mid_ops {
            match op {
                EditOp::Equal(oi, ni) => ops.push(EditOp::Equal(prefix + oi, prefix + ni)),
                EditOp::Delete(oi) => ops.push(EditOp::Delete(prefix + oi)),
                EditOp::Insert(ni) => ops.push(EditOp::Insert(prefix + ni)),
            }
        }
    }

    let old_tail = old.len() - suffix;
    let new_tail = new.len() - suffix;
    for i in 0..suffix {
        ops.push(EditOp::Equal(old_tail + i, new_tail + i));
    }
    ops
}

fn myers_mid<T: PartialEq>(a: &[T], b: &[T]) -> Vec<EditOp> {
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return (0..m).map(EditOp::Insert).collect();
    }
    if m == 0 {
        return (0..n).map(EditOp::Delete).collect();
    }

    let max_d = (n + m).min(MAX_MYERS_D);
    let offset = max_d as isize;
    let width = 2 * max_d + 1;
    let mut v = vec![0isize; width];
    let mut trace: Vec<Vec<isize>> = Vec::new();

    let mut found_d = None;
    'outer: for d in 0..=max_d {
        trace.push(v.clone());
        let d_i = d as isize;
        let mut k = -d_i;
        while k <= d_i {
            let idx = (k + offset) as usize;
            let mut x = if k == -d_i
                || (k != d_i && v[(k - 1 + offset) as usize] < v[(k + 1 + offset) as usize])
            {
                v[(k + 1 + offset) as usize]
            } else {
                v[(k - 1 + offset) as usize] + 1
            };
            let mut y = x - k;
            while (x as usize) < n && (y as usize) < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x as usize >= n && y as usize >= m {
                found_d = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }

    let Some(final_d) = found_d else {
        // Fallback for extremely large edit distances: emit deletions then insertions.
        let mut fallback = Vec::with_capacity(n + m);
        for i in 0..n {
            fallback.push(EditOp::Delete(i));
        }
        for j in 0..m {
            fallback.push(EditOp::Insert(j));
        }
        return fallback;
    };

    let mut x = n as isize;
    let mut y = m as isize;
    let mut rev_ops = Vec::with_capacity(n + m);

    for d in (1..=final_d).rev() {
        let v_prev = &trace[d];
        let d_i = d as isize;
        let k = x - y;
        let prev_k = if k == -d_i
            || (k != d_i && v_prev[(k - 1 + offset) as usize] < v_prev[(k + 1 + offset) as usize])
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = v_prev[(prev_k + offset) as usize];
        let prev_y = prev_x - prev_k;

        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            rev_ops.push(EditOp::Equal(x as usize, y as usize));
        }
        if x == prev_x {
            y -= 1;
            rev_ops.push(EditOp::Insert(y as usize));
        } else {
            x -= 1;
            rev_ops.push(EditOp::Delete(x as usize));
        }
    }

    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        rev_ops.push(EditOp::Equal(x as usize, y as usize));
    }
    rev_ops.reverse();
    rev_ops
}

/// Computes a Unicode-safe word-level inline diff between `old` and `new`, merging adjacent
/// tokens of identical [`DiffSpanKind`].
pub fn compute_inline_diff(old: &str, new: &str) -> Vec<InlineDiffSegment> {
    if old.is_empty() && new.is_empty() {
        return Vec::new();
    }
    if old == new {
        return vec![InlineDiffSegment {
            text: old.to_owned(),
            kind: DiffSpanKind::Unchanged,
        }];
    }
    let old_tokens = tokenize_words(old);
    let new_tokens = tokenize_words(new);
    let ops = diff_slices(&old_tokens, &new_tokens);

    let mut out: Vec<InlineDiffSegment> = Vec::new();
    for op in ops {
        let (slice, kind) = match op {
            EditOp::Equal(oi, _) => (old_tokens[oi], DiffSpanKind::Unchanged),
            EditOp::Delete(oi) => (old_tokens[oi], DiffSpanKind::Deleted),
            EditOp::Insert(ni) => (new_tokens[ni], DiffSpanKind::Inserted),
        };
        if let Some(last) = out.last_mut()
            && last.kind == kind
        {
            last.text.push_str(slice);
        } else {
            out.push(InlineDiffSegment {
                text: slice.to_owned(),
                kind,
            });
        }
    }
    out
}

fn split_inline_sides(
    segments: &[InlineDiffSegment],
) -> (Vec<InlineDiffSegment>, Vec<InlineDiffSegment>) {
    let mut old_side = Vec::new();
    let mut new_side = Vec::new();
    for seg in segments {
        match seg.kind {
            DiffSpanKind::Unchanged => {
                old_side.push(seg.clone());
                new_side.push(seg.clone());
            }
            DiffSpanKind::Deleted => old_side.push(seg.clone()),
            DiffSpanKind::Inserted => new_side.push(seg.clone()),
        }
    }
    (old_side, new_side)
}

fn build_rows(old_lines: &[&str], new_lines: &[&str], ops: &[EditOp]) -> (Vec<DiffRow>, usize, usize) {
    let mut rows = Vec::with_capacity(ops.len());
    let mut added = 0usize;
    let mut removed = 0usize;
    let mut i = 0usize;

    while i < ops.len() {
        match ops[i] {
            EditOp::Equal(oi, ni) => {
                rows.push(DiffRow {
                    kind: DiffRowKind::Context,
                    old_line: Some(oi + 1),
                    new_line: Some(ni + 1),
                    old_text: Some(old_lines[oi].to_owned()),
                    new_text: Some(new_lines[ni].to_owned()),
                    old_segments: Vec::new(),
                    new_segments: Vec::new(),
                });
                i += 1;
            }
            EditOp::Delete(_) | EditOp::Insert(_) => {
                let mut dels = Vec::new();
                let mut ins = Vec::new();
                while i < ops.len() {
                    match ops[i] {
                        EditOp::Delete(oi) => {
                            dels.push(oi);
                            i += 1;
                        }
                        EditOp::Insert(ni) => {
                            ins.push(ni);
                            i += 1;
                        }
                        EditOp::Equal(_, _) => break,
                    }
                }
                removed += dels.len();
                added += ins.len();
                let paired = dels.len().min(ins.len());
                for p in 0..paired {
                    let oi = dels[p];
                    let ni = ins[p];
                    let inline = compute_inline_diff(old_lines[oi], new_lines[ni]);
                    let (old_segments, new_segments) = split_inline_sides(&inline);
                    rows.push(DiffRow {
                        kind: DiffRowKind::Modified,
                        old_line: Some(oi + 1),
                        new_line: Some(ni + 1),
                        old_text: Some(old_lines[oi].to_owned()),
                        new_text: Some(new_lines[ni].to_owned()),
                        old_segments,
                        new_segments,
                    });
                }
                for &oi in &dels[paired..] {
                    rows.push(DiffRow {
                        kind: DiffRowKind::Removed,
                        old_line: Some(oi + 1),
                        new_line: None,
                        old_text: Some(old_lines[oi].to_owned()),
                        new_text: None,
                        old_segments: Vec::new(),
                        new_segments: Vec::new(),
                    });
                }
                for &ni in &ins[paired..] {
                    rows.push(DiffRow {
                        kind: DiffRowKind::Added,
                        old_line: None,
                        new_line: Some(ni + 1),
                        old_text: None,
                        new_text: Some(new_lines[ni].to_owned()),
                        old_segments: Vec::new(),
                        new_segments: Vec::new(),
                    });
                }
            }
        }
    }

    (rows, added, removed)
}

/// Computes a structured line & word-level [`DiffDocument`] between `old` and `new`, grouping
/// changes into hunks with `context_lines` surrounding unchanged lines and collapsing longer
/// unchanged stretches into expandable [`CollapsedRange`] blocks.
pub fn compute_line_diff(old: &str, new: &str, context_lines: usize) -> DiffDocument {
    let old_lines = split_lines(old);
    let new_lines = split_lines(new);
    let ops = diff_slices(&old_lines, &new_lines);
    let (all_rows, added_lines, removed_lines) = build_rows(&old_lines, &new_lines, &ops);

    let changed_indices: Vec<usize> = all_rows
        .iter()
        .enumerate()
        .filter_map(|(idx, row)| (row.kind != DiffRowKind::Context).then_some(idx))
        .collect();

    if changed_indices.is_empty() {
        let blocks = if all_rows.is_empty() {
            Vec::new()
        } else {
            vec![DiffBlock::Collapsed(CollapsedRange {
                id: 0,
                rows: all_rows,
            })]
        };
        return DiffDocument {
            blocks,
            stats: DiffStats::default(),
            context_lines,
        };
    }

    // Merge overlapping context windows around changed rows.
    let total = all_rows.len();
    let mut windows: Vec<(usize, usize)> = Vec::new();
    for idx in changed_indices {
        let start = idx.saturating_sub(context_lines);
        let end = (idx + context_lines + 1).min(total);
        if let Some(last) = windows.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            windows.push((start, end));
        }
    }

    let mut blocks = Vec::new();
    let mut cursor = 0usize;
    let mut collapsed_id = 0usize;
    let mut hunk_index = 0usize;

    for (win_start, win_end) in windows {
        if win_start > cursor {
            blocks.push(DiffBlock::Collapsed(CollapsedRange {
                id: collapsed_id,
                rows: all_rows[cursor..win_start].to_vec(),
            }));
            collapsed_id += 1;
        }
        let hunk_rows = all_rows[win_start..win_end].to_vec();
        let old_start = hunk_rows
            .iter()
            .find_map(|r| r.old_line)
            .unwrap_or(0);
        let new_start = hunk_rows
            .iter()
            .find_map(|r| r.new_line)
            .unwrap_or(0);
        let old_count = hunk_rows.iter().filter(|r| r.old_line.is_some()).count();
        let new_count = hunk_rows.iter().filter(|r| r.new_line.is_some()).count();
        blocks.push(DiffBlock::Hunk(DiffHunk {
            index: hunk_index,
            old_start,
            old_count,
            new_start,
            new_count,
            rows: hunk_rows,
        }));
        hunk_index += 1;
        cursor = win_end;
    }

    if cursor < total {
        blocks.push(DiffBlock::Collapsed(CollapsedRange {
            id: collapsed_id,
            rows: all_rows[cursor..total].to_vec(),
        }));
    }

    DiffDocument {
        blocks,
        stats: DiffStats {
            added_lines,
            removed_lines,
            hunk_count: hunk_index,
        },
        context_lines,
    }
}
