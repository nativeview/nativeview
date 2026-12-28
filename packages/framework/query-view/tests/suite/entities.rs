//! Integration tests for `use_entity`, `use_entities`, fine-grained per-record isolation,
//! reactive `id` prop rebinding, seamless in-place `tmp:` -> server ID promotion (1 notification,
//! 0 unmounts), `commit_typed_promotion`, and unmount cleanup (`live_trigger_count() == 0`).

use core::cell::RefCell;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_query::{Entity, EntityId, EntityStore, ManualClock, QueryClientConfig, Shared};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{create_effect, LocalSignal, Signal};
use nativeview_test_support::text::live_texts;
use nativeview_view::{Node, ReactiveSurface, Show, Text};

use crate::common::{pump_settled, ControlledTransport};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Note {
    id: String,
    title: String,
}

impl Entity for Note {
    const TABLE: &'static str = "notes";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }

    fn rewrite_temp_id(&mut self, tmp: &EntityId, server: &EntityId) -> bool {
        if self.id == tmp.as_str() {
            self.id = server.as_str().to_owned();
            true
        } else {
            false
        }
    }
}

#[test]
fn use_entity_fine_grained_isolation_reactive_rebind_and_unmount_cleanup() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = erased_query_client_with_clock(
        ControlledTransport::new(false),
        clock,
        QueryClientConfig::default(),
    );
    let store = EntityStore::with_clock(client.clock());
    store.upsert_batch([
        Note {
            id: "a".into(),
            title: "Alpha".into(),
        },
        Note {
            id: "b".into(),
            title: "Beta".into(),
        },
    ]);

    let a_runs = Arc::new(AtomicUsize::new(0));
    let b_runs = Arc::new(AtomicUsize::new(0));
    let list_runs = Arc::new(AtomicUsize::new(0));
    let a_runs_c = Arc::clone(&a_runs);
    let b_runs_c = Arc::clone(&b_runs);
    let list_runs_c = Arc::clone(&list_runs);

    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let dyn_id_slot: Rc<RefCell<Option<LocalSignal<Option<EntityId>>>>> =
        Rc::new(RefCell::new(None));
    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let show_cap = Rc::clone(&show_slot);
    let dyn_cap = Rc::clone(&dyn_id_slot);
    let br_cap = Rc::clone(&bridge_slot);

    let store_mount = store.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let show = Signal::new(true);
            let dyn_id = LocalSignal::new(Some(EntityId::new("a")));
            *show_cap.borrow_mut() = Some(show);
            *dyn_cap.borrow_mut() = Some(dyn_id);
            *br_cap.borrow_mut() = Some(use_query_bridge());

            Show::new(
                move || show.get(),
                move || {
                    let ent_a = use_entity::<Note, _>(EntityId::new("a"));
                    let ent_b = use_entity::<Note, _>(EntityId::new("b"));
                    let ent_dyn = use_entity::<Note, _>(dyn_id);
                    let all = use_entities::<Note>();

                    let ar = Arc::clone(&a_runs_c);
                    create_effect(move || {
                        let _ = ent_a.get();
                        ar.fetch_add(1, Ordering::Relaxed);
                    });
                    let br = Arc::clone(&b_runs_c);
                    create_effect(move || {
                        let _ = ent_b.get();
                        br.fetch_add(1, Ordering::Relaxed);
                    });
                    let lr = Arc::clone(&list_runs_c);
                    create_effect(move || {
                        let _ = all.items();
                        lr.fetch_add(1, Ordering::Relaxed);
                    });

                    Node::new()
                        .child(Text(move || {
                            format!(
                                "dyn={}:len={}:opt={}",
                                ent_dyn
                                    .get()
                                    .map_or_else(|| "none".into(), |n| n.title.clone()),
                                all.len(),
                                all.is_any_optimistic()
                            )
                        }))
                },
            )
        })
        .entity_store(store_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let bridge = bridge_slot.borrow().clone().expect("bridge");
    let show = show_slot.borrow().expect("show");
    let dyn_id = dyn_id_slot.borrow().expect("dyn_id");

    // Record "a" shared by ent_a + ent_dyn (1 trigger), record "b" (1 trigger), table "notes" (1 trigger).
    assert_eq!(bridge.live_trigger_count(), 3);
    assert_eq!(a_runs.load(Ordering::Relaxed), 1);
    assert_eq!(b_runs.load(Ordering::Relaxed), 1);
    assert_eq!(list_runs.load(Ordering::Relaxed), 1);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("dyn=Alpha:len=2:opt=false"));

    // Mutate record A ONLY -> A's effect runs, B's effect MUST NOT re-run!
    store.upsert(Note {
        id: "a".into(),
        title: "Alpha2".into(),
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(a_runs.load(Ordering::Relaxed), 2);
    assert_eq!(
        b_runs.load(Ordering::Relaxed),
        1,
        "updating record A must NOT re-run record B's reactive effect"
    );
    assert_eq!(list_runs.load(Ordering::Relaxed), 2);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("dyn=Alpha2:len=2:opt=false"));

    // Reactive `id` switch `Some("a") -> Some("b") -> None -> Some("b")` leaks zero triggers!
    surface.run_in_runtime(|| dyn_id.set(Some(EntityId::new("b"))));
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("dyn=Beta:len=2:opt=false"));
    assert_eq!(bridge.live_trigger_count(), 3);

    surface.run_in_runtime(|| dyn_id.set(None));
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("dyn=none:len=2:opt=false"));
    assert_eq!(bridge.live_trigger_count(), 3);

    // Optimistic overlay marks `all.is_any_optimistic() == true`.
    let oh = store.apply_optimistic(|tx| {
        tx.patch::<Note>("b", |n| n.title = "BetaOpt".into());
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("dyn=none:len=2:opt=true"));
    store.rollback_optimistic(&oh);
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("dyn=none:len=2:opt=false"));

    // Unmount subtree -> ALL detached entity/table triggers disposed (`live_trigger_count() == 0`)!
    surface.run_in_runtime(|| show.set(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        bridge.live_trigger_count(),
        0,
        "unmounting entity/table hooks must dispose all detached triggers"
    );
}

