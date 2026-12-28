//! Records that are known by name.

use nativeview_collection_view::prelude::*;
use nativeview_query::{EntityRow, EntityValue, FieldMap, MutationQueue, SnapshotStamp};

use crate::{Surface, taken, text};

#[test]
fn records_are_found_by_name_and_shown_by_it() {
    let surface = Surface::new(MutationQueue::with_client_id(1));
    let person = |id: &str, name: &str| {
        EntityRow::new(id, FieldMap::from([("name".to_owned(), text(name)), ("age".to_owned(), EntityValue::Int(4))]), 1)
    };
    let rows = [person("1", "Ann Bell"), person("2", "bob"), person("3", "Bob"), person("4", "")];
    surface.store.apply_table_snapshot("people", rows, SnapshotStamp::new(1, 1), true);
    let schema = Schema::new("people", vec![Field::new("name", FieldType::Text)]).unwrap();
    let people = surface.run(|| use_collection(&surface.store, schema, Environment::default));
    let titles = || Titles::new([(people, "name")]);
    let names = surface.run(titles);
    surface.run(|| {
        assert_eq!(names.name("people", &"1".into()).as_deref(), Some("Ann Bell"));
        assert_eq!((names.name("people", &"9".into()), names.name("things", &"1".into())), (None, None));
        assert_eq!(names.find("people", "Bob"), Some("3".into()));
        assert_eq!(names.find("people", "BOB"), Some("2".into()));
        assert_eq!((names.find("people", "Eve"), names.find("things", "Bob")), (None, None));
        assert_eq!(names.search("people", "bel", 9), [("1".into(), "Ann Bell".to_owned())]);
        assert_eq!(names.search("people", "", 2).len(), 2);
        assert_eq!(names.search("things", "", 2), []);
    });

    // Who shows a name shows the new one, and it is found from then on.
    let watched = surface.run(titles);
    let shown = surface.watch(move || watched.name("people", &"2".into()));
    let watched = surface.run(titles);
    let found = surface.watch(move || watched.search("people", "eve", 9).len());
    assert_eq!((taken(&shown), taken(&found)), (vec![Some("bob".to_owned())], vec![0]));
    surface.run(|| people.write(vec![("2".into(), crate::set("name", "Eve"))])).unwrap();
    assert_eq!(surface.run(|| names.find("people", "eve")), Some("2".into()));
    surface.frame();
    assert_eq!((taken(&shown), taken(&found)), (vec![Some("Eve".to_owned())], vec![1]));
}
