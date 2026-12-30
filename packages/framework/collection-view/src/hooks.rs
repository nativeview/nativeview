//! [`use_collection`] and the views that components read.

use std::fmt;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_collection::{
    Changes, Collection, Edit, Environment, Moved, Place, PlaceError, Schema, ViewError, ViewId, ViewRef, ViewSpec,
};
use nativeview_query::{
    EntityId, EntityStore, FieldMap, MutationKind, OutboxError, RecordMutation, Shared, TableWatch,
};
use nativeview_reactive::{
    ReactiveError, StoredValue, Trigger, create_effect, current_scope_id, current_surface_waker, notify_triggers, on_cleanup,
    register_drain_hook, untrack,
};

/// Whoever reads a record listens to one of so many triggers. Two records can share one: a reader then runs once more
/// than it has to, and nobody has to keep a list of who reads what.
const RECORD_TRIGGERS: usize = 64;

/// A collection that follows a table of a store.
///
/// It is `Copy`, and can be handed to every component below the one that made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseCollection {
    state: StoredValue<State>,
    later: StoredValue<Vec<Change>>,
}

/// Something to do with the collection. It returns who has to know.
type Change = Box<dyn FnOnce(&mut State) -> Vec<Trigger>>;

struct State {
    collection: Collection,
    watch: TableWatch,
    /// Something in the store has changed.
    is_behind: Shared<AtomicBool>,
    revision: u64,
    /// Runs those who read the collection as a whole.
    any: Trigger,
    /// Runs those who read who is looking, when and where.
    environment: Trigger,
    records: [Trigger; RECORD_TRIGGERS],
    views: Vec<OpenView>,
}

struct OpenView {
    id: ViewId,
    trigger: Trigger,
    /// What its readers have seen.
    revision: u64,
}

impl State {
    /// Takes in what changed in the store. Returns who has to know.
    fn catch_up(&mut self) -> Vec<Trigger> {
        // First of all: what changes from here on is a reason to look again.
        self.is_behind.store(false, Ordering::Release);
        let mut told = Vec::new();
        let (watch, records) = (&self.watch, &self.records);
        self.collection.rename(|id| named(watch, id));
        self.collection.update(|put| {
            watch.visit_changes(&mut |id, fields| {
                put(id, fields);
                let trigger = records[slot_of(id)];
                if !told.contains(&trigger) {
                    told.push(trigger);
                }
            });
        });
        if !told.is_empty() {
            self.revision += 1;
            told.push(self.any);
        }
        self.views_told(&mut told);
        told
    }

    fn views_told(&mut self, told: &mut Vec<Trigger>) {
        for view in &mut self.views {
            let revision = self.collection.view(view.id).map_or(view.revision, |shown| shown.revision());
            if std::mem::replace(&mut view.revision, revision) != revision {
                told.push(view.trigger);
            }
        }
    }
}

/// The id a record has now, if it is another one. It gets one once the server knows it.
fn named(watch: &TableWatch, record: &EntityId) -> Option<EntityId> {
    record.is_temp().then(|| watch.store().resolve_id(record)).filter(|id| id != record)
}

fn slot_of(record: &EntityId) -> usize {
    let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(record);
    (hash % RECORD_TRIGGERS as u64) as usize
}

/// A collection of the records in the table that `schema` names, for the current component and those below it.
///
/// `environment` runs again when something reactive in it changes, for example the language of the app.
#[must_use]
pub fn use_collection(
    store: &EntityStore,
    schema: Schema,
    environment: impl Fn() -> Environment + 'static,
) -> UseCollection {
    let table = schema.table().to_owned();
    let is_behind = Shared::new(AtomicBool::new(false));
    let state = StoredValue::new(State {
        collection: Collection::new(schema, untrack(&environment)),
        watch: store.watch_table(&*table),
        is_behind: Shared::clone(&is_behind),
        revision: 0,
        any: Trigger::new(),
        environment: Trigger::new(),
        records: std::array::from_fn(|_| Trigger::new()),
        views: Vec::new(),
    });
    let collection = UseCollection { state, later: StoredValue::new(Vec::new()) };

    // Changes can come from any thread. The surface takes them in before its next frame.
    let (told, waker) = (Shared::clone(&is_behind), current_surface_waker());
    let subscription = store.subscribe_table(table, Some(Shared::new(move |_: &str| {
        told.store(true, Ordering::Release);
        waker.wake();
    })));
    register_drain_hook(current_scope_id(), move || {
        if is_behind.load(Ordering::Acquire) {
            collection.change(State::catch_up);
        }
    });
    // After subscribing, so that nothing gets lost in between.
    collection.change(State::catch_up);
    let store = store.clone();
    on_cleanup(move || {
        let _was_there = store.unsubscribe_table(subscription);
    });

    // Runs for the first time in the next flush, to find out what it depends on.
    create_effect(move || {
        let environment = environment();
        untrack(|| collection.set_environment(environment));
    });
    collection
}

