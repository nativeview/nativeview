//! Where a person is in a table, and which cells they mean: [`Selection`].

use nativeview_query::EntityId;

use crate::outline::Outline;
use crate::read::ViewRef;

/// What a table shows: the lines of a view, and its columns.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    /// The view.
    pub view: ViewRef<'a>,
    /// Its lines, up to date with it.
    pub outline: &'a Outline,
    /// Ids of the fields, from the first column to the last.
    pub fields: &'a [String],
}

/// A cell of what a table shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellAt {
    /// How many records stand above it. Headings do not count.
    pub record: usize,
    /// How many columns come before it.
    pub field: usize,
}

/// A way to go in a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorStep {
    /// So many records up.
    Up(usize),
    /// So many records down.
    Down(usize),
    /// To the column before.
    Before,
    /// To the column after.
    After,
    /// To the first record.
    Top,
    /// To the last record.
    Bottom,
    /// To the first column.
    First,
    /// To the last column.
    Last,
}

/// The cell a person is in, and the cells around it that they selected.
///
/// It knows cells by record and field. When the view changes, [`follow`](Self::follow) finds them again: the cursor
/// stays with its record, wherever an edit has sorted it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection(Option<Selected>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Selected {
    cursor: Spot,
    /// Two opposite corners. The cursor is between them.
    from: Spot,
    to: Spot,
}

/// A cell to remember.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Spot {
    at: CellAt,
    record: EntityId,
    field: String,
}

/// A cell that is there, read from where it is.
#[derive(Clone, Copy)]
struct Found<'a> {
    at: CellAt,
    record: &'a EntityId,
    field: &'a str,
}

impl Spot {
    fn found(&self) -> Found<'_> {
        Found { at: self.at, record: &self.record, field: &self.field }
    }

    /// Remembers another cell, in the memory it has: people hold an arrow key down.
    fn put(&mut self, found: Found<'_>) {
        self.at = found.at;
        self.record.0.clone_from(&found.record.0);
        found.field.clone_into(&mut self.field);
    }
}

impl From<Found<'_>> for Spot {
    fn from(found: Found<'_>) -> Self {
        Self { at: found.at, record: found.record.clone(), field: found.field.to_owned() }
    }
}

impl Selected {
    fn only(found: Found<'_>) -> Self {
        Self { cursor: found.into(), from: found.into(), to: found.into() }
    }
}

impl<'a> Shown<'a> {
    /// The cell, or the closest one there is. `None` if there are no cells.
    fn clamp(&self, at: CellAt) -> Option<CellAt> {
        Some(CellAt {
            record: at.record.min(self.outline.records().checked_sub(1)?),
            field: at.field.min(self.fields.len().checked_sub(1)?),
        })
    }

    fn find(&self, at: CellAt) -> Option<Found<'a>> {
        let at = self.clamp(at)?;
        Some(Found { at, record: self.outline.record(self.view, at.record)?, field: &self.fields[at.field] })
    }
}

impl CellAt {
    fn go(self, step: CursorStep) -> Self {
        let Self { record, field } = self;
        match step {
            CursorStep::Up(count) => Self { record: record.saturating_sub(count), field },
            CursorStep::Down(count) => Self { record: record.saturating_add(count), field },
            CursorStep::Before => Self { record, field: field.saturating_sub(1) },
            CursorStep::After => Self { record, field: field + 1 },
            CursorStep::Top => Self { record: 0, field },
            CursorStep::Bottom => Self { record: usize::MAX, field },
            CursorStep::First => Self { record, field: 0 },
            CursorStep::Last => Self { record, field: usize::MAX },
        }
    }
}

impl Selection {
    /// The cell a person is in: the one an edit changes.
    #[must_use]
    pub fn cursor(&self) -> Option<CellAt> {
        self.0.as_ref().map(|selected| selected.cursor.at)
    }

