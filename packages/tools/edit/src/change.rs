//! Changes of a text, and where things are after them.

use std::collections::HashMap;
use std::ops::Range;

use unicode_width::UnicodeWidthChar;

/// `with` takes the place of the bytes in `range`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Replaced bytes, empty for an insertion.
    pub range: Range<usize>,
    /// The new text.
    pub with: String,
}

impl Change {
    /// Creates a byte replacement of `range` with `with`.
    pub fn new(range: Range<usize>, with: impl Into<String>) -> Self {
        Self {
            range,
            with: with.into(),
        }
    }

    /// Whether `self` and `other` overlap or share a boundary byte offset.
    pub(crate) fn touches(&self, other: &Self) -> bool {
        !(other.range.end < self.range.start || self.range.end < other.range.start)
    }
}

/// One edit hunk in 1-based `(line, column)` coordinates using rustc display-width columns
/// (matching [`core::panic::Location::column`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hunk {
    /// 1-based `(line, col)` where the replaced range starts in the old text.
    pub old_start: (u32, u32),
    /// 1-based `(line, col)` where the replaced range ends in the old text.
    pub old_end: (u32, u32),
    /// 1-based `(line, col)` where the replacement starts in the new text.
    pub new_start: (u32, u32),
    /// 1-based `(line, col)` where the replacement ends in the new text.
    pub new_end: (u32, u32),
}

/// Changes of one text that happen together, in the order of the text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Patch(Vec<Change>);

impl Patch {
    /// Builds a patch from non-overlapping `changes`, sorting them in ascending text order.
    pub fn new(mut changes: Vec<Change>) -> Self {
        changes.sort_by_key(|c| (c.range.start, c.range.end));
        debug_assert!(
            changes.is_sorted_by(|a, b| a.range.end <= b.range.start),
            "{changes:?}"
        );
        Self(changes)
    }

    /// Returns `true` when every change range is within `text`, on UTF-8 char boundaries, and
    /// non-overlapping in order.
    pub(crate) fn fits(&self, text: &str) -> bool {
        let mut prev_end = 0usize;
        for c in &self.0 {
            if c.range.start > c.range.end
                || c.range.start < prev_end
                || c.range.end > text.len()
                || !text.is_char_boundary(c.range.start)
                || !text.is_char_boundary(c.range.end)
            {
                return false;
            }
            prev_end = c.range.end;
        }
        true
    }

    /// The changes, in the order of the text.
    pub fn changes(&self) -> &[Change] {
        &self.0
    }

    /// Whether the text stays the same.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Maps an untouched byte range `start..end` through `self`. Returns `None` if any change in
    /// `self` overlaps the interior of `start..end` (replacing bytes inside it or inserting
    /// strictly between `start` and `end`).
    pub(crate) fn map_span(&self, start: usize, end: usize) -> Option<(usize, usize)> {
        if start > end {
            return None;
        }
        let mut delta: isize = 0;
        for c in &self.0 {
            if c.range.end <= start {
                delta += c.with.len() as isize - c.range.len() as isize;
            } else if c.range.start >= end {
                break;
            } else {
                return None;
            }
        }
        let ns = usize::try_from(start as isize + delta).ok()?;
        let ne = usize::try_from(end as isize + delta).ok()?;
        Some((ns, ne))
    }

    /// `text` with the changes.
    pub fn apply(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut done = 0;
        for change in &self.0 {
            out.push_str(&text[done..change.range.start]);
            out.push_str(&change.with);
            done = change.range.end;
        }
        out.push_str(&text[done..]);
        out
    }

    /// The changes that lead back to `text`, which these changes are for.
    pub fn inverse(&self, text: &str) -> Self {
        let mut moved = 0;
        let back = self.0.iter().map(|change| {
            let start = change.range.start.wrapping_add(moved);
            moved = moved
                .wrapping_add(change.with.len())
                .wrapping_sub(change.range.len());
            Change::new(
                start..start + change.with.len(),
                &text[change.range.clone()],
            )
        });
        Self(back.collect())
    }

