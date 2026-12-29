//! What of the selection a cell shows: [`Marks`].

use nativeview_collection_view::prelude::{CellAt, UseTable};
use nativeview_reactive::LocalSignal;

use super::pointer::Drag;

/// The selection, with everything that cells need to know of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Selected {
    pub(super) first: CellAt,
    pub(super) last: CellAt,
    pub(super) cursor: CellAt,
    /// The line of the first record.
    first_line: usize,
    /// The first and the last of the records that get values when people let go of the knob.
    filled: Option<(usize, usize)>,
    has_knob: bool,
}

/// What a cell shows of the selection.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "each of them is a line or a colour of its own")]
pub(super) struct Marks {
    pub(super) is_selected: bool,
    /// One of several that are selected, and not the cursor.
    pub(super) is_tinted: bool,
    /// Gets a value when people let go.
    pub(super) is_filled: bool,
    pub(super) is_cursor: bool,
    /// The sides where the outline of the selection runs, or of what gets values.
    pub(super) edges: Edges,
    /// The outline runs right below the cell or behind it, and takes the place of the line there.
    pub(super) is_above: bool,
    pub(super) is_before: bool,
    pub(super) has_knob: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "a cell has four sides")]
pub(super) struct Edges {
    pub(super) top: bool,
    pub(super) bottom: bool,
    pub(super) start: bool,
    pub(super) end: bool,
}

impl Selected {
    /// What is selected now. The caller runs again when that changes.
    pub(super) fn now(table: UseTable, drag: LocalSignal<Option<Drag>>) -> Option<Self> {
        let (cursor, (first, last)) = table.selection(|selection| Some((selection.cursor()?, selection.range()?)))?;
        let can_change = |field: &String| table.rules(|rules| rules.of(field).is_possible());
        let has_knob = table.editing().is_none()
            && table.fields().get(first.field..=last.field).is_some_and(|fields| fields.iter().any(can_change));
        let filled = drag.with(|drag| match drag {
            Some(Drag::Fill(to)) if *to > last.record => Some((last.record + 1, *to)),
            Some(Drag::Fill(to)) if *to < first.record => Some((*to, first.record - 1)),
            _ => None,
        });
        let first_line = table.read(|shown| shown.outline.line_of(first.record)).flatten()?;
        Some(Self { first, last, cursor, first_line, filled, has_knob })
    }

    /// Whether this is the only cell that is selected.
    pub(super) fn is_only(&self, at: CellAt) -> bool {
        self.first == at && self.last == at
    }

    /// What the cell of a record shows, which is the one at `at`, in this line.
    pub(super) fn marks(&self, at: CellAt, line: usize) -> Marks {
        let (first, last) = (self.first, self.last);
        let in_column = (first.field..=last.field).contains(&at.field);
        let in_record = (first.record..=last.record).contains(&at.record);
        let is_selected = in_column && in_record;
        let is_filled = in_column && self.filled.is_some_and(|(from, to)| (from..=to).contains(&at.record));
        // What gets values has no line where the selection has one already.
        let (top, bottom) = match self.filled.filter(|_| is_filled) {
            Some((_, to)) if to > last.record => (None, Some(to)),
            Some((to, _)) => (Some(to), None),
            None => (Some(first.record), Some(last.record)),
        };
        let edges = Edges {
            top: Some(at.record) == top,
            bottom: Some(at.record) == bottom,
            start: at.field == first.field,
            end: at.field == last.field,
        };
        Marks {
            is_selected,
            is_tinted: is_selected && at != self.cursor && first != last,
            is_filled,
            is_cursor: at == self.cursor,
            edges: if is_selected || is_filled { edges } else { Edges::default() },
            is_above: in_column && line + 1 == self.first_line,
            is_before: in_record && at.field + 1 == first.field,
            has_knob: self.has_knob && at == last,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(record: usize, field: usize) -> CellAt {
        CellAt { record, field }
    }

    /// Records 1 and 2 in columns 1 and 2, below a heading at line 0.
    fn selected(filled: Option<(usize, usize)>) -> Selected {
        Selected { first: at(1, 1), last: at(2, 2), cursor: at(1, 1), first_line: 2, filled, has_knob: true }
    }

    #[test]
    fn a_range_has_one_outline() {
        let selected = selected(None);
        let edges = |record, field| {
            let Edges { top, bottom, start, end } = selected.marks(at(record, field), record + 1).edges;
            [top, bottom, start, end]
        };
        assert_eq!(edges(1, 1), [true, false, true, false]);
        assert_eq!(edges(1, 2), [true, false, false, true]);
        assert_eq!(edges(2, 1), [false, true, true, false]);
        assert_eq!(edges(2, 2), [false, true, false, true]);
        assert_eq!(
            (edges(0, 1), edges(3, 1), edges(1, 0), edges(1, 3)),
            ([false; 4], [false; 4], [false; 4], [false; 4])
        );
    }

    #[test]
    fn the_cursor_stays_clear_and_the_knob_is_at_the_end() {
        let selected = selected(None);
        let cursor = selected.marks(at(1, 1), 2);
        assert!(cursor.is_selected && cursor.is_cursor && !cursor.is_tinted && !cursor.has_knob);
        let end = selected.marks(at(2, 2), 3);
        assert!(end.is_selected && end.is_tinted && end.has_knob && !end.is_cursor);
        let one = Selected { last: at(1, 1), ..selected };
        let only = one.marks(at(1, 1), 2);
        assert!(only.has_knob && !only.is_tinted, "a single cell has an outline and no tint");
    }

    #[test]
    fn neighbours_make_room_for_the_outline() {
        let selected = selected(None);
        assert!(selected.marks(at(0, 1), 1).is_above && selected.marks(at(0, 2), 1).is_above);
        assert!(!selected.marks(at(0, 0), 1).is_above && !selected.marks(at(0, 3), 1).is_above);
        assert!(!selected.marks(at(0, 1), 0).is_above, "a heading stands between them");
        assert!(selected.marks(at(1, 0), 2).is_before && selected.marks(at(2, 0), 3).is_before);
        assert!(!selected.marks(at(3, 0), 4).is_before && !selected.marks(at(1, 1), 2).is_before);
    }

    #[test]
    fn what_gets_values_has_an_outline_of_its_own() {
        let down = selected(Some((3, 5)));
        assert!(down.marks(at(3, 1), 4).is_filled && !down.marks(at(3, 1), 4).is_selected);
        assert_eq!(
            down.marks(at(3, 1), 4).edges,
            Edges { start: true, ..Edges::default() },
            "the selection ends there"
        );
        assert_eq!(down.marks(at(5, 2), 6).edges, Edges { bottom: true, end: true, ..Edges::default() });
        assert!(!down.marks(at(6, 1), 7).is_filled && !down.marks(at(4, 3), 5).is_filled);
        assert_eq!(down.marks(at(2, 2), 3).edges, Edges { bottom: true, end: true, ..Edges::default() });
        let up = selected(Some((0, 0)));
        assert_eq!(up.marks(at(0, 1), 1).edges, Edges { top: true, start: true, ..Edges::default() });
    }
}
