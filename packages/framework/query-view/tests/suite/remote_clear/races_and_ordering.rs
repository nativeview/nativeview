//! Adversarial regressions for strict `FlushMode::Manual` hook ordering (`use_infinite_query_enabled`
//! with panicking `make_args` guard, `use_query_enabled`, `use_dependent_query`), raw `client.clear()`
//! racing after remote `ClearAll`, mid-drain second remote `ClearAll`, and background thread races.

use core::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_query::{
    default_tag_decoder, Clock, EntityStore, InfinitePage, InfiniteQueryOptions, ManualClock,
    MemoryBroadcastBus, MemoryRealtimeSource, QueryClientConfig, QueryOptions,
    RealtimeBridgeConfig, RealtimeSource, Shared,
};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{untrack, FlushMode, Signal};
use nativeview_view::{ReactiveSurface, Text};

use super::SessionDoc;
use crate::common::{pump_settled, ControlledTransport, GetItem, Item};

fn assert_manual_flush_ordering_for_infinite_and_dependent_queries(flush_mode: FlushMode) {
    let clock: Shared<dyn Clock> = Shared::new(ManualClock::new(20_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let client_a = erased_query_client_with_clock(
        ControlledTransport::new(false),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let transport_b = ControlledTransport::new(false);
    let client_b = erased_query_client_with_clock(
        transport_b.clone(),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 601);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 602);

    let bridge_a_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let auth_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let dep_id_slot: Rc<RefCell<Option<Signal<Option<u64>>>>> = Rc::new(RefCell::new(None));
    let q_slot: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let dep_slot: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let inf_slot: Rc<RefCell<Option<UseInfiniteQuery<GetItem, Item, u64>>>> =
        Rc::new(RefCell::new(None));
    let make_args_calls = Rc::new(Cell::new(0usize));

    let ba_cap = Rc::clone(&bridge_a_slot);
    let mut surface_a = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_a, move || {
            *ba_cap.borrow_mut() = Some(use_query_bridge());
            Text("a")
        })
    });
    surface_a.runtime().set_flush_mode(flush_mode);

    let (auth_cap, dep_id_cap, q_cap, dep_cap, inf_cap, ma_calls) = (
        Rc::clone(&auth_slot),
        Rc::clone(&dep_id_slot),
        Rc::clone(&q_slot),
        Rc::clone(&dep_slot),
        Rc::clone(&inf_slot),
        Rc::clone(&make_args_calls),
    );
    let mut surface_b = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let auth_cb = Rc::clone(&auth_cap);
        let dep_cb = Rc::clone(&dep_id_cap);
        QueryClientProvider::new(client_b, move || {
            let auth_enabled = Signal::new(true);
            let dep_id = Signal::new(Some(2u64));
            *auth_cap.borrow_mut() = Some(auth_enabled);
            *dep_id_cap.borrow_mut() = Some(dep_id);

            let q = use_query_enabled::<GetItem, _>(
                1u64,
                auth_enabled,
                QueryOptions::default().stale_time_ms(60_000),
            );
            let dep = use_dependent_query::<GetItem, _>(
                dep_id,
                QueryOptions::default().stale_time_ms(60_000),
            );
            let ma_count = Rc::clone(&ma_calls);
            let inf = use_infinite_query_enabled::<GetItem, Item, u64, _>(
                InfiniteQueryOptions::default(),
                Some(|it: &Item| it.id),
                auth_enabled,
                move |cursor| {
                    assert!(
                        untrack(|| auth_enabled.get()),
                        "make_args must NEVER run when auth_enabled == false ({flush_mode:?})"
                    );
                    ma_count.set(ma_count.get() + 1);
                    cursor.unwrap_or(10)
                },
                |item| {
                    InfinitePage::new(
                        (item.id != 10).then_some(item.id),
                        vec![item.clone()],
                        Some(item.id + 1),
                    )
                },
            );
            *q_cap.borrow_mut() = Some(q);
            *dep_cap.borrow_mut() = Some(dep);
            *inf_cap.borrow_mut() = Some(inf);
            Text("b")
        })
        .on_remote_clear(move |_epoch| {
            if let Some(sig) = *auth_cb.borrow() {
                sig.set(false);
            }
            if let Some(sig) = *dep_cb.borrow() {
                sig.set(None);
            }
        })
    });
    surface_b.runtime().set_flush_mode(flush_mode);

    let (mut fa, mut fb) = (0u64, 0u64);
    pump_settled(&mut surface_a, &mut fa);
    pump_settled(&mut surface_b, &mut fb);

    let bridge_a = bridge_a_slot.borrow().clone().expect("bridge_a");
    let q = q_slot.borrow().expect("q");
    let dep = dep_slot.borrow().expect("dep");
    let inf = inf_slot.borrow().expect("inf");

    assert_eq!(transport_b.call_count(), 3);
    assert_eq!(make_args_calls.get(), 1);
    assert_eq!(surface_b.run_in_runtime(|| inf.page_count()), 1);

    // Tab A resets session -> Tab B `on_remote_clear` flips `auth_enabled = false` & `dep_id = None`.
    // In `FlushMode::Manual`, the reactive sync effects MUST run BEFORE the internal clear/fetch
    // drivers: ZERO `make_args` invocations, ZERO `InfinitePageStore::begin_fetch` mutations, and
    // ZERO wasted refetch tasks!
    surface_a.run_in_runtime(|| bridge_a.reset_session());
    pump_settled(&mut surface_a, &mut fa);
    pump_settled(&mut surface_b, &mut fb);

    assert_eq!(
        make_args_calls.get(),
        1,
        "use_infinite_query_enabled must not invoke make_args when disabled on remote clear ({flush_mode:?})"
    );
    assert_eq!(
        transport_b.call_count(),
        3,
        "0 refetches may spawn across query/dependent/infinite hooks ({flush_mode:?})"
    );
    assert!(surface_b.run_in_runtime(|| q.data().is_none() && !q.is_fetching()));
    assert!(surface_b.run_in_runtime(|| dep.data().is_none() && !dep.is_fetching()));
    assert!(surface_b.run_in_runtime(|| inf.page_count() == 0 && !inf.is_fetching()));

    // Signing back in cleanly re-enables all three hooks.
    surface_b.run_in_runtime(|| {
        auth_slot.borrow().expect("auth").set(true);
        dep_id_slot.borrow().expect("dep_id").set(Some(2));
    });
    pump_settled(&mut surface_b, &mut fb);
    assert_eq!(make_args_calls.get(), 2);
    assert_eq!(transport_b.call_count(), 6);
    assert_eq!(surface_b.run_in_runtime(|| inf.page_count()), 1);
    assert!(surface_b.run_in_runtime(|| q.data().is_some() && dep.data().is_some()));
}