    /// Composes `self` (taking `before_first` to `after_first`) followed by `next` (taking
    /// `after_first` to the final text) into a single exact non-overlapping [`Patch`] over
    /// `before_first`.
    pub fn compose(&self, next: &Self, before_first: &str, after_first: &str) -> Self {
        if self.is_empty() {
            return next.clone();
        }
        if next.is_empty() {
            return self.clone();
        }
        // Map each `self` change into `after_first` (`t1`) byte coordinates.
        let mut p1: Vec<(Range<usize>, Range<usize>, &str)> = Vec::with_capacity(self.0.len());
        let mut delta = 0usize;
        for c1 in &self.0 {
            let t1_start = c1.range.start.wrapping_add(delta);
            let t1_end = t1_start + c1.with.len();
            delta = delta
                .wrapping_add(c1.with.len())
                .wrapping_sub(c1.range.len());
            p1.push((c1.range.clone(), t1_start..t1_end, c1.with.as_str()));
        }
        let p2 = &next.0;
        let mut out = Vec::with_capacity(p1.len() + p2.len());
        let (mut i, mut j) = (0usize, 0usize);
        let mut cur_delta = 0usize;

        while i < p1.len() || j < p2.len() {
            if j == p2.len() || (i < p1.len() && p1[i].1.end < p2[j].range.start) {
                let (ref t0, ref t1, with) = p1[i];
                if &before_first[t0.clone()] != with {
                    out.push(Change::new(t0.clone(), with));
                }
                cur_delta = t1.end.wrapping_sub(t0.end);
                i += 1;
            } else if i == p1.len() || p2[j].range.end < p1[i].1.start {
                let c2 = &p2[j];
                let t0_start = c2.range.start.wrapping_sub(cur_delta);
                let t0_end = c2.range.end.wrapping_sub(cur_delta);
                if before_first[t0_start..t0_end] != c2.with {
                    out.push(Change::new(t0_start..t0_end, &c2.with));
                }
                j += 1;
            } else {
                // `p1[i]` and `p2[j]` overlap or touch in `t1` coordinates; fuse their connected
                // component into one exact change over `before_first`.
                let i0 = i;
                let j0 = j;
                let cluster_t1_start = p1[i].1.start.min(p2[j].range.start);
                let mut cluster_t1_end = p1[i].1.end.max(p2[j].range.end);
                i += 1;
                j += 1;
                loop {
                    let mut grew = false;
                    while i < p1.len() && p1[i].1.start <= cluster_t1_end {
                        cluster_t1_end = cluster_t1_end.max(p1[i].1.end);
                        i += 1;
                        grew = true;
                    }
                    while j < p2.len() && p2[j].range.start <= cluster_t1_end {
                        cluster_t1_end = cluster_t1_end.max(p2[j].range.end);
                        j += 1;
                        grew = true;
                    }
                    if !grew {
                        break;
                    }
                }
                let first_p1 = &p1[i0];
                let last_p1 = &p1[i - 1];
                let t0_start = if cluster_t1_start < first_p1.1.start {
                    first_p1.0.start - (first_p1.1.start - cluster_t1_start)
                } else {
                    first_p1.0.start
                };
                let t0_end = if cluster_t1_end > last_p1.1.end {
                    last_p1.0.end + (cluster_t1_end - last_p1.1.end)
                } else {
                    last_p1.0.end
                };
                let mut with = String::new();
                let mut pos = cluster_t1_start;
                for c2 in &p2[j0..j] {
                    with.push_str(&after_first[pos..c2.range.start]);
                    with.push_str(&c2.with);
                    pos = c2.range.end;
                }
                with.push_str(&after_first[pos..cluster_t1_end]);
                if before_first[t0_start..t0_end] != with {
                    out.push(Change::new(t0_start..t0_end, with));
                }
                cur_delta = last_p1.1.end.wrapping_sub(last_p1.0.end);
            }
        }
        Self(out)
    }

    /// Converts each byte change in `self` (relative to `old_text`) into a 1-based `(line, col)`
    /// [`Hunk`] pairing old-text coordinates with new-text coordinates.
    pub fn hunks(&self, old_text: &str) -> Vec<Hunk> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let mut hunks = Vec::with_capacity(self.0.len());
        let mut old_pos = (1u32, 1u32);
        let mut new_pos = (1u32, 1u32);
        let mut prev_old_end = 0usize;
        let has_old_bom = old_text.starts_with('\u{feff}');
        let mut new_at_start = true;

