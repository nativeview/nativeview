//! A passage of a long text around what was found in it.

use std::ops::Range;

/// The passage, with what to highlight in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excerpt {
    /// Bytes of the whole text.
    pub range: Range<usize>,
    /// Bytes of the passage, not of the whole text.
    pub marks: Vec<Range<usize>>,
}

/// The passage of at most `length` bytes, cut between words, that has the most different parts of `ranges`; the first
/// of them if several have as many. Without ranges it is the beginning of the text.
///
/// `ranges` are what [`Matcher::ranges`](crate::Matcher::ranges) says about `text`.
#[must_use]
pub fn excerpt(text: &str, ranges: &[Range<usize>], length: usize) -> Excerpt {
    let mut best = (0, 0..0);
    for (first, range) in ranges.iter().enumerate() {
        // The first is taken even where it alone is longer than the passage.
        let within = ranges[first + 1..]
            .iter()
            .take_while(|r| r.end - range.start <= length);
        let mut different = vec![&text[range.clone()]];
        let mut end = range.end;
        for r in within {
            end = r.end;
            if !different.contains(&&text[r.clone()]) {
                different.push(&text[r.clone()]);
            }
        }
        if different.len() > best.0 {
            best = (different.len(), range.start..end);
        }
    }
    let core = best.1;
    // A third of the room stands before what was found, the rest behind it.
    let room = length.saturating_sub(core.len());
    let from = boundary(text, core.start.saturating_sub(room / 3), false).min(core.start);
    let to = boundary(text, (from + length).min(text.len()), true).max(core.end);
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
