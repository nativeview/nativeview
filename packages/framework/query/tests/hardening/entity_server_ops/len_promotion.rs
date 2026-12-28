//! Permanent regressions for `EntityStore::{len, is_empty}` and `EntityCache::{record_count,
//! is_empty}` across live/tombstone/optimistic transitions, zero-allocation reads, and
//! `promote_temp_id` / `commit_typed_promotion` merge collisions.

use std::collections::BTreeMap;

use nativeview_query::{
    EntityCache, EntityId, EntityRow, EntityStore, EntityValue, FieldOp, ManualClock,
    RealtimeRowPatch, Shared, SnapshotStamp,
};
use nativeview_test_support::count_allocs;

use crate::{patch, task, Task};

#[test]
fn entity_store_and_cache_len_is_empty_track_effective_records_with_zero_allocs() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());

    // 1. Live server records across multiple tables (typed + dual + snapshot).
    store.upsert(task("t1", "A", false));
    store.upsert_record(task("t2", "B", false), 1);
    assert!(store.apply_table_snapshot(
        "projects",
        vec![
            EntityRow::new("p1", BTreeMap::new(), 1),
            EntityRow::tombstone("p_dead", 1),
        ],
        SnapshotStamp::new(1, 1_000),
        true,
    ));
    assert_eq!(store.len(), 3, "server tombstones must not be counted");
    assert!(!store.is_empty());

    // 2. Optimistic patch on missing or tombstoned records must NOT inflate `len`.
    let opt_noop = store.apply_optimistic(|tx| {
        tx.patch::<Task>("missing_task", |t| t.done = true);
        tx.patch_fields(
            "projects",
            "p_dead",
            patch(&[("name", FieldOp::Set(EntityValue::Text("ghost".into())))]),
        );
    });
    assert_eq!(store.len(), 3);
    store.rollback_optimistic(&opt_noop);

    // 3. Optimistic inserts (typed on missing + field over tombstone) increment `len`.
    let opt_ins = store.apply_optimistic(|tx| {
        tx.insert(task("tmp:t3", "OptNew", false));
        tx.insert_fields("projects", "p_dead", BTreeMap::new());
    });
    assert_eq!(store.len(), 5);

    // 4. Optimistic deletes over live server & optimistic records decrement `len`.
    let opt_del = store.apply_optimistic(|tx| {
        tx.delete::<Task>("t1");
        tx.delete_raw("projects", "p1");
        tx.delete::<Task>("tmp:t3");
    });
    assert_eq!(store.len(), 2);

    // 5. Deleting remaining live records yields `len == 0` and `is_empty() == true`.
    let opt_del_rest = store.apply_optimistic(|tx| {
        tx.delete::<Task>("t2");
        tx.delete_raw("projects", "p_dead");
    });
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());

    // 6. Rollback restores exact counts; realtime server delete decrements cleanly.
    store.rollback_optimistic(&opt_del_rest);
    assert_eq!(store.len(), 2);
    store.rollback_optimistic(&opt_del);
    assert_eq!(store.len(), 5);
    store.rollback_optimistic(&opt_ins);
    assert_eq!(store.len(), 3);
    assert!(store.apply_realtime_patch(RealtimeRowPatch::Delete {
        table: "tasks".into(),
        id: EntityId::new("t2"),
        sequence: 2,
    }));
    assert_eq!(store.len(), 2);

    // 7. `CountingAlloc` zero-alloc guard for `EntityStore::{len, is_empty}` and
    //    `EntityCache::{record_count, is_empty}` with positive control.
    let (_, pos) = count_allocs(|| {
        let _probe = String::from("len-positive-control");
    });
    assert!(pos > 0);

    let (store_sum, store_allocs) = count_allocs(|| {
        let mut acc = 0usize;
        for _ in 0..100 {
            acc += store.len();
            acc += usize::from(store.is_empty());
        }
        acc
    });
    assert_eq!(store_sum, 200);
    assert_eq!(
        store_allocs, 0,
        "EntityStore::len/is_empty must allocate 0 bytes"
    );

    let mut cache = EntityCache::new();
    cache.upsert_typed(task("c1", "Cache1", false));
    assert!(cache.apply_realtime_patch(RealtimeRowPatch::Delete {
        table: "tasks".into(),
        id: EntityId::new("c_dead"),
        sequence: 1,
    }));
    let (cache_sum, cache_allocs) = count_allocs(|| {
        let mut acc = 0usize;
        for _ in 0..100 {
            acc += cache.record_count();
            acc += usize::from(cache.is_empty());
        }
        acc
    });
    assert_eq!(cache_sum, 100);
    assert_eq!(
        cache_allocs, 0,
        "EntityCache::record_count/is_empty must allocate 0 bytes"
    );
}

