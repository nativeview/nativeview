//! The records of a table and the views that are open on them: [`Collection`].

use std::collections::{BTreeMap, HashMap};

use nativeview_query::{EntityId, EntityValue, FieldMap, TableWatch};

use crate::column::{Cell, Columns};
use crate::environment::Environment;
use crate::formula::{Compiler, Uses};
use crate::live::tree::Rows;
use crate::live::{LiveView, ViewError};
use crate::read::ViewRef;
use crate::schema::Schema;
use crate::view::ViewSpec;

/// Where a collection finds what its records hold: it only keeps the fields that open views need.
pub trait Records {
    /// Calls `visit` with every record.
    fn visit(&self, visit: &mut dyn FnMut(&EntityId, &FieldMap));

    /// What a field of a record holds, if the record is there and has the field.
    fn value(&self, record: &EntityId, field: &str) -> Option<EntityValue>;
}

impl Records for BTreeMap<EntityId, FieldMap> {
    fn visit(&self, visit: &mut dyn FnMut(&EntityId, &FieldMap)) {
        self.iter().for_each(|(id, fields)| visit(id, fields));
    }

    fn value(&self, record: &EntityId, field: &str) -> Option<EntityValue> {
        self.get(record)?.get(field).cloned()
    }
}

impl Records for TableWatch {
    fn visit(&self, visit: &mut dyn FnMut(&EntityId, &FieldMap)) {
        Self::visit(self, visit);
    }

    fn value(&self, record: &EntityId, field: &str) -> Option<EntityValue> {
        self.with_record(record, |fields| fields?.get(field).cloned())
    }
}

/// A view that is open on a [`Collection`].
///
/// It stays gone after [`Collection::close`]. No other view gets its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(u32);

/// The records of one table, and any number of views on them that stay up to date.
///
/// The collection does not keep the records. It holds the values that open views filter, sort, group or add up by,
/// and is told what changed. Every change costs as much as it changes, however many records there are.
///
/// ```rust
/// use std::collections::BTreeMap;
/// use nativeview_collection::*;
/// use nativeview_query::{EntityId, EntityValue, FieldMap};
///
/// let schema = Schema::new("deals", vec![
///     Field::new("stage", FieldType::choice(["lead", "won"])),
///     Field::new("amount", FieldType::Number),
/// ])?;
/// let deal = |stage: &str, amount: f64| FieldMap::from([
///     ("stage".to_owned(), EntityValue::Text(stage.to_owned())),
///     ("amount".to_owned(), EntityValue::Float(amount)),
/// ]);
/// let mut deals = BTreeMap::from([
///     (EntityId::from("a"), deal("lead", 900.0)),
///     (EntityId::from("b"), deal("lead", 5_000.0)),
/// ]);
///
/// let mut collection = Collection::new(schema, Environment::default());
/// collection.apply(deals.iter().map(|(id, fields)| (id, Some(fields))));
/// let board = collection.open(ViewSpec {
///     groups: vec![Group::new("stage")],
///     totals: vec![Total::of(Aggregate::Sum, "amount")],
///     ..ViewSpec::default()
/// }, &deals)?;
///
/// // `b` is won.
/// let b = EntityId::from("b");
/// deals.insert(b.clone(), deal("won", 5_000.0));
/// collection.apply([(&b, deals.get(&b))]);
///
/// let board = collection.view(board).unwrap();
/// let won = board.root().group(&EntityValue::Text("won".into())).unwrap();
/// assert_eq!(won.records().collect::<Vec<_>>(), [&b]);
/// assert_eq!(won.total(0), Some(5_000.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Collection {
    pub(crate) schema: Schema,
    pub(crate) environment: Environment,
    pub(crate) columns: Columns,
    /// The record in each row, or none if the row is free.
    pub(crate) ids: Vec<Option<EntityId>>,
    pub(crate) rows: HashMap<EntityId, u32>,
    free: Vec<u32>,
    pub(crate) views: BTreeMap<ViewId, LiveView>,
    next_view: ViewId,
    /// Kept between batches, so that they need no memory of their own.
    batch: Batch,
}

/// Changes on their way into the columns.
#[derive(Debug, Default)]
struct Batch {
    changes: Vec<Change>,
    /// New values, those of one change next to each other.
    cells: Vec<(u32, u32, Cell)>,
    /// A bit per field and change, set if the value is new.
    fields: Vec<u64>,
    /// For every row, one more than the place of its last change.
    last: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
struct Change {
    row: u32,
    was_there: bool,
    is_there: bool,
    /// Something later in the batch is about the same record.
    outdated: bool,
}

impl Batch {
    fn is_current(&self, change: u32) -> bool {
        !self.changes[change as usize].outdated
    }