#[test]
fn remote_clear_manual_and_auto_strict_hook_ordering_for_infinite_and_dependent_queries() {
    assert_manual_flush_ordering_for_infinite_and_dependent_queries(FlushMode::Manual);
    assert_manual_flush_ordering_for_infinite_and_dependent_queries(FlushMode::Auto);
}

#[test]
fn raw_clear_after_remote_clear_and_mid_drain_second_remote_clear_still_run_teardown_before_notify()
{
    let clock: Shared<dyn Clock> = Shared::new(ManualClock::new(30_000));
    let bus = Shared::new(MemoryBroadcastBus::new());
    let client_a = erased_query_client_with_clock(
        ControlledTransport::new(false),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let transport_b = ControlledTransport::new(false);
    let client_b = erased_query_client_with_clock(
        transport_b.clone(),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 801);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 802);

    let entities_b = EntityStore::with_clock(client_b.clock());
    entities_b.upsert(SessionDoc {
        id: "d1".into(),
        label: "initial".into(),
    });
    let rt_src_1: Shared<dyn RealtimeSource> = Shared::new(MemoryRealtimeSource::new());
    let rt_src_2: Shared<dyn RealtimeSource> = Shared::new(MemoryRealtimeSource::new());

    let bridge_b_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let auth_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let handled_epochs: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));
    let trigger_second_clear = Rc::new(Cell::new(false));

    let (bb_cap, auth_cap, ep_cap, sec_cap) = (
        Rc::clone(&bridge_b_slot),
        Rc::clone(&auth_slot),
        Rc::clone(&handled_epochs),
        Rc::clone(&trigger_second_clear),
    );
    let (cb_mount, ent_b_mount, ent_b_cb, ca_cb, rt2_cb) = (
        client_b.clone(),
        entities_b.clone(),
        entities_b.clone(),
        client_a.clone(),
        Shared::clone(&rt_src_2),
    );
    let mut surface_b = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let bb_cb = Rc::clone(&bb_cap);
        let auth_cb = Rc::clone(&auth_cap);
        QueryClientProvider::new(cb_mount, move || {
            let auth = Signal::new(true);
            *auth_cap.borrow_mut() = Some(auth);
            *bb_cap.borrow_mut() = Some(use_query_bridge());
            let _q = use_query_enabled::<GetItem, _>(
                1u64,
                auth,
                QueryOptions::default().stale_time_ms(60_000),
            );
            Text("tab-b")
        })
        .entity_store(ent_b_mount)
        .realtime(rt_src_1, default_tag_decoder(), RealtimeBridgeConfig::default())
        .on_remote_clear(move |ep| {
            ep_cap.borrow_mut().push(ep);
            if let Some(sig) = *auth_cb.borrow() {
                sig.set(false);
            }
            if sec_cap.replace(false) {
                // Simulate a second remote `ClearAll` landing mid-drain (after first teardown
                // finished, BEFORE `flush_dirty_slots` notifies `clear_trigger`).
                ent_b_cb.upsert(SessionDoc {
                    id: "mid".into(),
                    label: "mid-drain".into(),
                });
                if let Some(br) = bb_cb.borrow().as_ref() {
                    let _ = br.attach_realtime(
                        Shared::clone(&rt2_cb),
                        default_tag_decoder(),
                        RealtimeBridgeConfig::default(),
                    );
                }
                ca_cb.clear();
            }
        })
    });
    surface_b.runtime().set_flush_mode(FlushMode::Manual);

    let mut fb = 0u64;
    pump_settled(&mut surface_b, &mut fb);
    let bridge_b = bridge_b_slot.borrow().clone().expect("bridge_b");
    assert_eq!(transport_b.call_count(), 1);
    assert_eq!(entities_b.len(), 1);
    assert!(bridge_b.realtime().is_some());

    // 1. Remote `ClearAll` (epoch 1) followed immediately by raw `client_b.clear_local()` (epoch 2)
    //    BEFORE flushing -> `flush_dirty_slots()` MUST STILL clear `EntityStore`, detach realtime,
    //    invoke `on_remote_clear(1)`, AND loop atomically to handle the mid-drain second remote
    //    `ClearAll` (epoch 3) before notifying `clear_trigger`!
    trigger_second_clear.set(true);
    client_a.clear();
    assert_eq!(client_b.clear_epochs(), (1, 1));
    client_b.clear_local();
    assert_eq!(client_b.clear_epochs(), (2, 1));

    pump_settled(&mut surface_b, &mut fb);
    assert_eq!(handled_epochs.borrow().as_slice(), &[1, 3]);
    assert!(entities_b.is_empty(), "both remote clears must have wiped EntityStore");
    assert!(bridge_b.realtime().is_none(), "both remote clears must have detached RealtimeBridge");
    assert_eq!(
        transport_b.call_count(),
        1,
        "0 wasted refetches even across raw client.clear() + mid-drain second remote ClearAll"
    );

    // 2. Concurrent background thread firing remote `ClearAll` while UI thread flushes repeatedly:
    //    every remote epoch is observed and EntityStore is empty once settled.
    let ca_bg = client_a.clone();
    let handle = std::thread::spawn(move || {
        for _ in 0..8 {
            ca_bg.clear();
            std::thread::yield_now();
        }
    });
    for _ in 0..32 {
        surface_b.run_in_runtime(|| {
            let _ = bridge_b.flush_dirty_slots();
        });
        std::thread::yield_now();
    }
    handle.join().expect("bg thread");
    pump_settled(&mut surface_b, &mut fb);
    let (final_clear, final_remote) = client_b.clear_epochs();
    assert_eq!(final_clear, final_remote);
    assert_eq!(
        handled_epochs.borrow().last().copied(),
        Some(final_remote),
        "UI bridge must have handled the latest concurrent remote clear epoch"
    );
    assert!(entities_b.is_empty());
    assert_eq!(transport_b.call_count(), 1);
}
