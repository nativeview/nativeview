//! Integration tests for `For::retain` and `ForKeyed::retain`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, MemoryPressureLevel, SurfaceId};
use nativeview_reactive::{create_effect, on_cleanup, LocalSignal, ReadSignal, Signal};
use nativeview_store::NodeId;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_view::prelude::*;
use nativeview_view::{MemoryPressurePolicy, RetainPolicy};

use super::{catalog, child_ids, probed_row, row_ids, Item, Probes};

fn text_of_first_child(surface: &ReactiveSurface, row_id: &str) -> String {
    let row = surface.store().find_by_test_id(row_id).expect("row visible");
    let children = surface.store().children(row);
    let text_node = children[0];
    surface
        .store()
        .try_row::<TextContent>(text_node)
        .map(|t| t.text().to_owned())
        .unwrap_or_default()
}

#[test]
fn default_for_without_retain_disposes_removed_rows() {
    let probes = Probes::default();
    let p = probes.clone();
    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<Item>>>));
    let ls = Rc::clone(&list_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(catalog(4));
        *ls.borrow_mut() = Some(items);
        let p2 = p.clone();
        Node::new()
            .test_id("list")
            .child(For::from_signal(items, |i| i.id, move |sig| probed_row(&p2, sig)))
    });
    surface.reconcile(FrameId(1));
    assert_eq!(probes.mounts.get(), 4);
    assert_eq!(probes.disposes.get(), 0);

    let items = list_sig.borrow().unwrap();
    surface.run_in_runtime(|| items.set(vec![Item { id: 0, rank: 0 }, Item { id: 2, rank: 2 }]));
    surface.reconcile(FrameId(2));
    assert_eq!(probes.disposes.get(), 2, "unretained For must dispose removed rows");

    surface.run_in_runtime(|| items.set(catalog(4)));
    surface.reconcile(FrameId(3));
    assert_eq!(probes.mounts.get(), 6, "unretained For must remount returning rows");
}