    /// Changes that a view has to take out (`comes` is false) or put in, with the bits of their fields.
    fn relevant(&self, words: usize, comes: bool) -> impl Iterator<Item = (u32, bool, &[u64])> {
        self.changes.iter().zip(self.fields.chunks_exact(words)).filter_map(move |(change, fields)| {
            let involved = if comes { change.is_there } else { change.was_there };
            let everywhere = change.was_there != change.is_there;
            (involved && !change.outdated).then_some((change.row, everywhere, fields))
        })
    }
}

impl Collection {
    /// A collection without records.
    #[must_use]
    pub fn new(schema: Schema, environment: Environment) -> Self {
        Self {
            columns: Columns::new(&schema),
            schema,
            environment,
            ids: Vec::new(),
            rows: HashMap::new(),
            free: Vec::new(),
            views: BTreeMap::new(),
            next_view: ViewId(0),
            batch: Batch::default(),
        }
    }

    /// What the records hold.
    #[must_use]
    pub const fn schema(&self) -> &Schema {
        &self.schema
    }

    /// Who is looking, when and where.
    #[must_use]
    pub const fn environment(&self) -> &Environment {
        &self.environment
    }

    /// How many records there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Whether this record is there.
    #[must_use]
    pub fn contains(&self, id: &EntityId) -> bool {
        self.rows.contains_key(id)
    }

    /// Opens a view. `records` is asked for the values of fields that no open view uses yet.
    ///
    /// They have to be the records that were last given to [`apply`](Self::apply). If the store is ahead, the view
    /// mixes old and new values until the changes are applied too.
    ///
    /// # Errors
    ///
    /// If the view names a field that is not there, or asks something of a field that its kind has not.
    pub fn open(&mut self, spec: ViewSpec, records: &impl Records) -> Result<ViewId, ViewError> {
        let view = self.compile(spec);
        let mut view = match view {
            Ok(view) => view,
            Err(error) => {
                self.columns.drop_unused();
                return Err(error);
            }
        };
        self.fill_new_columns(&view.uses.fields, records);
        self.columns.acquire(&view.uses.fields);
        self.fill(&mut view);
        let id = self.next_view;
        self.next_view = ViewId(id.0 + 1);
        self.views.insert(id, view);
        Ok(id)
    }

    /// Closes a view, and forgets the values only it needed.
    pub fn close(&mut self, view: ViewId) {
        if let Some(view) = self.views.remove(&view) {
            self.columns.release(&view.uses.fields);
        }
    }

    /// What an open view shows.
    #[must_use]
    pub fn view(&self, view: ViewId) -> Option<ViewRef<'_>> {
        self.views.get(&view).map(|view| ViewRef::new(self, view))
    }

