//! Moving records in a [`UseTable`]: to another group or place, as when people drag them, and a level down or up.

use nativeview_collection::{Changes, Collection, Edit, Moved, Place, PlaceError, ViewId};
use nativeview_query::{EntityId, EntityValue, FieldOp};

use super::{Outcome, Problem, Reveal, UseTable};

impl UseTable {
    /// The selected records, each with the group it stands in: what [`place`](Self::place) moves.
    #[must_use]
    pub fn selected_records(self) -> Vec<Moved> {
        let moved = self.now(|state, shown| {
            let selected = state.selection.range().into_iter().flat_map(|(first, last)| first.record..=last.record);
            let moved = selected.filter_map(|at| {
                let from = shown.outline.path(shown.view, shown.outline.line_of(at)?);
                Some(Moved { record: shown.outline.record(shown.view, at)?.clone(), from })
            });
            moved.collect::<Vec<_>>()
        });
        moved.unwrap_or_default()
    }

    /// Puts records in another place of the view: the fields that decide on it change, see [`Collection::place`]. One
    /// undo takes it back.
    ///
    /// Says whether they are there. If not, nothing has changed, and [`problem`](Self::problem) says why.
    pub fn place(self, moved: &[Moved], to: Place<'_>) -> bool {
        self.leave();
        self.follow_plan(self.plan(moved, to))
    }

    /// Whether [`place`](Self::place) would put records there, for what people drag over a place.
    #[must_use]
    pub fn can_place(self, moved: &[Moved], to: Place<'_>) -> bool {
        self.plan(moved, to).is_ok()
    }

    /// Puts the selected records in front of the one before them, see [`Collection::step`]. One undo takes it back.
    pub fn raise(self) -> Outcome {
        self.step_by_hand(true)
    }

    /// Puts the selected records behind the one after them, see [`Collection::step`]. One undo takes it back.
    pub fn lower(self) -> Outcome {
        self.step_by_hand(false)
    }

    /// Whether records would move if people put them in front of the one before them, or if not `up`, behind the one
    /// after them, for a menu that offers that. See [`raise`](Self::raise) and [`lower`](Self::lower).
    #[must_use]
    pub fn can_step(self, moved: &[Moved], up: bool) -> bool {
        self.allowed(|collection, view| collection.step(view, moved, up)).is_ok_and(|changes| !changes.is_empty())
    }

    fn step_by_hand(self, up: bool) -> Outcome {
        if self.look(|view| view.is_ordered_by_hand()) != Some(true) {
            return Outcome::Ignored;
        }
        self.shift(|collection, view, moved| collection.step(view, moved, up))
    }

    /// Puts the selected records below the one in front of them, see [`Collection::indent`]. One undo takes it back.
    pub fn indent(self) -> Outcome {
        if self.is_nested() { self.shift(Collection::indent) } else { Outcome::Ignored }
    }

    /// Puts the selected records beside the one they are below, see [`Collection::outdent`]. One undo takes it back.
    pub fn outdent(self) -> Outcome {
        if self.is_nested() { self.shift(Collection::outdent) } else { Outcome::Ignored }
    }

    fn is_nested(self) -> bool {
        self.look(|view| view.spec().nest.is_some()) == Some(true)
    }

    fn shift(
        self,
        shift: impl FnOnce(&Collection, ViewId, &[Moved]) -> Result<Changes, PlaceError>,
    ) -> Outcome {
        self.leave();
        let moved = self.selected_records();
        if moved.is_empty() {
            return Outcome::Ignored;
        }
        self.follow_plan(self.allowed(|collection, view| shift(collection, view, &moved)));
        Outcome::Done
    }

    /// What to write so that records are in another place. They can have got other ids since people picked them up.
    fn plan(self, moved: &[Moved], to: Place<'_>) -> Result<Changes, Problem> {
        let known = |id: &EntityId| self.collection().known_as(id);
        let moved = moved.iter().map(|moved| Moved { record: known(&moved.record), from: moved.from.clone() });
        let moved: Vec<Moved> = moved.collect();
        let (below, before) = (to.below.map(known), to.before.map(known));
        let to = Place { group: to.group, below: below.as_ref(), before: before.as_ref() };
        self.allowed(|collection, view| collection.place(view, &moved, to))
    }

    /// The changes, if all of them are allowed. Half of a move would put the records where nobody wants them.
    fn allowed(
        self,
        plan: impl FnOnce(&Collection, ViewId) -> Result<Changes, PlaceError>,
    ) -> Result<Changes, Problem> {
        let changes = self.view.work_out(plan)?;
        if changes.iter().flat_map(|(_, patch)| patch.keys()).all(|field| self.can_change(field)) {
            Ok(changes)
        } else {
            Err(Problem::Refused(changes.len()))
        }
    }

    /// Moves records, and keeps them on the screen and selected.
    fn follow_plan(self, plan: Result<Changes, Problem>) -> bool {
        let changes = match plan {
            Ok(changes) => changes,
            Err(problem) => {
                self.report(Some(problem));
                return false;
            }
        };
        if let Some(nest) = self.look(|view| view.spec().nest.clone()).flatten() {
            let above = changes.iter().filter_map(|(_, patch)| match patch.get(&nest) {
                Some(FieldOp::Set(EntityValue::Ref(above))) => Some(above.clone()),
                _ => None,
            });
            // First, so that the records can be seen all the time and stay selected.
            self.set_records_open(&above.collect::<Vec<_>>(), true);
        }
        let is_written = self.write(|_, _| Edit { changes, refused: 0 });
        self.go(Reveal::Cursor, |_, _| ());
        is_written
    }
}