        for change in &self.0 {
            let gap = &old_text[prev_old_end..change.range.start];
            let old_gap = if prev_old_end == 0 && has_old_bom {
                gap.strip_prefix('\u{feff}').unwrap_or(gap)
            } else {
                gap
            };
            let new_gap = if new_at_start {
                if !gap.is_empty() {
                    new_at_start = false;
                }
                gap.strip_prefix('\u{feff}').unwrap_or(gap)
            } else {
                gap
            };
            old_pos = advance_pos(old_pos, old_gap);
            new_pos = advance_pos(new_pos, new_gap);

            let old_start = old_pos;
            let new_start = new_pos;

            let removed = &old_text[change.range.clone()];
            let removed_adj = if change.range.start == 0 && has_old_bom {
                removed.strip_prefix('\u{feff}').unwrap_or(removed)
            } else {
                removed
            };
            let added_adj = if new_at_start {
                if !change.with.is_empty() {
                    new_at_start = false;
                }
                change.with.strip_prefix('\u{feff}').unwrap_or(&change.with)
            } else {
                &change.with
            };
            let old_end = advance_pos(old_start, removed_adj);
            let new_end = advance_pos(new_start, added_adj);

            hunks.push(Hunk {
                old_start,
                old_end,
                new_start,
                new_end,
            });
            old_pos = old_end;
            new_pos = new_end;
            prev_old_end = change.range.end;
        }
        hunks
    }

    /// Where the thing that starts at `offset` is after the changes. `None` when it was replaced.
    /// Maps a byte `offset` in the pre-patch text to its position after this patch, or `None` if
    /// `offset` falls strictly inside a replaced range.
    pub fn map(&self, offset: usize) -> Option<usize> {
        let mut moved = 0usize;
        for change in &self.0 {
            if offset < change.range.start {
                break;
            }
            if offset < change.range.end {
                return None;
            }
            moved = moved
                .wrapping_add(change.with.len())
                .wrapping_sub(change.range.len());
        }
        Some(offset.wrapping_add(moved))
    }

    /// The same changes for the text after `other`, which is for the same text. `None` when `other`
    /// changed something that these changes touch.
    pub(crate) fn after(&self, other: &Self) -> Option<Self> {
        let moved = |change: &Change| {
            let apart = other.0.iter().all(|o| !change.touches(o));
            let at = apart.then(|| other.map(change.range.start))??;
            Some(Change::new(at..at + change.range.len(), &change.with))
        };
        self.0.iter().map(moved).collect::<Option<_>>().map(Self)
    }

    /// The changes between two versions of a text that somebody else edited.
    ///
    /// Lines that are in both versions and in no other place of them are the same lines, and so are
    /// their equal neighbors. A line that changed where it stands keeps the start and the end that are
    /// the same. Everything else is new: where it was is not guessed.
    pub fn between(old: &str, new: &str) -> Self {
        let (a, b) = (lines(old), lines(new));
        let mut changes = Vec::new();
        let mut hunk = |from: Range<usize>, to: Range<usize>| {
            let line_at = |lines: &[Range<usize>], text: &str, i: usize| {
                lines.get(i).map_or(text.len(), |l| l.start)
            };
            if from.len() == to.len() {
                for (i, j) in from.zip(to) {
                    changes.extend(within_line(old, a[i].clone(), &new[b[j].clone()]));
                }
            } else {
                let old_bytes = line_at(&a, old, from.start)..line_at(&a, old, from.end);
                let new_bytes = line_at(&b, new, to.start)..line_at(&b, new, to.end);
                changes.push(Change::new(old_bytes, &new[new_bytes]));
            }
        };
        let (mut i, mut j) = (0, 0);
        for (x, y) in same_lines(&texts(old, &a), &texts(new, &b)) {
            if x > i || y > j {
                hunk(i..x, j..y);
            }
            (i, j) = (x + 1, y + 1);
        }
        if i < a.len() || j < b.len() {
            hunk(i..a.len(), j..b.len());
        }
        Self::new(changes)
    }
}

/// The lines of `text` with their line ends.
fn lines(text: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|line| {
            let line_start = start;
            start += line.len();
            line_start..start
        })
        .collect()
}

fn texts<'a>(text: &'a str, lines: &[Range<usize>]) -> Vec<&'a str> {
    lines.iter().map(|l| &text[l.clone()]).collect()
}

