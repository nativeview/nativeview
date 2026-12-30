//! Where an edit took place, from the text before and after it and the selection it started from.

use super::state::MaskSelection;

/// What an edit replaced: `old[start..old_end]` became `new[start..new_end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct EditSpan {
    pub(super) start: usize,
    pub(super) old_end: usize,
    pub(super) new_end: usize,
}

impl EditSpan {
    /// The edit that turns `old` into `new` at `selection`: typing or pasting over it, or, from a
    /// caret, deleting backward or forward. `None` when the text changed somewhere else.
    ///
    /// The texts alone leave the place open inside a run of equal characters (`555` after one more
    /// `5`), so the selection decides.
    pub(super) fn at_selection(
        old: &[char],
        new: &[char],
        selection: MaskSelection,
        post_caret: Option<usize>,
    ) -> Option<Self> {
        let MaskSelection { start, end, .. } = selection;
        let removed = old.len().saturating_sub(new.len());
        let deletes = selection.is_collapsed() && removed > 0;
        // A deletion within repeated digits can be either Backspace or Delete.
        // Only the post-edit caret distinguishes the two.
        let mut candidates = [
            Some((start, end)),
            start
                .checked_sub(removed)
                .filter(|_| deletes)
                .map(|from| (from, start)),
            deletes.then_some((start, start + removed)),
        ]
        .into_iter()
        .flatten()
        .filter_map(|(start, old_end)| Self::replacing(old, new, start, old_end));
        let first = candidates.next()?;
        if post_caret.is_none_or(|post| post == first.new_end) {
            return Some(first);
        }
        candidates
            .find(|span| Some(span.new_end) == post_caret)
            .or(Some(first))
    }

    /// The shortest edit that turns `old` into `new`, wherever it took place.
    pub(super) fn shortest(old: &[char], new: &[char]) -> Self {
        let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let same_end = old[start..]
            .iter()
            .rev()
            .zip(new[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        Self {
            start,
            old_end: old.len() - same_end,
            new_end: new.len() - same_end,
        }
    }

    /// Replacing `old[start..old_end]`, if that leads to `new`.
    fn replacing(old: &[char], new: &[char], start: usize, old_end: usize) -> Option<Self> {
        let (before, after) = (old.get(..start)?, old.get(old_end..)?);
        let new_end = new
            .len()
            .checked_sub(after.len())
            .filter(|&end| end >= start)?;
        (new.starts_with(before) && new.ends_with(after)).then_some(Self {
            start,
            old_end,
            new_end,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(old: &str, new: &str, selection: MaskSelection) -> Option<(usize, usize, usize)> {
        let (old, new): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        EditSpan::at_selection(&old, &new, selection, None).map(|s| (s.start, s.old_end, s.new_end))
    }

    #[test]
    fn the_selection_places_an_edit_inside_equal_characters() {
        assert_eq!(
            span("5555", "55555", MaskSelection::caret(1)),
            Some((1, 1, 2))
        );
        assert_eq!(
            span("5555", "555", MaskSelection::caret(2)),
            Some((1, 2, 1))
        );
        assert_eq!(
            span("5555", "555", MaskSelection::caret(0)),
            Some((0, 1, 0))
        );
        assert_eq!(span("5555", "55", MaskSelection::caret(4)), Some((2, 4, 2)));
        assert_eq!(
            span("1234", "124", MaskSelection::range(3, 1)),
            Some((1, 3, 2))
        );
        assert_eq!(
            span("1234", "134", MaskSelection::range(1, 3)),
            Some((1, 3, 2))
        );
        assert_eq!(span("12", "12", MaskSelection::caret(1)), Some((1, 1, 1)));
        assert_eq!(span("", "é1", MaskSelection::caret(0)), Some((0, 0, 2)));
        assert_eq!(span("12", "", MaskSelection::range(0, 2)), Some((0, 2, 0)));
    }

    #[test]
    fn a_change_elsewhere_has_no_span_at_the_selection() {
        assert_eq!(span("123", "1923", MaskSelection::caret(3)), None);
        assert_eq!(span("123", "23", MaskSelection::caret(3)), None);
        assert_eq!(span("123", "1234", MaskSelection::caret(9)), None);
        assert_eq!(span("123", "9", MaskSelection::range(1, 2)), None);

        let (old, new): (Vec<char>, Vec<char>) =
            ("123".chars().collect(), "1923".chars().collect());
        let shortest = EditSpan::shortest(&old, &new);
        assert_eq!(
            (shortest.start, shortest.old_end, shortest.new_end),
            (1, 1, 2)
        );
        let grown: Vec<char> = "5555".chars().collect();
        let shortest = EditSpan::shortest(&grown[..3], &grown);
        assert_eq!(
            (shortest.start, shortest.old_end, shortest.new_end),
            (3, 3, 4)
        );
    }
}
