//! Changes of a text, and where things are after them.

use std::collections::HashMap;
use std::ops::Range;

/// `with` takes the place of the bytes in `range`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Replaced bytes, empty for an insertion.
    pub range: Range<usize>,
    /// The new text.
    pub with: String,
}

impl Change {
    pub(crate) fn new(range: Range<usize>, with: impl Into<String>) -> Self {
        Self { range, with: with.into() }
    }
}

/// Changes of one text that happen together, in the order of the text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Patch(Vec<Change>);

impl Patch {
    /// `changes` must not overlap.
    pub(crate) fn new(mut changes: Vec<Change>) -> Self {
        changes.sort_by_key(|c| (c.range.start, c.range.end));
        debug_assert!(changes.is_sorted_by(|a, b| a.range.end <= b.range.start), "{changes:?}");
        Self(changes)
    }

    /// The changes, in the order of the text.
    pub fn changes(&self) -> &[Change] {
        &self.0
    }

    /// Whether the text stays the same.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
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
    pub(crate) fn inverse(&self, text: &str) -> Self {
        let mut moved = 0;
        let back = self.0.iter().map(|change| {
            let start = change.range.start.wrapping_add(moved);
            moved = moved.wrapping_add(change.with.len()).wrapping_sub(change.range.len());
            Change::new(start..start + change.with.len(), &text[change.range.clone()])
        });
        Self(back.collect())
    }

    /// Where the thing that starts at `offset` is after the changes. `None` when it was replaced.
    pub(crate) fn map(&self, offset: usize) -> Option<usize> {
        let mut moved = 0usize;
        for change in &self.0 {
            if offset < change.range.start {
                break;
            }
            if offset < change.range.end {
                return None;
            }
            moved = moved.wrapping_add(change.with.len()).wrapping_sub(change.range.len());
        }
        Some(offset.wrapping_add(moved))
    }

    /// The same changes for the text after `other`, which is for the same text. `None` when `other`
    /// changed something that these changes touch.
    pub(crate) fn after(&self, other: &Self) -> Option<Self> {
        let moved = |change: &Change| {
            let Range { start, end } = change.range;
            let apart = other.0.iter().all(|o| o.range.end < start || end < o.range.start);
            let at = apart.then(|| other.map(start))??;
            Some(Change::new(at..at + (end - start), &change.with))
        };
        self.0.iter().map(moved).collect::<Option<_>>().map(Self)
    }

    /// The changes between two versions of a text that somebody else edited.
    ///
    /// Lines that are in both versions and in no other place of them are the same lines, and so are
    /// their equal neighbors. A line that changed where it stands keeps the start and the end that are
    /// the same. Everything else is new: where it was is not guessed.
    pub(crate) fn between(old: &str, new: &str) -> Self {
        let (a, b) = (lines(old), lines(new));
        let mut changes = Vec::new();
        let mut hunk = |from: Range<usize>, to: Range<usize>| {
            let line_at = |lines: &[Range<usize>], text: &str, i: usize| lines.get(i).map_or(text.len(), |l| l.start);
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
    let end = rest_a.iter().rev().zip(rest_b.iter().rev()).take_while(|(x, y)| x == y).count();
    let (mid_a, mid_b) = (&rest_a[..rest_a.len() - end], &rest_b[..rest_b.len() - end]);

    let mut pairs: Vec<(usize, usize)> = (0..start).map(|i| (i, i)).collect();
    let anchors = unique_in_order(mid_a, mid_b);
    // Without one, nothing between the equal start and end can be told apart.
    if !anchors.is_empty() {
        let (mut i, mut j) = (0, 0);
        for (x, y) in anchors.into_iter().chain([(mid_a.len(), mid_b.len())]) {
            let between = same_lines(&mid_a[i..x], &mid_b[j..y]);
            pairs.extend(between.into_iter().map(|(p, q)| (start + i + p, start + j + q)));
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
        .filter_map(|(_, s)| Some((*s.in_a.first()?, *s.in_b.first()?)).filter(|_| s.in_a.len() == 1 && s.in_b.len() == 1))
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
    let mut run: Vec<(usize, usize)> =
        std::iter::successors(ends.last().copied(), |&k| before[k]).map(|k| once[k]).collect();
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
        text[..i].chars().next_back().is_some_and(word) && text[i..].chars().next().is_some_and(word)
    };
    let mut start = line.char_indices().zip(new.chars()).find(|((_, x), y)| x != y).map_or(line.len().min(new.len()), |((i, _), _)| i);
    while splits_word(line, start) || splits_word(new, start) {
        start -= line[..start].chars().next_back().map_or(0, char::len_utf8);
    }
    let (rest, new_rest) = (&line[start..], &new[start..]);
    let mut end: usize =
        rest.chars().rev().zip(new_rest.chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    while splits_word(rest, rest.len() - end) || splits_word(new_rest, new_rest.len() - end) {
        end -= rest[rest.len() - end..].chars().next().map_or(0, char::len_utf8);
    }
    Some(Change::new(at.start + start..at.end - end, &new_rest[..new_rest.len() - end]))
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