    /// The record and the field of the [`cursor`](Self::cursor).
    #[must_use]
    pub fn current(&self) -> Option<(&EntityId, &str)> {
        self.0.as_ref().map(|selected| (&selected.cursor.record, selected.cursor.field.as_str()))
    }

    /// The cell people came to last: the far end of a drag, or the cursor.
    #[must_use]
    pub fn end(&self) -> Option<CellAt> {
        self.0.as_ref().map(|selected| match selected.cursor.at {
            cursor if cursor == selected.from.at => selected.to.at,
            cursor if cursor == selected.to.at => selected.from.at,
            cursor => cursor,
        })
    }

    /// The first and the last of the selected cells. They are the same if it is one cell.
    #[must_use]
    pub fn range(&self) -> Option<(CellAt, CellAt)> {
        self.0.as_ref().map(|Selected { from, to, .. }| {
            let (from, to) = (from.at, to.at);
            let first = CellAt { record: from.record.min(to.record), field: from.field.min(to.field) };
            (first, CellAt { record: from.record.max(to.record), field: from.field.max(to.field) })
        })
    }

    /// Whether a cell is selected.
    #[must_use]
    pub fn contains(&self, cell: CellAt) -> bool {
        self.range().is_some_and(|(first, last)| {
            (first.record..=last.record).contains(&cell.record) && (first.field..=last.field).contains(&cell.field)
        })
    }

    /// Whether more than one cell is selected.
    #[must_use]
    pub fn is_range(&self) -> bool {
        self.range().is_some_and(|(first, last)| first != last)
    }

