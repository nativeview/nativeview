//! Records below others in a [`UseTable`]: opening and closing, moving them in and out, and adding new ones there.

use nativeview_collection::{
    CellAt, Changes, Collection, Edit, Line, Moved, Outline, Place, PlaceError, Selection, Shown, ViewId,
};
use nativeview_query::{EntityId, EntityValue, FieldOp};

use super::{Outcome, Problem, Reveal, UseTable};

/// What opening or closing means where people are.
enum Fold {
    /// Open or close what is below these.
    Records(Vec<EntityId>),
    /// Open or close this group.
    Group(Vec<EntityValue>),
    /// Go to the record with so many others above it.
    Go(usize),
    /// Everything is open or closed already.
    Nothing,
}

/// `None` if the view has nothing that opens or closes.
fn fold(selection: &Selection, shown: Shown<'_>, open: bool) -> Option<Fold> {
    let Shown { view, outline, .. } = shown;
    let is_grouped = !view.spec().groups.is_empty();
    if view.spec().nest.is_none() && !is_grouped {
        return None;
    }
    let record = |at| match outline.line(view, outline.line_of(at)?)? {
        Line::Record { id, depth, children, is_open, .. } => Some((id, depth, (children > 0).then_some(is_open))),
        Line::Heading { .. } => None,
    };
    let selected = selection.range().into_iter().flat_map(|(first, last)| first.record..=last.record);
    let others = selected.filter_map(record).filter(|(_, _, is_open)| *is_open == Some(!open));
    let others: Vec<EntityId> = others.map(|(id, ..)| id.clone()).collect();
    if !others.is_empty() {
        return Some(Fold::Records(others));
    }

    let at = selection.cursor().map(|cursor| cursor.record);
    let here = at.and_then(|at| Some((at, record(at)?)));
    let line = at.and_then(|at| outline.line_of(at));
    let above = || match outline.line(view, outline.above(view, line?)?)? {
        Line::Record { at, .. } => Some(at),
        Line::Heading { .. } => None,
    };
    Some(match here {
        // Its children come right after it.
        Some((at, (_, _, Some(true)))) if open => Fold::Go(at + 1),
        Some((_, (_, depth, _))) if !open && depth > 0 => above().map_or(Fold::Nothing, Fold::Go),
        _ if !is_grouped => Fold::Nothing,
        _ if open => {
            let is_closed = |line: &usize| {
                let line = outline.line(view, *line);
                matches!(line, Some(Line::Heading { is_open: false, .. }))
            };
            let closed = outline.headings().map(|(line, _)| line).filter(is_closed);
            let closest = closed.min_by_key(|closed| closed.abs_diff(line.unwrap_or(0)));
            closest.map_or(Fold::Nothing, |line| Fold::Group(outline.path(view, line)))
        }
        _ => line.map_or(Fold::Nothing, |line| Fold::Group(outline.path(view, line))),
    })
}

impl UseTable {
    fn unfold(self, change: impl FnOnce(&mut Outline) -> bool) {
        self.leave();
        self.change(|state| if change(&mut state.outline) { state.refresh(self, true) } else { Vec::new() });
    }

    /// Opens or closes a group. An edit in it ends.
    pub fn set_open(self, group: &[EntityValue], open: bool) {
        self.unfold(|outline| outline.set_open(group, open));
    }

    /// Shows or hides the records below one, see [`ViewSpec::nest`](nativeview_collection::ViewSpec::nest). An edit in
    /// it ends.
    pub fn set_record_open(self, record: &EntityId, open: bool) {
        self.set_records_open(&[self.collection().known_as(record)], open);
    }

    fn set_records_open(self, records: &[EntityId], open: bool) {
        let set = |outline: &mut Outline| {
            records.iter().filter(|record| outline.set_record_open(record, open)).count() > 0
        };
        self.unfold(set);
    }

    /// Opens or closes what is below the selected records.
    ///
    /// If there is nothing to close, it goes to the record above, and from the top it closes the group around that. If
    /// there is nothing to open, it goes to the first record below, and else opens the closest group that is closed.
    pub(super) fn fold(self, open: bool) -> Outcome {
        self.leave();
        match self.now(|state, shown| fold(&state.selection, shown, open)).flatten() {
            None => return Outcome::Ignored,
            Some(Fold::Records(records)) => self.set_records_open(&records, open),
            Some(Fold::Group(group)) => self.set_open(&group, open),
            Some(Fold::Go(record)) => {
                self.go(Reveal::Cursor, |selection, shown| {
                    let field = selection.cursor().unwrap_or_default().field;
                    selection.select(shown, CellAt { record, field });
                });
            }
            Some(Fold::Nothing) => {}
        }
        Outcome::Done
    }

    /// Puts the selected records below the one in front of them, see [`Collection::indent`]. One undo takes it back.
    pub fn indent(self) -> Outcome {
        self.shift(Collection::indent)
    }

    /// Puts the selected records beside the one they are below, see [`Collection::outdent`]. One undo takes it back.
    pub fn outdent(self) -> Outcome {
        self.shift(Collection::outdent)
    }

    fn shift(
        self,
        shift: impl FnOnce(&Collection, ViewId, &[Moved]) -> Result<Changes, PlaceError>,
    ) -> Outcome {
        let Some(nest) = self.look(|view| view.spec().nest.clone()).flatten() else {
            return Outcome::Ignored;
        };
        self.leave();
        let moved = self.now(|state, shown| {
            let selected = state.selection.range().into_iter().flat_map(|(first, last)| first.record..=last.record);
            let moved = selected.filter_map(|at| {
                let from = shown.outline.path(shown.view, shown.outline.line_of(at)?);
                Some(Moved { record: shown.outline.record(shown.view, at)?.clone(), from })
            });
            moved.collect::<Vec<_>>()
        });
        let moved = moved.unwrap_or_default();
        let changes = match self.view.work_out(|collection, view| shift(collection, view, &moved)) {
            Ok(changes) => changes,
            Err(error) => {
                self.report(Some(error.into()));
                return Outcome::Done;
            }
        };
        // Half of a move would put the records where nobody wants them.
        if !changes.iter().flat_map(|(_, patch)| patch.keys()).all(|field| self.can_change(field)) {
            self.report(Some(Problem::Refused(changes.len())));
            return Outcome::Done;
        }
        let above = changes.iter().filter_map(|(_, patch)| match patch.get(&nest) {
            Some(FieldOp::Set(EntityValue::Ref(above))) => Some(above.clone()),
            _ => None,
        });
        // First, so that the records can be seen all the time and stay selected.
        self.set_records_open(&above.collect::<Vec<_>>(), true);
        self.write(|_, _| Edit { changes, refused: 0 });
        self.go(Reveal::Cursor, |_, _| ());
        Outcome::Done
    }

    /// Adds a record below another one, after all that are there, and starts to edit its first cell.
    pub fn add_below(self, record: &EntityId) -> Option<EntityId> {
        self.add(Place { below: Some(&self.collection().known_as(record)), ..Place::default() })
    }

    /// Opens a record and all above it.
    pub(super) fn open_down_to(self, record: &EntityId) {
        let way = self.look(|view| {
            std::iter::successors(Some(record), |record| view.above(record)).cloned().collect::<Vec<_>>()
        });
        self.set_records_open(&way.unwrap_or_default(), true);
    }
}