#[test]
fn use_entity_follows_temp_id_promotion_in_place_with_single_notification_and_zero_unmounts() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = erased_query_client_with_clock(
        ControlledTransport::new(false),
        clock,
        QueryClientConfig::default(),
    );
    let store = EntityStore::with_clock(client.clock());

    let tmp_id = EntityId::temp("n1");
    let opt_handle = store.apply_optimistic(|tx| {
        tx.insert(Note {
            id: tmp_id.as_str().to_owned(),
            title: "Draft Note".into(),
        });
    });

    let mount_count = Arc::new(AtomicUsize::new(0));
    let effect_runs = Arc::new(AtomicUsize::new(0));
    let mc = Arc::clone(&mount_count);
    let er = Arc::clone(&effect_runs);

    let ent_slot: Rc<RefCell<Option<UseEntity<Note>>>> = Rc::new(RefCell::new(None));
    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let ent_cap = Rc::clone(&ent_slot);
    let br_cap = Rc::clone(&bridge_slot);

    let store_mount = store.clone();
    let tmp_for_view = tmp_id.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            mc.fetch_add(1, Ordering::Relaxed);
            let ent = use_entity::<Note, _>(tmp_for_view);
            *ent_cap.borrow_mut() = Some(ent);
            *br_cap.borrow_mut() = Some(use_query_bridge());

            let er_c = Arc::clone(&er);
            create_effect(move || {
                let _ = ent.get();
                let _ = ent.resolved_id();
                er_c.fetch_add(1, Ordering::Relaxed);
            });

            Text(move || {
                let title = ent.get().map_or_else(|| "none".into(), |n| n.title.clone());
                let rid = ent
                    .resolved_id()
                    .map_or_else(|| "none".into(), |id| id.as_str().to_owned());
                format!("{rid}:{title}:opt={}", ent.is_optimistic())
            })
        })
        .entity_store(store_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    assert_eq!(mount_count.load(Ordering::Relaxed), 1);
    assert_eq!(effect_runs.load(Ordering::Relaxed), 1);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("tmp:n1:Draft Note:opt=true"));

    // Atomic `commit_typed_promotion` retires overlay, promotes `tmp:n1 -> srv-42`, and upserts
    // server truth in ONE notification batch -> hook sees 1 notification, 0 unmounts!
    store.commit_typed_promotion(
        &opt_handle,
        &tmp_id,
        Note {
            id: "srv-42".into(),
            title: "Confirmed Note".into(),
        },
    );
    pump_settled(&mut surface, &mut frame);
    assert_eq!(mount_count.load(Ordering::Relaxed), 1, "must not remount");
    assert_eq!(
        effect_runs.load(Ordering::Relaxed),
        2,
        "promotion + commit must emit exactly 1 reactive notification"
    );
    assert!(live_texts(surface.store())
        .join("|")
        .contains("srv-42:Confirmed Note:opt=false"));

    // Subsequent server updates under `srv-42` continue waking the same `use_entity("tmp:n1")`!
    store.upsert(Note {
        id: "srv-42".into(),
        title: "Updated Server Note".into(),
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(effect_runs.load(Ordering::Relaxed), 3);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("srv-42:Updated Server Note:opt=false"));

    // Dropping surface disposes the migrated trigger cleanly with 0 leaks.
    let bridge = bridge_slot.borrow().clone().expect("bridge");
    drop(surface);
    assert_eq!(bridge.live_trigger_count(), 0);
}