impl UseCollection {
    /// Changes the collection and tells those who have to know. While somebody reads it, that has to wait until they
    /// have finished.
    fn change(self, change: impl FnOnce(&mut State) -> Vec<Trigger> + 'static) {
        let mut change = Some(change);
        let told = self.state.try_write(|state| change.take().map(|change| change(state)).unwrap_or_default());
        match (told, change) {
            (Ok(told), _) => notify_triggers(&told),
            (Err(ReactiveError::BorrowConflict), Some(change)) => {
                self.later.with_mut(|later| later.push(Box::new(change)));
            }
            // The component of the collection is gone.
            _ => {}
        }
    }

    /// Reads the state, and then does what had to wait for that.
    fn look<R>(self, read: impl FnOnce(&State) -> R) -> R {
        let result = self.state.with(read);
        let later = self.later.try_write(std::mem::take).unwrap_or_default();
        later.into_iter().for_each(|change| self.change(change));
        result
    }

    fn set_environment(self, environment: Environment) {
        self.change(move |state| {
            let mut told = Vec::new();
            if *state.collection.environment() != environment {
                state.collection.set_environment(environment);
                told.extend([state.any, state.environment]);
                state.views_told(&mut told);
            }
            told
        });
    }

    /// Reads the collection. The caller runs again when any record changes.
    pub fn with<R>(self, read: impl FnOnce(&Collection) -> R) -> R {
        self.look(|state| {
            state.any.track();
            read(&state.collection)
        })
    }

    /// Reads who is looking, when and where. The caller runs again when that changes, and not when a record does.
    pub fn environment<R>(self, read: impl FnOnce(&Environment) -> R) -> R {
        self.look(|state| {
            state.environment.track();
            read(state.collection.environment())
        })
    }

    /// Reads the fields of a record, or none if it is not there. The caller runs again when the record changes.
    ///
    /// The store is locked meanwhile: `read` must not use it.
    pub fn with_record<R>(self, record: &EntityId, read: impl FnOnce(Option<&FieldMap>) -> R) -> R {
        self.look(|state| {
            let named = named(&state.watch, record);
            let record = named.as_ref().unwrap_or(record);
            state.records[slot_of(record)].track();
            state.watch.with_record(record, read)
        })
    }

    /// Reads the collection and the records without running again.
    pub(crate) fn examine<R>(self, read: impl FnOnce(&Collection, &TableWatch) -> R) -> R {
        self.look(|state| read(&state.collection, &state.watch))
    }

    /// The id a record has now, if it is another one.
    pub(crate) fn named(self, record: &EntityId) -> Option<EntityId> {
        self.look(|state| named(&state.watch, record))
    }

    /// The id a record has now. A new one gets another once the server knows it.
    #[must_use]
    pub fn known_as(self, record: &EntityId) -> EntityId {
        self.named(record).unwrap_or_else(|| record.clone())
    }

    /// A number that is different after every change of a record.
    pub(crate) fn revision(self) -> u64 {
        self.look(|state| state.revision)
    }

    /// Changes fields of records. One undo takes all of it back.
    ///
    /// Views show it as soon as this returns, or if it is called while one of them is read, as soon as that is over.
    ///
    /// # Errors
    ///
    /// If the changes do not fit into the outbox. Nothing is changed then.
    pub fn write(self, changes: Changes) -> Result<(), OutboxError> {
        self.step(changes.into_iter().map(|(record, patch)| (record, MutationKind::Patch { patch })))
    }

    /// Works out how to change some cells, and changes them. One undo takes all of it back. Returns how many cells were
    /// left alone, because they cannot hold what was meant for them.
    ///
    /// # Errors
    ///
    /// If the changes do not fit into the outbox. Nothing is changed then.
    pub fn edit(self, edit: impl FnOnce(&Collection, &TableWatch) -> Edit) -> Result<usize, OutboxError> {
        let Edit { changes, refused } = self.examine(edit);
        self.write(changes)?;
        Ok(refused)
    }