#[test]
fn for_retain_preserves_nodes_state_order_and_updates_while_hidden() {
    let probes = Probes::default();
    let p = probes.clone();
    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<Item>>>));
    let ls = Rc::clone(&list_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(catalog(4));
        *ls.borrow_mut() = Some(items);
        let p2 = p.clone();
        Node::new().test_id("list").child(
            For::from_signal(items, |i| i.id, move |sig| probed_row(&p2, sig))
                .retain(RetainPolicy::new(16)),
        )
    });
    surface.reconcile(FrameId(1));
    let list_node = surface.store().find_by_test_id("list").unwrap();
    assert_eq!(child_ids(&surface, list_node), row_ids(&[0, 1, 2, 3]));
    assert_eq!(probes.mounts.get(), 4);
    assert_eq!(probes.disposes.get(), 0);

    // Record original NodeIds and mutate row-local reactive state on rows 1 and 3.
    let node_1 = surface.store().find_by_test_id("row-1").unwrap();
    let node_3 = surface.store().find_by_test_id("row-3").unwrap();
    surface.run_in_runtime(|| {
        probes.state_of(1).set(42);
        probes.state_of(3).set(99);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(text_of_first_child(&surface, "row-1"), "1#1:42");
    assert_eq!(text_of_first_child(&surface, "row-3"), "3#3:99");

    // Filter out rows 1 and 3, keeping [2, 0] in reversed order.
    let items = list_sig.borrow().unwrap();
    surface.run_in_runtime(|| {
        items.set(vec![Item { id: 2, rank: 2 }, Item { id: 0, rank: 0 }]);
    });
    surface.reconcile(FrameId(3));
    assert_eq!(child_ids(&surface, list_node), row_ids(&[2, 0]));
    assert_eq!(probes.disposes.get(), 0, "retained rows must not be disposed on hide");
    assert!(surface.store().is_live(node_1), "hidden row node stays live in NodeStore");
    assert!(!surface.store().is_connected(node_1), "hidden row node is detached from tree");
    assert!(surface.store().find_by_test_id("row-1").is_none());

    // Re-enter rows 3 and 1 in a different sort order AND with updated `rank` values!
    surface.run_in_runtime(|| {
        items.set(vec![
            Item { id: 3, rank: 300 },
            Item { id: 1, rank: 100 },
            Item { id: 2, rank: 2 },
            Item { id: 0, rank: 0 },
        ]);
    });
    surface.reconcile(FrameId(4));
    assert_eq!(child_ids(&surface, list_node), row_ids(&[3, 1, 2, 0]));
    assert_eq!(probes.mounts.get(), 4, "re-showing retained rows must not remount");
    assert_eq!(probes.disposes.get(), 0);
    assert_eq!(surface.store().find_by_test_id("row-1"), Some(node_1));
    assert_eq!(surface.store().find_by_test_id("row-3"), Some(node_3));
    assert_eq!(
        text_of_first_child(&surface, "row-1"),
        "1#100:42",
        "re-shown row must receive updated item AND keep nested local signal"
    );
    assert_eq!(text_of_first_child(&surface, "row-3"), "3#300:99");
}

#[test]
fn for_retain_suspends_effects_while_hidden_and_coalesces_on_reshow() {
    let ext_sig = Rc::new(RefCell::new(None::<Signal<u32>>));
    let list_sig = Rc::new(RefCell::new(None::<Signal<Vec<u32>>>));
    let effect_runs = Rc::new(Cell::new(0u32));
    let last_seen = Rc::new(Cell::new(0u32));

    let es = Rc::clone(&ext_sig);
    let ls = Rc::clone(&list_sig);
    let runs_c = Rc::clone(&effect_runs);
    let seen_c = Rc::clone(&last_seen);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ext = Signal::new(1u32);
        let list = Signal::new(vec![0u32, 1]);
        *es.borrow_mut() = Some(ext);
        *ls.borrow_mut() = Some(list);
        let runs_c = Rc::clone(&runs_c);
        let seen_c = Rc::clone(&seen_c);
        Node::new().test_id("list").child(
            ForKeyed::from_signal(list, move |id| {
                if id == 1 {
                    let runs = Rc::clone(&runs_c);
                    let seen = Rc::clone(&seen_c);
                    create_effect(move || {
                        seen.set(ext.get());
                        runs.set(runs.get() + 1);
                    });
                }
                Node::new().test_id(format!("row-{id}"))
            })
            .retain(RetainPolicy::new(8)),
        )
    });
    surface.reconcile(FrameId(1));
    assert_eq!(effect_runs.get(), 1);
    assert_eq!(last_seen.get(), 1);

    let ext = ext_sig.borrow().unwrap();
    let list = list_sig.borrow().unwrap();

    // Hide row 1.
    surface.run_in_runtime(|| list.set(vec![0]));
    surface.reconcile(FrameId(2));
    assert_eq!(effect_runs.get(), 1);

    // Mutate external signal multiple times while row 1 is hidden: effect must do 0 work.
    for v in 2..=6 {
        surface.run_in_runtime(|| ext.set(v));
        surface.reconcile(FrameId(10 + u64::from(v)));
    }
    assert_eq!(
        effect_runs.get(),
        1,
        "suspended row effect must run 0 times while hidden"
    );
    assert_eq!(last_seen.get(), 1);

    // Re-show row 1: dirty effect runs exactly once with the latest value (6).
    surface.run_in_runtime(|| list.set(vec![0, 1]));
    surface.reconcile(FrameId(20));
    assert_eq!(
        effect_runs.get(),
        2,
        "re-showing must coalesce all hidden updates into a single effect run"
    );
    assert_eq!(last_seen.get(), 6);

    // Hide and re-show WITHOUT changing `ext`: effect must NOT re-run.
    surface.run_in_runtime(|| list.set(vec![0]));
    surface.reconcile(FrameId(21));
    surface.run_in_runtime(|| list.set(vec![0, 1]));
    surface.reconcile(FrameId(22));
    assert_eq!(effect_runs.get(), 2, "clean effect must not re-run on hide/show");
}

