//! [`TableWatch`]: the records of a table, and which of them changed since the last look.

use std::collections::BTreeSet;

use super::store::EntityStore;
use super::table::TableState;
use super::value::{EntityId, FieldMap};
use super::EntityCache;

/// What a watch has not looked at yet.
#[derive(Debug)]
enum News {
    /// It never looked.
    Everything,
    Records(BTreeSet<EntityId>),
}

#[derive(Debug)]
struct Watched {
    id: u64,
    table: String,
    news: News,
}

/// All watches on a cache.
#[derive(Debug, Default)]
pub(super) struct Watches {
    last_id: u64,
    open: Vec<Watched>,
}

impl Watches {
    fn open(&mut self, table: String) -> u64 {
        self.last_id += 1;
        self.open.push(Watched {
            id: self.last_id,
            table,
            news: News::Everything,
        });
        self.last_id
    }

    fn close(&mut self, id: u64) {
        self.open.retain(|watched| watched.id != id);
    }

    /// Whether someone watches `table`.
    pub(super) fn has(&self, table: &str) -> bool {
        self.open.iter().any(|watched| watched.table == table)
    }

    /// Notes that a record came, changed or went.
    pub(super) fn note(&mut self, table: &str, id: &EntityId) {
        for watched in &mut self.open {
            if watched.table == table
                && let News::Records(records) = &mut watched.news
                && !records.contains(id)
            {
                records.insert(id.clone());
            }
        }
    }
}

/// Calls `visit` with the fields of every record of a table, by id.
fn visit_records(table: Option<&TableState>, visit: &mut dyn FnMut(&EntityId, &FieldMap)) {
    for (id, cell) in table.into_iter().flat_map(|table| &table.records) {
        if let Some(row) = cell.effective(id) {
            visit(id, &row.fields);
        }
    }
}

impl EntityCache {
    fn visit_news(&mut self, watch: u64, visit: &mut dyn FnMut(&EntityId, Option<&FieldMap>)) {
        let Some(watched) = self.watches.open.iter_mut().find(|watched| watched.id == watch) else {
            return;
        };
        let table = self.tables.get(&watched.table);
        match std::mem::replace(&mut watched.news, News::Records(BTreeSet::new())) {
            News::Everything => visit_records(table, &mut |id, fields| visit(id, Some(fields))),
            News::Records(changed) => {
                for id in &changed {
                    let row = table.and_then(|table| table.records.get(id)?.effective(id));
                    visit(id, row.as_deref().map(|row| &row.fields));
                }
            }
        }
    }
}

/// The records of one table, for something that is kept up to date with them.
///
/// Every watch knows which records changed since it last [looked](Self::visit_changes), whatever others have seen.
/// To know when to look, [subscribe](EntityStore::subscribe_table) to the table.
///
/// While a watch is there, [`EntityStore::gc_unreferenced`] keeps the records of the table.
///
/// ```rust
/// use nativeview_query::{EntityStore, EntityValue, FieldMap, ManualClock, MutationKind, Shared};
///
/// let store = EntityStore::with_clock(Shared::new(ManualClock::new(0)));
/// let add = |id: &str, title: &str| {
///     let fields = FieldMap::from([("title".to_owned(), EntityValue::Text(title.to_owned()))]);
///     store.enqueue_outbox("tasks", id, MutationKind::Insert { fields })
/// };
/// add("a", "Call back")?;
///
/// let watch = store.watch_table("tasks");
/// let look = || {
///     let mut seen = Vec::new();
///     watch.visit_changes(&mut |id, fields| seen.push((id.as_str().to_owned(), fields.is_some())));
///     seen
/// };
/// assert_eq!(look(), [("a".to_owned(), true)]);
/// assert_eq!(look(), []);
///
/// add("b", "Send the offer")?;
/// store.enqueue_outbox("tasks", "a", MutationKind::Delete)?;
/// assert_eq!(look(), [("a".to_owned(), false), ("b".to_owned(), true)]);
/// # Ok::<(), nativeview_query::OutboxError>(())
/// ```
#[derive(Debug)]
pub struct TableWatch {
    store: EntityStore,
    table: String,
    id: u64,
}

impl EntityStore {
    /// Watches a table. All its records are new to a new watch.
    #[must_use]
    pub fn watch_table(&self, table: impl Into<String>) -> TableWatch {
        let table = table.into();
        TableWatch {
            store: self.clone(),
            id: self.inner.state.with(|s| s.cache.watches.open(table.clone())),
            table,
        }
    }
}

impl TableWatch {
    /// The store of the table.
    #[must_use]
    pub const fn store(&self) -> &EntityStore {
        &self.store
    }

    /// The name of the table.
    #[must_use]
    pub fn table(&self) -> &str {
        &self.table
    }

    /// Calls `visit` with every record that came, changed or went since the last call, and the fields it has now,
    /// or none if it is gone. The first call visits all records.
    ///
    /// A record that got its id from the server went under its `tmp:` id and came under the new one.
    ///
    /// The store is locked meanwhile: `visit` must not use it.
    pub fn visit_changes(&self, visit: &mut dyn FnMut(&EntityId, Option<&FieldMap>)) {
        self.store.inner.state.with(|s| s.cache.visit_news(self.id, visit));
    }

    /// Calls `visit` with every record there is, whether it changed or not.
    ///
    /// The store is locked meanwhile: `visit` must not use it.
    pub fn visit(&self, visit: &mut dyn FnMut(&EntityId, &FieldMap)) {
        self.store.inner.state.with(|s| visit_records(s.cache.tables.get(&self.table), visit));
    }

    /// Calls `read` with the fields a record has now, or none if it is not there. Its `tmp:` id still finds a record
    /// that has one from the server by now.
    ///
    /// The store is locked meanwhile: `read` must not use it.
    pub fn with_record<R>(&self, record: &EntityId, read: impl FnOnce(Option<&FieldMap>) -> R) -> R {
        self.store.inner.state.with(|s| {
            let record = s.outbox.resolve_id(record);
            let table = s.cache.tables.get(&self.table);
            let row = table.and_then(|table| table.records.get(record)?.effective(record));
            read(row.as_deref().map(|row| &row.fields))
        })
    }
}

impl Drop for TableWatch {
    fn drop(&mut self) {
        self.store.inner.state.with(|s| s.cache.watches.close(self.id));
    }
}