#[test]
fn entity_store_len_is_empty_across_promote_temp_id_and_commit_typed_promotion_collisions() {
    let store = EntityStore::with_clock(Shared::new(ManualClock::new(1_000)));
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());

    // 1. `promote_temp_id` without collision preserves `len == 1`.
    let tmp_a = EntityId::temp("a");
    let srv_a = EntityId::new("srv_a");
    let opt_a = store.apply_optimistic(|tx| {
        tx.insert(task(tmp_a.as_str(), "Draft A", false));
    });
    assert_eq!(store.len(), 1);
    assert!(!store.is_empty());
    store.promote_temp_id("tasks", &tmp_a, &srv_a);
    assert_eq!(store.len(), 1);
    assert!(!store.is_empty());
    store.rollback_optimistic(&opt_a);
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());

    // 2. `promote_temp_id` WITH live `server_id` collision (merge two live cells -> `len` 2 -> 1).
    let tmp_b = EntityId::temp("b");
    let srv_b = EntityId::new("srv_b");
    store.upsert(task(srv_b.as_str(), "Server B", false));
    let opt_b = store.apply_optimistic(|tx| {
        tx.insert(task(tmp_b.as_str(), "Draft B", true));
    });
    assert_eq!(store.len(), 2);
    store.promote_temp_id("tasks", &tmp_b, &srv_b);
    assert_eq!(
        store.len(),
        1,
        "merging tmp_b onto existing live srv_b must collapse len from 2 to 1"
    );
    assert!(!store.is_empty());
    store.rollback_optimistic(&opt_b);
    assert_eq!(store.len(), 1, "existing server record srv_b stays live after overlay rollback");
    assert_eq!(store.get::<Task>(srv_b.as_str()).unwrap().title, "Server B");

    // 3. `promote_temp_id` where `tmp` carries an optimistic delete colliding onto live `srv_b`:
    //    merged delete overlay hides `srv_b` -> `len == 0` and `is_empty() == true`.
    let tmp_del = EntityId::temp("del_b");
    let opt_del = store.apply_optimistic(|tx| {
        tx.insert(task(tmp_del.as_str(), "Temp", false));
        tx.delete::<Task>(tmp_del.as_str());
    });
    assert_eq!(store.len(), 1);
    store.promote_temp_id("tasks", &tmp_del, &srv_b);
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());
    store.rollback_optimistic(&opt_del);
    assert_eq!(store.len(), 1);
    assert!(!store.is_empty());

    // 4. `promote_temp_id` colliding onto a TOMBSTONED `server_id`: promoted live overlay revives
    //    effective presence without double-counting.
    let tmp_c = EntityId::temp("c");
    let srv_dead = EntityId::new("srv_dead");
    assert!(store.apply_table_snapshot(
        "tasks",
        vec![EntityRow::tombstone(srv_dead.clone(), 5)],
        SnapshotStamp::new(5, 1_000),
        false,
    ));
    let opt_c = store.apply_optimistic(|tx| {
        tx.insert(task(tmp_c.as_str(), "Revive C", false));
    });
    assert_eq!(store.len(), 2); // srv_b + tmp_c (srv_dead is tombstoned)
    store.promote_temp_id("tasks", &tmp_c, &srv_dead);
    assert_eq!(store.len(), 2);
    store.rollback_optimistic(&opt_c);
    assert_eq!(store.len(), 1); // back to only srv_b

    // 5. `commit_typed_promotion` without collision (`tmp_e` -> new `srv_e`).
    let tmp_e = EntityId::temp("e");
    let srv_e = EntityId::new("srv_e");
    let opt_e = store.apply_optimistic(|tx| {
        tx.insert(task(tmp_e.as_str(), "Draft E", false));
    });
    assert_eq!(store.len(), 2);
    store.commit_typed_promotion(&opt_e, &tmp_e, task(srv_e.as_str(), "Confirmed E", true));
    assert_eq!(store.len(), 2);
    assert!(!store.is_empty());
    assert_eq!(store.get_server::<Task>(srv_e.as_str()).unwrap().title, "Confirmed E");

    // 6. `commit_typed_promotion` WITH existing LIVE `server_id` collision (`srv_b` already exists
    //    AND `tmp_f` has an optimistic insert -> `len` 3 -> 2 after collision merge + commit).
    let tmp_f = EntityId::temp("f");
    let opt_f = store.apply_optimistic(|tx| {
        tx.insert(task(tmp_f.as_str(), "Draft Collide B", false));
    });
    assert_eq!(store.len(), 3);
    store.commit_typed_promotion(&opt_f, &tmp_f, task(srv_b.as_str(), "Merged Server B", true));
    assert_eq!(
        store.len(),
        2,
        "commit_typed_promotion colliding with existing live srv_b must yield exact len == 2"
    );
    assert!(!store.is_empty());
    assert_eq!(
        store.get_server::<Task>(srv_b.as_str()).unwrap().title,
        "Merged Server B"
    );

    // 7. `commit_typed_promotion` WITH existing TOMBSTONED `server_id` collision (`srv_dead`).
    let tmp_g = EntityId::temp("g");
    let opt_g = store.apply_optimistic(|tx| {
        tx.insert(task(tmp_g.as_str(), "Draft Revive Dead", false));
    });
    assert_eq!(store.len(), 3);
    store.commit_typed_promotion(
        &opt_g,
        &tmp_g,
        task(srv_dead.as_str(), "Confirmed Revived", true),
    );
    assert_eq!(store.len(), 3);
    assert_eq!(
        store.get_server::<Task>(srv_dead.as_str()).unwrap().title,
        "Confirmed Revived"
    );

    // 8. Clear empties store completely.
    store.clear();
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());
}