    /// Adds records, and returns the ids they have until the server gives them others. One undo takes all of them
    /// back.
    ///
    /// # Errors
    ///
    /// If they do not fit into the outbox. None is added then.
    pub fn insert(self, records: impl IntoIterator<Item = FieldMap>) -> Result<Vec<EntityId>, OutboxError> {
        let store = self.store();
        let new: Vec<_> = records
            .into_iter()
            .map(|fields| (store.new_temp_id(), MutationKind::Insert { fields }))
            .collect();
        let ids = new.iter().map(|(id, _)| id.clone()).collect();
        self.step(new)?;
        Ok(ids)
    }

    /// Deletes records. One undo brings all of them back.
    ///
    /// # Errors
    ///
    /// If the changes do not fit into the outbox. Nothing is deleted then.
    pub fn delete(self, records: impl IntoIterator<Item = EntityId>) -> Result<(), OutboxError> {
        self.step(records.into_iter().map(|record| (record, MutationKind::Delete)))
    }

    /// Does any number of things to the records. One undo takes all of them back.
    ///
    /// # Errors
    ///
    /// If the changes do not fit into the outbox. Nothing is changed then.
    pub fn step(self, changes: impl IntoIterator<Item = (EntityId, MutationKind)>) -> Result<(), OutboxError> {
        let (store, table) = self.look(|state| (state.watch.store().clone(), state.watch.table().to_owned()));
        let changes = changes.into_iter().map(|(record, kind)| RecordMutation::new(table.clone(), record, kind));
        store.enqueue_outbox_step(changes)?;
        self.change(State::catch_up);
        Ok(())
    }

    /// Takes back the last step of the store, and says whether there was one.
    ///
    /// # Errors
    ///
    /// If what takes it back does not fit into the outbox.
    pub fn undo(self) -> Result<bool, OutboxError> {
        self.history(EntityStore::undo)
    }

    /// Does the step again that was taken back last, and says whether there was one.
    ///
    /// # Errors
    ///
    /// If the step does not fit into the outbox.
    pub fn redo(self) -> Result<bool, OutboxError> {
        self.history(EntityStore::redo)
    }

    fn history<T>(self, go: impl FnOnce(&EntityStore) -> Result<Vec<T>, OutboxError>) -> Result<bool, OutboxError> {
        let is_done = !go(&self.store())?.is_empty();
        self.change(State::catch_up);
        Ok(is_done)
    }

    /// The store of the records.
    #[must_use]
    pub fn store(self) -> EntityStore {
        self.look(|state| state.watch.store().clone())
    }

    /// Opens a view for the current component. It closes with it.
    ///
    /// `spec` runs again when something reactive in it changes. A view that cannot be opened, for example while a
    /// filter is half typed, leaves the one before it: see [`UseView::error`].
    pub fn use_view(self, spec: impl Fn() -> ViewSpec + 'static) -> UseView {
        let view = UseView {
            collection: self,
            state: StoredValue::new(Shown {
                id: None,
                spec: None,
                error: None,
                changed: Trigger::new(),
                failed: Trigger::new(),
            }),
        };
        view.show(untrack(&spec));
        create_effect(move || {
            let spec = spec();
            untrack(|| view.show(spec));
        });
        on_cleanup(move || view.close());
        view
    }
}

/// A view of a [`UseCollection`] that components read. It is `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseView {
    collection: UseCollection,
    state: StoredValue<Shown>,
}

struct Shown {
    id: Option<ViewId>,
    /// What was asked for last, whether it could be shown or not.
    spec: Option<ViewSpec>,
    error: Option<ViewError>,
    /// Runs those who read the view.
    changed: Trigger,
    /// Runs those who read the error.
    failed: Trigger,
}

impl UseView {
    fn show(self, spec: ViewSpec) {
        if self.state.try_with(|shown| shown.spec.as_ref() != Some(&spec)) == Ok(true) {
            self.collection.change(move |state| self.open(state, spec));
        }
    }