    /// The selected records and fields, in the order they are shown, as [`Cells`](crate::Cells) needs them.
    #[must_use]
    pub fn cells<'a>(&self, shown: Shown<'a>) -> (Vec<EntityId>, &'a [String]) {
        let Some((first, last)) = self.range() else {
            return (Vec::new(), &[]);
        };
        let records = (first.record..=last.record).filter_map(|at| shown.outline.record(shown.view, at).cloned());
        (records.collect(), shown.fields.get(first.field..=last.field).unwrap_or_default())
    }

    /// Selects a cell, or the closest one there is.
    pub fn select(&mut self, shown: Shown<'_>, cell: CellAt) {
        match (&mut self.0, shown.find(cell)) {
            (Some(Selected { cursor, from, to }), Some(found)) => {
                [cursor, from, to].into_iter().for_each(|spot| spot.put(found));
            }
            (_, found) => self.0 = found.map(Selected::only),
        }
    }

    /// Selects everything from the cursor to a cell, as a drag does, or a click with Shift.
    pub fn extend(&mut self, shown: Shown<'_>, cell: CellAt) {
        match (&mut self.0, shown.find(cell)) {
            (Some(Selected { cursor, from, to }), Some(found)) => {
                from.put(cursor.found());
                to.put(found);
            }
            _ => self.select(shown, cell),
        }
    }

    /// Selects all cells. The cursor stays where it is.
    pub fn select_all(&mut self, shown: Shown<'_>) {
        let last = CellAt { record: usize::MAX, field: usize::MAX };
        if let (Some(from), Some(to)) = (shown.find(CellAt::default()), shown.find(last)) {
            let cursor = self.0.take().map_or_else(|| from.into(), |selected| selected.cursor);
            self.0 = Some(Selected { cursor, from: from.into(), to: to.into() });
        }
    }

    /// Selects only the cursor. Says whether more was selected.
    pub fn collapse(&mut self) -> bool {
        let was_range = self.is_range();
        if let Some(Selected { cursor, from, to }) = &mut self.0 {
            [from, to].into_iter().for_each(|spot| spot.put(cursor.found()));
        }
        was_range
    }

    /// Selects nothing.
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// Goes to another cell, or with `extend`, selects everything on the way there too. Without a cursor, it goes to
    /// the first cell.
    pub fn go(&mut self, shown: Shown<'_>, step: CursorStep, extend: bool) {
        let Some(selected) = &self.0 else {
            return self.select(shown, CellAt::default());
        };
        if !extend {
            return self.select(shown, selected.cursor.at.go(step));
        }
        let end = self.end().unwrap_or_default();
        self.extend(shown, end.go(step));
    }

    /// Goes to the next cell as Tab does, or down as Enter does, and says whether there is one.
    ///
    /// While several cells are selected, it goes around in them, so that people can fill them in one by one. The
    /// last one leads to the first.
    pub fn next(&mut self, shown: Shown<'_>, down: bool, back: bool) -> bool {
        let Some(at) = self.cursor() else {
            return false;
        };
        if !self.is_range() {
            let step = match (down, back) {
                (true, true) => CursorStep::Up(1),
                (true, false) => CursorStep::Down(1),
                (false, true) => CursorStep::Before,
                (false, false) => CursorStep::After,
            };
            self.select(shown, at.go(step));
            return self.cursor() != Some(at);
        }
        let Some((first, last)) = self.range() else {
            return false;
        };
        let (rows, columns) = (last.record - first.record + 1, last.field - first.field + 1);
        let (row, column) = (at.record - first.record, at.field - first.field);
        let (place, len) = (if down { column * rows + row } else { row * columns + column }, rows * columns);
        let place = if back { (place + len - 1) % len } else { (place + 1) % len };
        let (row, column) = if down { (place % rows, place / rows) } else { (place / columns, place % columns) };
        let cell = CellAt { record: first.record + row, field: first.field + column };
        if let (Some(selected), Some(found)) = (&mut self.0, shown.find(cell)) {
            selected.cursor.put(found);
        }
        true
    }

    /// Records have other ids now, as new ones do once the server knows them. `id` gives those that have.
    pub fn rename(&mut self, id: impl Fn(&EntityId) -> Option<EntityId>) {
        let spots = self.0.iter_mut().flat_map(|Selected { cursor, from, to }| [cursor, from, to]);
        for spot in spots {
            if let Some(id) = id(&spot.record) {
                spot.record = id;
            }
        }
    }

    /// Finds the selected cells again after the view or the columns have changed.
    ///
    /// The cursor stays with its record. If the record is not shown any more, it goes to the one that has its place, or
    /// to the closed one it is below.
    /// Several cells stay selected if they still are next to each other: else a change could spread the selection
    /// over records nobody meant, and only the cursor is left.
    pub fn follow(&mut self, shown: Shown<'_>) {
        let Some(selected) = self.0.take() else {
            return;
        };
        let find = |spot: &Spot| {
            // Below a record that was closed, it goes to that one.
            let record = shown.outline.stand_in(shown.view, &spot.record, spot.at.record);
            let field = shown.fields.iter().position(|field| *field == spot.field);
            let is_found = record.is_some_and(|(_, is_shown)| is_shown) && field.is_some();
            let record = record.map_or(spot.at.record, |(at, _)| at);
            let at = CellAt { record, field: field.unwrap_or(spot.at.field) };
            Some((shown.find(at)?, is_found))
        };
        let Some((cursor, _)) = find(&selected.cursor) else {
            return;
        };
        let corners = find(&selected.from).zip(find(&selected.to));
        let same_shape = |from: Found<'_>, to: Found<'_>| {
            let moved = |new: usize, old: usize| new as isize - old as isize;
            let (from, to) = (from.at, to.at);
            let (old_from, old_to) = (selected.from.at, selected.to.at);
            moved(from.record, old_from.record) == moved(to.record, old_to.record)
                && moved(from.field, old_from.field) == moved(to.field, old_to.field)
        };
        self.0 = Some(match corners {
            Some(((from, true), (to, true))) if same_shape(from, to) => {
                Selected { cursor: cursor.into(), from: from.into(), to: to.into() }
            }
            _ => Selected::only(cursor),
        });
        // A cursor whose record is gone, or has left the others, is not between the corners.
        if self.cursor().is_some_and(|cursor| !self.contains(cursor)) {
            self.collapse();
        }
    }
}
