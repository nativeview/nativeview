//! A passage of a long text around what was found in it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

/// The passage, with what to highlight in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excerpt {
    /// Bytes of the whole text.
    pub range: Range<usize>,
    /// Bytes of the passage, not of the whole text.
    pub marks: Vec<Range<usize>>,
}

/// Find the earliest passage with the most distinct highlighted strings.
/// A single match longer than the byte budget is kept intact. Invalid or empty byte
/// ranges are ignored and overlapping ranges are merged before selecting the passage.
#[must_use]
pub fn excerpt(text: &str, ranges: &[Range<usize>], length: usize) -> Excerpt {
    let ranges = valid_ranges(text, ranges);
    let mut core = 0..0;
    let mut best = 0;
    let mut counts = HashMap::new();
    let mut right = 0;
    for (left, range) in ranges.iter().enumerate() {
        // Each mark enters and leaves the window once, even when all marks are identical.
        while let Some(next) = ranges.get(right) {
            if right > left && next.end - range.start > length {
                break;
            }
            *counts.entry(&text[next.clone()]).or_insert(0_usize) += 1;
            right += 1;
        }
        if counts.len() > best {
            best = counts.len();
            core = range.start..ranges[right - 1].end;
        }
        let key = &text[range.clone()];
        if let Some(n) = counts.get_mut(key) {
            *n -= 1;
            if *n == 0 {
                counts.remove(key);
            }
        }
    }
    // A third of the room stands before what was found, the rest behind it.
    let room = length.saturating_sub(core.len());
    let from = boundary(text, core.start.saturating_sub(room / 3), false).min(core.start);
    let to = boundary(text, from.saturating_add(length).min(text.len()), true).max(core.end);
    let marks = ranges
        .iter()
        .filter(|r| r.start >= from && r.end <= to)
        .map(|r| r.start - from..r.end - from)
        .collect();
    Excerpt {
        range: from..to,
        marks,
    }
}

fn valid_ranges<'a>(text: &str, ranges: &'a [Range<usize>]) -> Cow<'a, [Range<usize>]> {
    let valid = |r: &Range<usize>| !r.is_empty() && text.get(r.clone()).is_some();
    if ranges.iter().all(valid) && ranges.windows(2).all(|pair| pair[0].end <= pair[1].start) {
        return Cow::Borrowed(ranges);
    }
    let mut sorted: Vec<_> = ranges.iter().filter(|r| valid(r)).cloned().collect();
    sorted.sort_unstable_by_key(|r| r.start);
    sorted.dedup_by(|next, kept| {
        if next.start >= kept.end {
            return false;
        }
        kept.end = kept.end.max(next.end);
        true
    });
    Cow::Owned(sorted)
}

/// The nearest place between two words, before `at` with `back`, else behind it.
fn boundary(text: &str, at: usize, back: bool) -> usize {
    if at == 0 || at >= text.len() {
        return at.min(text.len());
    }
    let mut at = at;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    if back {
        if text[at..].starts_with(char::is_whitespace) {
            return at;
        }
        text[..at].rfind(char::is_whitespace).unwrap_or(at)
    } else {
        text[at..]
            .char_indices()
            .find(|(_, c)| c.is_whitespace())
            .map_or(at, |(more, c)| at + more + c.len_utf8())
    }
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "one mark is a list of one range"
)]
mod tests {
    use super::*;

    fn cut(text: &str, words: &[&str], length: usize) -> (String, Vec<String>) {
        let mut ranges: Vec<Range<usize>> = words
            .iter()
            .flat_map(|w| text.match_indices(w).map(|(at, w)| at..at + w.len()))
            .collect();
        ranges.sort_by_key(|r| r.start);
        let found = excerpt(text, &ranges, length);
        let passage = &text[found.range];
        (
            passage.to_owned(),
            found
                .marks
                .into_iter()
                .map(|m| passage[m].to_owned())
                .collect(),
        )
    }

    #[test]
    fn the_passage_with_most_of_the_query() {
        let text = "alpha one two three four five alpha six beta seven eight nine ten";
        let (passage, marks) = cut(text, &["alpha", "beta"], 24);
        assert!(
            passage.contains("alpha six beta") && passage.len() <= 24,
            "{passage}"
        );
        assert_eq!(marks, ["alpha", "beta"]);
    }

    #[test]
    fn it_is_cut_between_words_and_letters() {
        let text = "Übermäßig größere Äpfel und süße Öle für Käufer";
        for length in 0..text.len() + 4 {
            let (passage, _) = cut(text, &["süße"], length);
            assert!(passage.contains("süße"), "{length}: {passage}");
            assert!(
                passage
                    .split_whitespace()
                    .all(|w| text.split_whitespace().any(|t| t == w)),
                "{length}: {passage}"
            );
        }
        assert_eq!(cut(text, &[], 23).0, "Übermäßig größere");
        assert_eq!(
            excerpt("", &[], 20),
            Excerpt {
                range: 0..0,
                marks: vec![]
            }
        );
        assert_eq!(
            excerpt("word", &[0..4], 2),
            Excerpt {
                range: 0..4,
                marks: vec![0..4]
            }
        );
    }
}
