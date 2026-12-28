//! Names of the records that others refer to: [`Titles`].

use std::cell::RefCell;

use nativeview_collection::{Named, Names};
use nativeview_query::{EntityId, EntityValue};
use nativeview_reactive::untrack;

use crate::hooks::UseCollection;

/// Records of other collections, known by the text in one of their fields.
///
/// Whoever reads a name runs again when it changes.
///
/// ```rust
/// use std::rc::Rc;
/// use nativeview_collection_view::prelude::*;
/// use nativeview_query::{EntityStore, EntityValue, FieldMap, ManualClock, Shared};
/// use nativeview_reactive::ReactiveRuntime;
///
/// # let store = EntityStore::with_clock(Shared::new(ManualClock::new(0)));
/// # ReactiveRuntime::new().run(|| -> Result<(), Box<dyn std::error::Error>> {
/// let schema = Schema::new("people", vec![Field::new("name", FieldType::Text)])?;
/// let people = use_collection(&store, schema, Environment::default);
/// let ann = people.insert([FieldMap::from([("name".to_owned(), EntityValue::Text("Ann".to_owned()))])])?.remove(0);
///
/// let names = Rc::new(Titles::new([(people, "name")]));
/// assert_eq!(names.name("people", &ann).as_deref(), Some("Ann"));
/// assert_eq!(names.find("people", "ann"), Some(ann));
/// let rules = Rules { names, ..Rules::default() };
/// # drop(rules);
/// # Ok(())
/// # }).unwrap();
/// ```
#[derive(Debug)]
pub struct Titles(Vec<Titled>);

#[derive(Debug)]
struct Titled {
    table: String,
    records: UseCollection,
    field: String,
    /// The names, and the revision of the collection they are from.
    known: RefCell<Option<(u64, Named<EntityId>)>>,
}

impl Titles {
    /// Names the records of each collection after one of its fields.
    pub fn new<F: Into<String>>(collections: impl IntoIterator<Item = (UseCollection, F)>) -> Self {
        let titled = |(records, field): (UseCollection, F)| Titled {
            table: untrack(|| records.with(|records| records.schema().table().to_owned())),
            records,
            field: field.into(),
            known: RefCell::default(),
        };
        Self(collections.into_iter().map(titled).collect())
    }

    fn of(&self, table: &str) -> Option<&Titled> {
        self.0.iter().find(|titled| titled.table == table)
    }
}

impl Titled {
    /// Looks something up in all names, which are read again after a change.
    fn look_up<R>(&self, look_up: impl FnOnce(&Named<EntityId>) -> R) -> R {
        let revision = self.records.revision();
        let mut known = self.known.borrow_mut();
        let (_, names) = match known.take() {
            Some(known_now) if known_now.0 == revision => known.insert(known_now),
            _ => known.insert((revision, self.records.examine(|_, records| {
                let mut names = Vec::new();
                records.visit(&mut |id, fields| {
                    if let Some(EntityValue::Text(name)) = fields.get(&self.field) {
                        names.push((id.clone(), name.clone()));
                    }
                });
                Named::new(names)
            }))),
        };
        look_up(names)
    }
}

impl Names for Titles {
    fn name(&self, table: &str, id: &EntityId) -> Option<String> {
        let titled = self.of(table)?;
        titled.records.with_record(id, |fields| Some(fields?.get(&titled.field)?.as_str()?.to_owned()))
    }

    fn find(&self, table: &str, name: &str) -> Option<EntityId> {
        self.of(table)?.look_up(|names| names.find(name).cloned())
    }

    fn search(&self, table: &str, text: &str, limit: usize) -> Vec<(EntityId, String)> {
        let Some(titled) = self.of(table) else {
            return Vec::new();
        };
        titled.records.with(|_| ());
        let owned = |(id, name): (&EntityId, &str)| (id.clone(), name.to_owned());
        titled.look_up(|names| names.search(text, limit).into_iter().map(owned).collect())
    }
}