/// Pairs of lines that are the same in `a` and `b`, in order.
fn same_lines(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (rest_a, rest_b) = (&a[start..], &b[start..]);
    let end = rest_a
        .iter()
        .rev()
        .zip(rest_b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (mid_a, mid_b) = (&rest_a[..rest_a.len() - end], &rest_b[..rest_b.len() - end]);

    let mut pairs: Vec<(usize, usize)> = (0..start).map(|i| (i, i)).collect();
    let anchors = unique_in_order(mid_a, mid_b);
    // Without one, nothing between the equal start and end can be told apart.
    if !anchors.is_empty() {
        let (mut i, mut j) = (0, 0);
        for (x, y) in anchors.into_iter().chain([(mid_a.len(), mid_b.len())]) {
            let between = same_lines(&mid_a[i..x], &mid_b[j..y]);
            pairs.extend(
                between
                    .into_iter()
                    .map(|(p, q)| (start + i + p, start + j + q)),
            );
            if x < mid_a.len() {
                pairs.push((start + x, start + y));
            }
            (i, j) = (x + 1, y + 1);
        }
    }
    pairs.extend((0..end).map(|i| (a.len() - end + i, b.len() - end + i)));
    pairs
}

/// Lines with text that are once in `a` and once in `b`: the longest run of them that is in the same
/// order in both.
fn unique_in_order(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    #[derive(Default)]
    struct Seen {
        in_a: Vec<usize>,
        in_b: Vec<usize>,
    }
    let mut seen: HashMap<&str, Seen> = HashMap::new();
    for (i, line) in a.iter().enumerate() {
        seen.entry(line).or_default().in_a.push(i);
    }
    for (j, line) in b.iter().enumerate() {
        seen.entry(line).or_default().in_b.push(j);
    }
    let mut once: Vec<(usize, usize)> = seen
        .iter()
        .filter(|(line, _)| line.contains(|c: char| c.is_alphanumeric()))
        .filter_map(|(_, s)| {
            Some((*s.in_a.first()?, *s.in_b.first()?))
                .filter(|_| s.in_a.len() == 1 && s.in_b.len() == 1)
        })
        .collect();
    once.sort_unstable();

    // Longest increasing run of the second numbers: `ends[n]` is the best last pair of a run of n + 1.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(once.len());
    for (k, &(_, j)) in once.iter().enumerate() {
        let n = ends.partition_point(|&e| once[e].1 < j);
        before.push(n.checked_sub(1).map(|m| ends[m]));
        if n == ends.len() {
            ends.push(k);
        } else {
            ends[n] = k;
        }
    }
    let mut run: Vec<(usize, usize)> = std::iter::successors(ends.last().copied(), |&k| before[k])
        .map(|k| once[k])
        .collect();
    run.reverse();
    run
}

/// The change from the line `at` of `old` to `new`: what is between their equal start and end. Words
/// change as a whole.
fn within_line(old: &str, at: Range<usize>, new: &str) -> Option<Change> {
    let line = &old[at.clone()];
    if line == new {
        return None;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let splits_word = |text: &str, i: usize| {
        text[..i].chars().next_back().is_some_and(word)
            && text[i..].chars().next().is_some_and(word)
    };
    let mut start = line
        .char_indices()
        .zip(new.chars())
        .find(|((_, x), y)| x != y)
        .map_or(line.len().min(new.len()), |((i, _), _)| i);
    while splits_word(line, start) || splits_word(new, start) {
        start -= line[..start].chars().next_back().map_or(0, char::len_utf8);
    }
    let (rest, new_rest) = (&line[start..], &new[start..]);
    let mut end: usize = rest
        .chars()
        .rev()
        .zip(new_rest.chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum();
    while splits_word(rest, rest.len() - end) || splits_word(new_rest, new_rest.len() - end) {
        end -= rest[rest.len() - end..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
    }
    Some(Change::new(
        at.start + start..at.end - end,
        &new_rest[..new_rest.len() - end],
    ))
}

/// Joins changes that start where the last one ends, which can happen when classes next to each other
/// go away and others come.
pub(crate) fn join_touching(mut changes: Vec<Change>) -> Vec<Change> {
    changes.sort_by_key(|c| (c.range.start, c.range.end));
    let mut out: Vec<Change> = Vec::with_capacity(changes.len());
    for change in changes {
        match out.last_mut() {
            Some(last) if last.range.end >= change.range.start => {
                last.range.end = last.range.end.max(change.range.end);
                last.with.push_str(&change.with);
            }
            _ => out.push(change),
        }
    }
    out
}

/// Column display width of `ch` matching `rustc` `core::panic::Location::column()`:
/// tabs advance by 4 columns, Unicode bidi override/isolate controls (`U+202A..=U+202E`,
/// `U+2066..=U+2069`) and control chars (`width() == None`) by 1, wide Unicode characters by 2,
/// and zero-width marks (`U+061C`, `U+200E`, `U+200F`, `U+200B`, `U+0301`) by 0.
#[inline]
pub(crate) fn rustc_char_width(ch: char) -> u32 {
    match ch {
        '\t' => 4,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => 1,
        _ => ch.width().unwrap_or(1) as u32,
    }
}

/// 1-based display column after `prefix` (a slice of a single line with any leading BOM stripped).
#[inline]
pub(crate) fn display_col_of(prefix: &str) -> u32 {
    let mut col = 1u32;
    for ch in prefix.chars() {
        col += rustc_char_width(ch);
    }
    col
}

/// Precomputed line-start byte offsets for O(log L + line_len) rustc display `(line, col)` lookup.
pub(crate) struct LineIndex {
    line_starts: Vec<usize>,
    bom_len: usize,
}

impl LineIndex {
    /// Scans `text` once to record every 1-based line start (skipping a leading UTF-8 BOM on line
    /// 1, matching `core::panic::Location`).
    pub(crate) fn new(text: &str) -> Self {
        let bom_len = if text.starts_with('\u{feff}') { 3 } else { 0 };
        let mut line_starts = vec![bom_len];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Self {
            line_starts,
            bom_len,
        }
    }

    /// 1-based `(line, rustc display-width column)` of byte `offset` in `text`.
    #[inline]
    pub(crate) fn position(&self, text: &str, offset: usize) -> (u32, u32) {
        let clamped = offset.min(text.len());
        let line_idx = self
            .line_starts
            .partition_point(|&s| s <= clamped)
            .saturating_sub(1);
        let line_start = self.line_starts[line_idx];
        let col = if clamped <= line_start {
            1
        } else {
            display_col_of(&text[line_start..clamped])
        };
        ((line_idx + 1) as u32, col)
    }

    /// 1-based rustc display-width column of byte `offset` on known 1-based `line` in `text`.
    #[inline]
    pub(crate) fn col_on_line(&self, text: &str, line: u32, offset: usize) -> u32 {
        let line_idx = (line as usize).saturating_sub(1);
        let line_start = self
            .line_starts
            .get(line_idx)
            .copied()
            .unwrap_or(self.bom_len);
        let clamped = offset.min(text.len());
        if clamped <= line_start {
            1
        } else {
            display_col_of(&text[line_start..clamped])
        }
    }
}

/// 1-based `(line, rustc display-width column)` of byte `offset` inside `text` (ignoring a
/// leading UTF-8 BOM, matching `core::panic::Location`).
#[inline]
pub(crate) fn display_position(text: &str, offset: usize) -> (u32, u32) {
    let before = text[..offset].trim_start_matches('\u{feff}');
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    (line as u32, display_col_of(&before[line_start..]))
}

/// Byte offset inside a single line `line_text` (no trailing `\n`, leading BOM stripped) for a
/// 1-based rustc display `column`. Skips zero-width combining characters attached to the preceding
/// base character so token starts land on the actual base character.
pub(crate) fn display_col_offset(line_text: &str, column: u32) -> Option<usize> {
    if column == 0 {
        return None;
    }
    let mut col = 1u32;
    let mut zero_width_hit: Option<usize> = None;
    for (idx, ch) in line_text.char_indices() {
        let w = rustc_char_width(ch);
        if col == column {
            if w > 0 {
                return Some(idx);
            }
            zero_width_hit.get_or_insert(idx);
        } else if col > column {
            return None;
        }
        col += w;
    }
    if col == column {
        Some(line_text.len())
    } else {
        zero_width_hit
    }
}

fn advance_pos((mut line, mut col): (u32, u32), text: &str) -> (u32, u32) {
    for ch in text.chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += rustc_char_width(ch);
        }
    }
    (line, col)
}
