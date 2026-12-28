//! [`use_collection`] and the views that components read.

use std::fmt;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_collection::{
    Changes, Collection, Environment, Moved, PlaceError, Schema, ViewError, ViewId, ViewRef, ViewSpec,
};
use nativeview_query::{
    EntityId, EntityStore, FieldMap, MutationKind, OutboxError, RecordMutation, Shared, TableWatch,
};
use nativeview_reactive::{
    StoredValue, Trigger, create_effect, current_scope_id, current_surface_waker, notify_triggers, on_cleanup,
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
}

struct State {
    collection: Collection,
    watch: TableWatch,
    /// Runs those who read the collection as a whole.
    any: Trigger,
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
        let mut told = Vec::new();
        let (watch, records) = (&self.watch, &self.records);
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
    let watch = store.watch_table(schema.table());
    let state = StoredValue::new(State {
        collection: Collection::new(schema, untrack(&environment)),
        any: Trigger::new(),
        records: std::array::from_fn(|_| Trigger::new()),
        views: Vec::new(),
        watch,
    });
    let collection = UseCollection { state };
    collection.catch_up();

    // Changes can come from any thread. The surface takes them in before its next frame.
    let is_behind = Shared::new(AtomicBool::new(false));
    let (told, waker) = (Shared::clone(&is_behind), current_surface_waker());
    let table = state.with(|state| state.watch.table().to_owned());
    let subscription = store.subscribe_table(table, Some(Shared::new(move |_: &str| {
        told.store(true, Ordering::Release);
        waker.wake();
    })));
    register_drain_hook(current_scope_id(), move || {
        if is_behind.swap(false, Ordering::AcqRel) {
            collection.catch_up();
        }
    });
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
    fn catch_up(self) {
        if let Ok(told) = self.state.try_write(State::catch_up) {
            notify_triggers(&told);
        }
    }

    fn set_environment(self, environment: Environment) {
        let told = self.state.try_write(|state| {
            let mut told = Vec::new();
            if *state.collection.environment() != environment {
                state.collection.set_environment(environment);
                told.push(state.any);
                state.views_told(&mut told);
            }
            told
        });
        notify_triggers(&told.unwrap_or_default());
    }

    /// Reads the collection. The caller runs again when any record changes.
    pub fn with<R>(self, read: impl FnOnce(&Collection) -> R) -> R {
        self.state.with(|state| {
            state.any.track();
            read(&state.collection)
        })
    }

    /// Reads the fields of a record, or none if it is not there. The caller runs again when the record changes.
    ///
    /// The store is locked meanwhile: `read` must not use it.
    pub fn with_record<R>(self, record: &EntityId, read: impl FnOnce(Option<&FieldMap>) -> R) -> R {
        self.state.with(|state| {
            state.records[slot_of(record)].track();
            state.watch.with_record(record, read)
        })
    }

    /// Changes fields of records. One undo takes all of it back.
    ///
    /// Views show it as soon as this returns.
    ///
    /// # Errors
    ///
    /// If the changes do not fit into the outbox. Nothing is changed then.
    pub fn write(self, changes: Changes) -> Result<(), OutboxError> {
        self.step(changes.into_iter().map(|(record, patch)| (record, MutationKind::Patch { patch })))
    }

    /// Adds records, and returns the ids they have until the server gives them others. One undo takes all of them
    /// back.
    ///
    /// # Errors
    ///
    /// If they do not fit into the outbox. None is added then.
    pub fn insert(self, records: impl IntoIterator<Item = FieldMap>) -> Result<Vec<EntityId>, OutboxError> {
        let store = self.state.with(|state| state.watch.store().clone());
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
        let (store, table) = self.state.with(|state| (state.watch.store().clone(), state.watch.table().to_owned()));
        let changes = changes.into_iter().map(|(record, kind)| RecordMutation::new(table.clone(), record, kind));
        store.enqueue_outbox_step(changes)?;
        self.catch_up();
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
        let store = self.state.with(|state| state.watch.store().clone());
        let is_done = !go(&store)?.is_empty();
        self.catch_up();
        Ok(is_done)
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
        let (before, trigger, is_shown) =
            self.state.with(|shown| (shown.id, shown.changed, shown.spec.as_ref() == Some(&spec)));
        if is_shown {
            return;
        }
        let opened = self.collection.state.with_mut(|state| {
            let id = state.collection.open(spec.clone(), &state.watch)?;
            // Closed after the new one is open, so that what both need is not read again.
            if let Some(before) = before {
                state.close(before);
            }
            let revision = state.collection.view(id).map_or(0, |view| view.revision());
            state.views.push(OpenView { id, trigger, revision });
            Ok(id)
        });
        let told = self.state.with_mut(|shown| {
            shown.spec = Some(spec);
            let (error, opened) = match opened {
                Ok(id) => {
                    shown.id = Some(id);
                    (None, Some(shown.changed))
                }
                Err(error) => (Some(error), None),
            };
            let failed = (shown.error != error).then_some(shown.failed);
            shown.error = error;
            [opened, failed]
        });
        told.into_iter().flatten().for_each(Trigger::notify);
    }

    fn close(self) {
        // The collection can be gone already, if both belong to the same component.
        if let Ok(Some(id)) = self.state.try_with(|shown| shown.id) {
            let _gone = self.collection.state.try_write(|state| state.close(id));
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
        self.collection.state.with(|state| state.collection.view(id).map(read))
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
    pub fn place(
        self,
        moved: &[Moved],
        to: &[nativeview_query::EntityValue],
        before: Option<&EntityId>,
    ) -> Result<(), PlaceOrWriteError> {
        let id = self.state.with(|shown| shown.id).ok_or(PlaceError::NoView)?;
        let changes = self.collection.state.with(|state| state.collection.place(id, moved, to, before))?;
        Ok(self.collection.write(changes)?)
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