    fn open(self, state: &mut State, spec: ViewSpec) -> Vec<Trigger> {
        // The component can be gone since it asked for this.
        let Ok((before, trigger)) = self.state.try_with(|shown| (shown.id, shown.changed)) else {
            return Vec::new();
        };
        // The view reads values from the store, and has to find there what the other views have been told.
        let mut told = state.catch_up();
        // The component can still have the id that a record had when it was new.
        let mut asked = spec.clone();
        asked.rename(&|id| named(&state.watch, id));
        let opened = match before {
            // Hiding or resizing a column is no reason to read all records again.
            Some(before) if state.collection.arrange(before, &asked) => Ok(before),
            _ => state.collection.open(asked, &state.watch),
        };
        if let Ok(id) = opened {
            if before != Some(id) {
                // Closed after the new one is open, so that what both need is not read again.
                if let Some(before) = before {
                    state.close(before);
                }
                let revision = state.collection.view(id).map_or(0, |view| view.revision());
                state.views.push(OpenView { id, trigger, revision });
            }
            told.push(trigger);
        }
        self.state.with_mut(|shown| {
            shown.spec = Some(spec);
            shown.id = opened.as_ref().ok().copied().or(shown.id);
            let error = opened.err();
            if shown.error != error {
                shown.error = error;
                told.push(shown.failed);
            }
        });
        told
    }

    fn close(self) {
        if let Ok(Some(id)) = self.state.try_with(|shown| shown.id) {
            self.collection.change(move |state| {
                state.close(id);
                Vec::new()
            });
        }
    }

    /// The collection the view belongs to.
    #[must_use]
    pub const fn collection(self) -> UseCollection {
        self.collection
    }

    /// Reads what the view shows. The caller runs again when that changes.
    ///
    /// `None` if no view could be opened yet, see [`error`](Self::error).
    pub fn read<R>(self, read: impl FnOnce(ViewRef<'_>) -> R) -> Option<R> {
        let id = self.state.with(|shown| {
            shown.changed.track();
            shown.id
        })?;
        self.collection.look(|state| state.collection.view(id).map(read))
    }

    /// Something that is different whenever [`read`](Self::read) shows something else.
    pub(crate) fn version(self) -> Option<(ViewId, u64)> {
        let id = self.state.with(|shown| shown.id)?;
        self.collection.look(|state| Some((id, state.collection.view(id)?.revision())))
    }

    /// Why the view that was asked for last is not shown. The caller runs again when that changes.
    #[must_use]
    pub fn error(self) -> Option<ViewError> {
        self.state.with(|shown| {
            shown.failed.track();
            shown.error.clone()
        })
    }

    /// Puts records in another place of the view, see [`Collection::place`]. One undo takes it back.
    ///
    /// # Errors
    ///
    /// If no record can be in that place, or the changes do not fit into the outbox.
    pub fn place(self, moved: &[Moved], to: Place<'_>) -> Result<(), PlaceOrWriteError> {
        let changes = self.work_out(|collection, view| collection.place(view, moved, to))?;
        Ok(self.collection.write(changes)?)
    }

    /// What `count` new records need to be in a place of the view, and what else to write, see
    /// [`Collection::fields_at`].
    ///
    /// # Errors
    ///
    /// If no record can be in that place.
    pub fn fields_at(self, to: Place<'_>, count: usize) -> Result<(Vec<FieldMap>, Changes), PlaceError> {
        self.work_out(|collection, view| collection.fields_at(view, to, count))
    }

    /// Records and all that is below them, see [`Collection::with_below`]: what goes with them if they are deleted.
    #[must_use]
    pub fn with_below(self, records: &[EntityId]) -> Vec<EntityId> {
        self.work_out(|collection, view| Ok(collection.with_below(view, records))).unwrap_or_default()
    }

    pub(crate) fn work_out<R>(
        self,
        f: impl FnOnce(&Collection, ViewId) -> Result<R, PlaceError>,
    ) -> Result<R, PlaceError> {
        let id = self.state.with(|shown| shown.id).ok_or(PlaceError::NoView)?;
        self.collection.look(|state| f(&state.collection, id))
    }
}

impl State {
    fn close(&mut self, view: ViewId) {
        self.collection.close(view);
        self.views.retain(|open| open.id != view);
    }
}

/// Why records were not put in another place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceOrWriteError {
    /// No record can be there.
    Place(PlaceError),
    /// The changes do not fit into the outbox.
    Write(OutboxError),
}

impl fmt::Display for PlaceOrWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Place(error) => error.fmt(f),
            Self::Write(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for PlaceOrWriteError {}

impl From<PlaceError> for PlaceOrWriteError {
    fn from(error: PlaceError) -> Self {
        Self::Place(error)
    }
}

impl From<OutboxError> for PlaceOrWriteError {
    fn from(error: OutboxError) -> Self {
        Self::Write(error)
    }
}