    /// Takes in what changed: the fields a record has now, or `None` if it is gone.
    ///
    /// If a record occurs more than once, the last one counts. Views show all changes at once.
    pub fn apply<'a>(
        &mut self,
        changes: impl IntoIterator<Item = (&'a EntityId, Option<&'a FieldMap>)>,
    ) {
        self.update(|change| changes.into_iter().for_each(|(id, fields)| change(id, fields)));
    }

    /// Like [`apply`](Self::apply), for a source that shows its records one by one: `tell` calls what it is given for
    /// each of them.
    ///
    /// ```rust
    /// use nativeview_collection::{Collection, Environment, Schema};
    /// use nativeview_query::{EntityStore, ManualClock, Shared};
    ///
    /// let store = EntityStore::with_clock(Shared::new(ManualClock::new(0)));
    /// let mut deals = Collection::new(Schema::new("deals", Vec::new())?, Environment::default());
    /// let watch = store.watch_table("deals");
    /// // Whenever the table changes:
    /// deals.update(|change| watch.visit_changes(change));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn update(&mut self, tell: impl FnOnce(&mut dyn FnMut(&EntityId, Option<&FieldMap>))) {
        let words = self.schema.fields().len().div_ceil(64).max(1);
        let mut batch = std::mem::take(&mut self.batch);
        tell(&mut |id, fields| self.stage(&mut batch, words, id, fields));

        let mut views = std::mem::take(&mut self.views);
        let rows = self.rows();
        for view in views.values_mut() {
            for (row, everywhere, fields) in batch.relevant(words, false) {
                if everywhere || view.uses_any(fields) {
                    view.note(rows, row, false);
                }
            }
        }
        let mut cells = std::mem::take(&mut batch.cells);
        for (change, field, cell) in cells.drain(..) {
            if batch.is_current(change) {
                let row = batch.changes[change as usize].row as usize;
                let kind = &self.schema.fields()[field as usize].kind;
                self.columns.require(field as usize, kind, self.ids.len()).set(row, cell);
            }
        }
        batch.cells = cells;
        let rows = self.rows();
        for view in views.values_mut() {
            for (row, everywhere, fields) in batch.relevant(words, true) {
                if everywhere || view.uses_any(fields) {
                    view.note(rows, row, true);
                }
            }
            view.settle(rows);
        }
        self.views = views;

        for change in batch.changes.drain(..) {
            batch.last[change.row as usize] = 0;
            if !change.outdated && !change.is_there {
                if let Some(id) = self.ids[change.row as usize].take() {
                    self.rows.remove(&id);
                }
                self.free.push(change.row);
            }
        }
        batch.fields.clear();
        self.batch = batch;
    }

    /// Shows all views for another time, place or person.
    ///
    /// Only views that depend on what is different are computed again: one that asks for today does so once a day.
    pub fn set_environment(&mut self, environment: Environment) {
        let old = std::mem::replace(&mut self.environment, environment);
        let new = &self.environment;
        let is_affected = |uses: &Uses| {
            uses.now && old.now_ms != new.now_ms
                || uses.today && old.today() != new.today()
                || uses.me && old.me != new.me
                || uses.time_zone && old.time_zone != new.time_zone
                || uses.week_start && old.week_start != new.week_start
                || uses.locale && old.locale != new.locale
        };
        let affected = self.views.iter().filter(|(_, view)| is_affected(&view.uses));
        let affected: Vec<ViewId> = affected.map(|(id, _)| *id).collect();
        for id in affected {
            // The view opened before, and the schema is the same, so it opens again.
            let Some(Ok(mut view)) = self
                .views
                .get(&id)
                .map(|view| view.spec.clone())
                .map(|spec| self.compile(spec))
            else {
                continue;
            };
            view.revision = self.views[&id].revision;
            self.fill(&mut view);
            self.views.insert(id, view);
        }
    }

    pub(crate) fn rows(&self) -> Rows<'_> {
        Rows {
            columns: &self.columns,
            environment: &self.environment,
            ids: &self.ids,
        }
    }

    fn compile(&mut self, spec: ViewSpec) -> Result<LiveView, ViewError> {
        LiveView::compile(
            spec,
            Compiler {
                schema: &self.schema,
                columns: &mut self.columns,
                environment: &self.environment,
                rows: self.ids.len(),
                uses: Uses::default(),
            },
        )
    }

    fn fill_new_columns(&mut self, fields: &[usize], records: &impl Records) {
        let new: Vec<usize> = fields.iter().copied().filter(|field| self.columns.is_new(*field)).collect();
        if new.is_empty() {
            return;
        }
        records.visit(&mut |id, values| {
            let Some(row) = self.rows.get(id).map(|row| *row as usize) else {
                return;
            };
            for field in &new {
                let described = &self.schema.fields()[*field];
                let column = self.columns.require(*field, &described.kind, self.ids.len());
                if let Some(cell) = column.change(&described.kind, row, values.get(&described.id)) {
                    column.set(row, cell);
                }
            }
        });
    }

    fn fill(&self, view: &mut LiveView) {
        let rows = self.rows();
        for (row, id) in self.ids.iter().enumerate() {
            if id.is_some() {
                view.note(rows, row as u32, true);
            }
        }
        view.settle(rows);
        view.revision += 1;
    }

    fn add_row(&mut self, id: &EntityId) -> u32 {
        // What was in a free row was cleared when its record went.
        let row = self.free.pop().unwrap_or_else(|| {
            self.ids.push(None);
            for (field, column) in self.columns.iter_mut() {
                column.push_empty(&self.schema.fields()[field].kind);
            }
            self.ids.len() as u32 - 1
        });
        self.ids[row as usize] = Some(id.clone());
        self.rows.insert(id.clone(), row);
        row
    }

    /// Reads one change against what the columns hold, without changing them yet.
    fn stage(&mut self, batch: &mut Batch, words: usize, id: &EntityId, fields: Option<&FieldMap>) {
        let (row, is_new) = match (self.rows.get(id), fields) {
            (Some(row), _) => (*row, false),
            (None, None) => return,
            (None, Some(_)) => (self.add_row(id), true),
        };
        if batch.last.len() < self.ids.len() {
            batch.last.resize(self.ids.len(), 0);
        }
        let change = batch.changes.len() as u32;
        let earlier = std::mem::replace(&mut batch.last[row as usize], change + 1);
        let was_there = match earlier.checked_sub(1) {
            Some(earlier) => {
                let earlier = &mut batch.changes[earlier as usize];
                earlier.outdated = true;
                earlier.was_there
            }
            None => !is_new,
        };
        batch.changes.push(Change {
            row,
            was_there,
            is_there: fields.is_some(),
            outdated: false,
        });
        let bits = batch.fields.len();
        batch.fields.resize(bits + words, 0);
        for (field, column) in self.columns.iter_mut() {
            let described = &self.schema.fields()[field];
            let value = fields.and_then(|fields| fields.get(&described.id));
            if let Some(cell) = column.change(&described.kind, row as usize, value) {
                batch.fields[bits + field / 64] |= 1 << (field % 64);
                batch.cells.push((change, field as u32, cell));
            }
        }
    }
}