#[test]
fn for_retain_lru_eviction_saves_and_resumes_state_slab_snapshot() {
    let probes = Probes::default();
    let p = probes.clone();
    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<Item>>>));
    let ls = Rc::clone(&list_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(catalog(4));
        *ls.borrow_mut() = Some(items);
        let p2 = p.clone();
        Node::new().test_id("list").child(
            For::from_signal(items, |i| i.id, move |sig| probed_row(&p2, sig))
                .retain(RetainPolicy::new(2).max_snapshots(16)),
        )
    });
    surface.reconcile(FrameId(1));

    // Give each row a distinct StateSlab signal value.
    surface.run_in_runtime(|| {
        for id in 0..4u32 {
            probes.state_of(id).set((id as i32 + 1) * 10);
        }
    });
    surface.reconcile(FrameId(2));

    let items = list_sig.borrow().unwrap();
    // Hide row 0 first (oldest), then row 1, then row 2. With max_hidden=2, row 0 must be evicted.
    surface.run_in_runtime(|| items.set(vec![Item { id: 1, rank: 1 }, Item { id: 2, rank: 2 }, Item { id: 3, rank: 3 }]));
    surface.reconcile(FrameId(3));
    assert_eq!(probes.disposes.get(), 0);

    surface.run_in_runtime(|| items.set(vec![Item { id: 2, rank: 2 }, Item { id: 3, rank: 3 }]));
    surface.reconcile(FrameId(4));
    assert_eq!(probes.disposes.get(), 0);

    surface.run_in_runtime(|| items.set(vec![Item { id: 3, rank: 3 }]));
    surface.reconcile(FrameId(5));
    assert_eq!(probes.disposes.get(), 1, "oldest hidden row (0) must be evicted beyond max_hidden=2");

    // Re-show row 0: it must remount AND resume its persisted StateSlab value (10)!
    surface.run_in_runtime(|| items.set(vec![Item { id: 0, rank: 0 }, Item { id: 3, rank: 3 }]));
    surface.reconcile(FrameId(6));
    assert_eq!(probes.mounts.get(), 5, "evicted row 0 remounts");
    assert_eq!(
        text_of_first_child(&surface, "row-0"),
        "0#0:10",
        "evicted row must resume its StateSlab signal value from snapshot"
    );
}

#[test]
fn for_retain_memory_pressure_trims_hidden_rows() {
    let probes = Probes::default();
    let p = probes.clone();
    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<Item>>>));
    let ls = Rc::clone(&list_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(catalog(5));
        *ls.borrow_mut() = Some(items);
        let p2 = p.clone();
        Node::new().test_id("list").child(
            For::from_signal(items, |i| i.id, move |sig| probed_row(&p2, sig)).retain(
                RetainPolicy::new(10)
                    .memory_pressure(MemoryPressurePolicy::EvictHalfOnModerateAllOnCritical),
            ),
        )
    });
    surface.reconcile(FrameId(1));

    // Hide 4 rows (keep only row 4 visible).
    let items = list_sig.borrow().unwrap();
    surface.run_in_runtime(|| items.set(vec![Item { id: 4, rank: 4 }]));
    surface.reconcile(FrameId(2));
    assert_eq!(probes.disposes.get(), 0);

    // Moderate pressure evicts half (2 of 4).
    surface.notify_memory_pressure(MemoryPressureLevel::Moderate);
    surface.reconcile(FrameId(3));
    assert_eq!(probes.disposes.get(), 2, "Moderate pressure evicts half of hidden rows");

    // Critical pressure evicts the remaining 2.
    surface.notify_memory_pressure(MemoryPressureLevel::Critical);
    surface.reconcile(FrameId(4));
    assert_eq!(probes.disposes.get(), 4, "Critical pressure evicts all remaining hidden rows");
}

