//! A collection behind the store that apps keep their records in.

use nativeview_collection::{
    Aggregate, Collection, Environment, Group, Moved, Total, View, ViewId, ViewSpec,
};
use nativeview_query::{
    EntityDirtyBatch, EntityId, EntityRecord, EntityStore, EntityValue, FieldMap, RealtimeRowPatch,
};

use crate::{Table, fields, place_at, schema, text};

/// Takes in what changed in the store since the last time.
fn pull(store: &EntityStore, collection: &mut Collection) {
    let mut dirty = EntityDirtyBatch::new();
    store.drain_dirty(&mut dirty);
    let changed: Vec<(EntityId, Option<FieldMap>)> = dirty
        .dirty_records
        .iter()
        .filter(|(table, ..)| table == "deals")
        .map(|(table, id, _)| {
            let row = store.effective_row(table, id).filter(|row| !row.deleted);
            (id.clone(), row.map(|row| row.fields))
        })
        .collect();
    collection.apply(changed.iter().map(|(id, fields)| (id, fields.as_ref())));
}

fn table(store: &EntityStore) -> Table {
    store.effective_table("deals").into_iter().map(|row| (row.id, row.fields)).collect()
}

fn upsert(store: &EntityStore, id: &str, fields: FieldMap, sequence: u64) {
    let (table, id) = ("deals".to_owned(), id.into());
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Upsert { table, id, fields, sequence }));
}

fn column(collection: &Collection, view: ViewId, stage: &str) -> (Vec<String>, Option<f64>) {
    let group = collection.view(view).unwrap().group(&[text(stage)]).unwrap();
    (group.records().map(|id| id.as_str().to_owned()).collect(), group.total(0))
}

#[test]
fn a_card_dropped_in_another_column_is_there_at_once_and_goes_back_if_refused() {
    let store = EntityStore::new();
    let deal = |stage: &str, amount: f64| {
        fields([("stage", text(stage)), ("amount", EntityValue::Float(amount))])
    };
    upsert(&store, "a", deal("lead", 10.0), 1);
    upsert(&store, "b", deal("lead", 20.0), 2);
    let mut collection = Collection::new(schema(), Environment::default());
    pull(&store, &mut collection);
    let board = ViewSpec {
        groups: vec![Group::new("stage")],
        totals: vec![Total::of(Aggregate::Sum, "amount")],
        ..ViewSpec::default()
    };
    let board = collection.open(board, &table(&store)).unwrap();
    assert_eq!(column(&collection, board, "lead"), (vec!["a".into(), "b".into()], Some(30.0)));

    let drop = Moved { record: "a".into(), from: vec![text("lead")] };
    let changes = collection.place(board, &[drop], place_at(&[text("won")], None)).unwrap();
    let dropped = store.apply_optimistic(|tx| {
        for (id, patch) in changes {
            tx.patch_fields("deals", id, patch);
        }
    });
    pull(&store, &mut collection);
    assert_eq!(column(&collection, board, "lead"), (vec!["b".into()], Some(20.0)));
    assert_eq!(column(&collection, board, "won"), (vec!["a".into()], Some(10.0)));

    store.rollback_optimistic(&dropped);
    pull(&store, &mut collection);
    assert_eq!(column(&collection, board, "lead"), (vec!["a".into(), "b".into()], Some(30.0)));
    assert_eq!(column(&collection, board, "won"), (vec![], None));

    // Somebody else deletes the other one.
    let (table, id) = ("deals".to_owned(), "b".into());
    store.apply_realtime_patch(RealtimeRowPatch::Delete { table, id, sequence: 9 });
    pull(&store, &mut collection);
    assert_eq!(column(&collection, board, "lead"), (vec!["a".into()], Some(10.0)));
}

#[test]
fn a_view_is_a_record_of_the_store() {
    let store = EntityStore::new();
    let view = View {
        id: "pipeline".into(),
        collection: "deals".into(),
        name: "Pipeline".into(),
        spec: ViewSpec { groups: vec![Group::new("stage")], ..ViewSpec::default() },
    };
    store.upsert_record(view.clone(), 1);
    assert_eq!(store.get_record::<View>("pipeline").as_deref(), Some(&view));
    let changes = View::to_fields(&View { name: "Funnel".into(), ..view }).remove("name").unwrap();
    store.apply_realtime_patch(RealtimeRowPatch::Patch {
        table: "nv.views".into(),
        id: "pipeline".into(),
        patch: [("name".to_owned(), nativeview_query::FieldOp::Set(changes))].into(),
        sequence: 2,
    });
    assert_eq!(store.get_record::<View>("pipeline").unwrap().name, "Funnel");
}