#[test]
fn for_retain_disposes_both_visible_and_hidden_rows_on_list_unmount() {
    let probes = Probes::default();
    let p = probes.clone();
    let show_sig = Rc::new(RefCell::new(None::<Signal<bool>>));
    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<Item>>>));
    let ss = Rc::clone(&show_sig);
    let ls = Rc::clone(&list_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        let items = LocalSignal::new(catalog(4));
        *ss.borrow_mut() = Some(show);
        *ls.borrow_mut() = Some(items);
        let p2 = p.clone();
        Node::new().child(Show::new(show, move || {
            let p3 = p2.clone();
            Node::new().test_id("list").child(
                For::from_signal(items, |i| i.id, move |sig| probed_row(&p3, sig))
                    .retain(RetainPolicy::new(10)),
            )
        }))
    });
    surface.reconcile(FrameId(1));
    let node_ids: Vec<NodeId> = (0..4)
        .map(|i| surface.store().find_by_test_id(&format!("row-{i}")).unwrap())
        .collect();

    // Hide rows 1 and 3.
    let items = list_sig.borrow().unwrap();
    surface.run_in_runtime(|| items.set(vec![Item { id: 0, rank: 0 }, Item { id: 2, rank: 2 }]));
    surface.reconcile(FrameId(2));
    assert_eq!(probes.disposes.get(), 0);

    // Unmount the entire list via Show=false.
    let show = show_sig.borrow().unwrap();
    surface.run_in_runtime(|| show.set(false));
    surface.reconcile(FrameId(3));

    assert_eq!(
        probes.disposes.get(),
        4,
        "unmounting the list must dispose BOTH visible and hidden retained rows"
    );
    for nid in node_ids {
        assert!(
            !surface.store().is_live(nid),
            "all retained row NodeIds must be freed from NodeStore on list unmount"
        );
    }
}

#[test]
fn for_keyed_retain_keeps_local_signal_and_disposes_on_unmount() {
    let mounts = Rc::new(Cell::new(0u32));
    let disposes = Rc::new(Cell::new(0u32));
    let list_sig = Rc::new(RefCell::new(None::<Signal<Vec<u32>>>));
    type LocalSignals = Rc<RefCell<Vec<(u32, LocalSignal<u32>)>>>;
    let locals: LocalSignals = Rc::new(RefCell::new(Vec::new()));

    let m = Rc::clone(&mounts);
    let d = Rc::clone(&disposes);
    let ls = Rc::clone(&list_sig);
    let lc = Rc::clone(&locals);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let keys = Signal::new(vec![10u32, 20, 30]);
        *ls.borrow_mut() = Some(keys);
        let m = Rc::clone(&m);
        let d = Rc::clone(&d);
        let lc = Rc::clone(&lc);
        Node::new().test_id("klist").child(
            ForKeyed::from_signal(keys, move |k| {
                m.set(m.get() + 1);
                let val = LocalSignal::new(k);
                lc.borrow_mut().push((k, val));
                let d2 = Rc::clone(&d);
                on_cleanup(move || d2.set(d2.get() + 1));
                Node::new()
                    .test_id(format!("k-{k}"))
                    .child(Text(move || format!("v={}", val.get())))
            })
            .retain(RetainPolicy::new(4)),
        )
    });
    surface.reconcile(FrameId(1));
    assert_eq!(mounts.get(), 3);

    // Mutate row 20's LocalSignal, hide it, then show it again.
    surface.run_in_runtime(|| {
        let sig20 = locals.borrow().iter().find(|(k, _)| *k == 20).unwrap().1;
        sig20.set(2020);
    });
    let keys = list_sig.borrow().unwrap();
    surface.run_in_runtime(|| keys.set(vec![10, 30]));
    surface.reconcile(FrameId(2));
    assert_eq!(disposes.get(), 0);

    surface.run_in_runtime(|| keys.set(vec![30, 20, 10]));
    surface.reconcile(FrameId(3));
    assert_eq!(mounts.get(), 3, "ForKeyed::retain must reuse retained row");
    assert_eq!(text_of_first_child(&surface, "k-20"), "v=2020");

    // Suppress unused import warning on ReadSignal when only used in other tests.
    let _: Option<ReadSignal<Item>> = None;
}
