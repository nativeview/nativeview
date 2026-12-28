//! Unit & hardening tests for `QueryOptions::poll_interval_ms` periodic refetching and
//! off-frame `QueryBridge::{reset_session, reset_session_local, attach_realtime, detach_realtime}`
//! `SurfaceWaker` queuing.

use core::cell::RefCell;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::SurfaceId;
use nativeview_query::{
    default_tag_decoder, Clock, Entity, EntityId, EntityRecord, EntityStore, EntityValue, FieldMap,
    ManualClock, MemoryBroadcastBus, MemoryRealtimeSource, QueryClientConfig, QueryMode,
    QueryOptions, RealtimeBridgeConfig, RealtimeConnectionState, RealtimeRawEvent, Shared,
    SleepHandle,
};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{FlushMode, ReactiveRuntime, Signal};
use nativeview_rpc::Tag64;
use nativeview_test_support::text::live_texts;
use nativeview_view::{ReactiveSurface, Show, Text};

use crate::common::{pump_settled, ControlledTransport, GetItem};

#[derive(Default)]
struct PollSleepEntry {
    delay_ms: u32,
    done: bool,
    dropped: bool,
    waker: Option<Waker>,
}

#[derive(Clone, Default)]
struct ManualPollSleep {
    entries: Arc<Mutex<Vec<Arc<Mutex<PollSleepEntry>>>>>,
}

impl ManualPollSleep {
    fn handle(&self) -> SleepHandle {
        let entries = Arc::clone(&self.entries);
        SleepHandle::new(move |ms| {
            let entry = Arc::new(Mutex::new(PollSleepEntry {
                delay_ms: ms,
                done: false,
                dropped: false,
                waker: None,
            }));
            entries.lock().expect("lock").push(Arc::clone(&entry));
            Box::pin(ManualPollSleepFut { entry })
        })
    }

    fn delays(&self) -> Vec<u32> {
        self.entries
            .lock()
            .expect("lock")
            .iter()
            .map(|e| e.lock().expect("lock").delay_ms)
            .collect()
    }

    fn live_count(&self) -> usize {
        self.entries
            .lock()
            .expect("lock")
            .iter()
            .filter(|e| {
                let g = e.lock().expect("lock");
                !g.done && !g.dropped
            })
            .count()
    }

    fn complete_next_live(&self) -> bool {
        let next = self
            .entries
            .lock()
            .expect("lock")
            .iter()
            .find(|e| {
                let g = e.lock().expect("lock");
                !g.done && !g.dropped
            })
            .cloned();
        let Some(entry) = next else {
            return false;
        };
        let w = {
            let mut g = entry.lock().expect("lock");
            g.done = true;
            g.waker.take()
        };
        if let Some(w) = w {
            w.wake();
        }
        true
    }
}

struct ManualPollSleepFut {
    entry: Arc<Mutex<PollSleepEntry>>,
}

impl Future for ManualPollSleepFut {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut g = self.entry.lock().expect("lock");
        if g.done {
            Poll::Ready(())
        } else {
            g.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

impl Drop for ManualPollSleepFut {
    fn drop(&mut self) {
        let mut g = self.entry.lock().expect("lock");
        g.dropped = true;
        g.waker = None;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OffFrameItem {
    id: String,
    label: String,
}

impl Entity for OffFrameItem {
    const TABLE: &'static str = "off_frame_items";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }
}

impl EntityRecord for OffFrameItem {
    fn to_fields(&self) -> FieldMap {
        let mut m = BTreeMap::new();
        m.insert("label".to_owned(), EntityValue::Text(self.label.clone()));
        m
    }

    fn from_fields(id: &EntityId, fields: &FieldMap) -> Option<Self> {
        Some(Self {
            id: id.as_str().to_owned(),
            label: fields.get("label")?.as_str()?.to_owned(),
        })
    }
}

#[test]
fn poll_interval_ms_refetches_pauses_on_disable_clear_unmount_and_rapid_toggles() {
    assert_eq!(QueryOptions::default().poll_interval_ms, None);
    assert_eq!(QueryOptions::default().poll_interval_ms(Some(0)).poll_interval_ms, None);
    assert_eq!(
        QueryOptions::default().poll_interval_ms(Some(1_500)).poll_interval_ms,
        Some(1_500)
    );
    assert_eq!(
        QueryOptions::default()
            .poll_interval_ms(Some(1_500))
            .poll_interval_ms(None)
            .poll_interval_ms,
        None
    );

    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let sleep = ManualPollSleep::default();

    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let show_cap = Rc::clone(&show_slot);
    let q_slot: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let q_cap = Rc::clone(&q_slot);
    let client_mount = client.clone();
    let sleep_handle = sleep.handle();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *show_cap.borrow_mut() = Some(show);
        QueryClientProvider::new(client_mount, move || {
            let q_inner = Rc::clone(&q_cap);
            Show::new(show, move || {
                let q = use_query_with::<GetItem>(
                    1,
                    QueryOptions::default()
                        .stale_time_ms(60_000)
                        .poll_interval_ms(Some(1_000)),
                );
                *q_inner.borrow_mut() = Some(q);
                Text(move || {
                    q.data()
                        .map(|it| format!("POLL:{}", it.name))
                        .unwrap_or_else(|| "POLL:EMPTY".to_owned())
                })
            })
        })
        .sleep(sleep_handle)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let q = q_slot.borrow().expect("query handle");
    let show = show_slot.borrow().expect("show signal");

    assert_eq!(transport.call_count(), 1);
    assert_eq!(sleep.live_count(), 1, "exactly one active poll timer after mount");
    assert_eq!(sleep.delays(), vec![1_000]);
    assert!(live_texts(surface.store()).join("|").contains("POLL:Item#1v0"));

    // Tick 1: refetches even though stale_time_ms is 60s.
    transport.state.lock().expect("lock").version = 1;
    assert!(sleep.complete_next_live());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 2);
    assert_eq!(sleep.live_count(), 1, "poll loop re-arms strictly one timer");
    assert!(live_texts(surface.store()).join("|").contains("POLL:Item#1v1"));

    // Overlapping slow fetch: while a fetch is in flight, a poll tick does not pile up a second fetch.
    transport.state.lock().expect("lock").defer = true;
    transport.state.lock().expect("lock").version = 2;
    assert!(sleep.complete_next_live());
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| q.is_fetching()));
    assert_eq!(sleep.live_count(), 1);
    assert!(sleep.complete_next_live(), "tick during in-flight fetch must skip overlapping fetch");
    pump_settled(&mut surface, &mut frame);
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 3, "only one fetch ran across the overlapping tick");
    assert!(live_texts(surface.store()).join("|").contains("POLL:Item#1v2"));

    // Disabling pauses & cancels the timer immediately (0 live timers).
    surface.run_in_runtime(|| q.set_enabled(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 0, "disabling must cancel poll timer");

    // Rapid toggling must never leak extra timers.
    for _ in 0..10 {
        surface.run_in_runtime(|| {
            q.set_enabled(true);
            q.set_enabled(false);
        });
        pump_settled(&mut surface, &mut frame);
    }
    assert_eq!(sleep.live_count(), 0, "rapid toggle ending disabled must leave 0 live timers");
    // Updating `poll_interval_ms` while disabled must not arm a timer or dirty the surface.
    surface.run_in_runtime(|| {
        q.rebind(1, QueryOptions::default().stale_time_ms(60_000).enabled(false).poll_interval_ms(Some(750)));
    });
    assert!(!surface.has_dirty_work(), "disabled poll_interval_ms change must not fire rebind_trigger");
    assert_eq!(sleep.live_count(), 0);

    // Re-enabling arms strictly 1 live timer and resumes polling.
    surface.run_in_runtime(|| q.set_enabled(true));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 1);
    let calls_before_tick = transport.call_count();
    transport.state.lock().expect("lock").version = 3;
    assert!(sleep.complete_next_live());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), calls_before_tick + 1);
    assert!(live_texts(surface.store()).join("|").contains("POLL:Item#1v3"));

    // Dynamic rebind on the same key updating poll_interval_ms (1000 -> 250 -> None -> 500).
    surface.run_in_runtime(|| {
        q.rebind(
            1,
            QueryOptions::default()
                .stale_time_ms(60_000)
                .poll_interval_ms(Some(250)),
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 1);
    assert_eq!(sleep.delays().last().copied(), Some(250));

    surface.run_in_runtime(|| {
        q.rebind(
            1,
            QueryOptions::default()
                .stale_time_ms(60_000)
                .poll_interval_ms(None),
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 0, "rebind to poll_interval_ms(None) must cancel timer");

    surface.run_in_runtime(|| {
        q.rebind(
            1,
            QueryOptions::default()
                .stale_time_ms(60_000)
                .poll_interval_ms(Some(500)),
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 1);
    assert_eq!(sleep.delays().last().copied(), Some(500));

    // QueryClient::clear() cancels the pre-clear poll timer and resets it cleanly for the new epoch.
    transport.state.lock().expect("lock").version = 4;
    client.clear();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 1, "post-clear enabled query keeps strictly one fresh poll timer");
    assert!(live_texts(surface.store()).join("|").contains("POLL:Item#1v4"));

    // Unmounting cancels the poll timer cleanly with 0 live timers remaining.
    surface.run_in_runtime(|| show.set(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 0, "unmount must cancel poll timer");
    assert!(!sleep.complete_next_live());
}

#[test]
fn poll_interval_zero_literal_and_ssr_never_arm_timers() {
    let transport = ControlledTransport::new(false);
    let sleep = ManualPollSleep::default();

    // Direct struct literal `poll_interval_ms: Some(0)` must never arm a timer.
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, {
        let sleep_h = sleep.handle();
        move || {
            QueryClientProvider::new(client, || {
                let q = use_query_with::<GetItem>(
                    5,
                    QueryOptions {
                        poll_interval_ms: Some(0),
                        ..QueryOptions::default()
                    },
                );
                Text(move || q.data().map(|d| d.name.clone()).unwrap_or_default())
            })
            .sleep(sleep_h)
        }
    });
    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    assert!(sleep.delays().is_empty(), "Some(0) poll interval must arm 0 timers");

    // SSR mode must never arm a poll timer even when poll_interval_ms is positive.
    let ssr_sleep = ManualPollSleep::default();
    let ssr_client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig {
            mode: QueryMode::Ssr,
            ..QueryClientConfig::default()
        },
    );
    let mut ssr_surface = ReactiveSurface::new(SurfaceId::ROOT, {
        let sleep_h = ssr_sleep.handle();
        move || {
            QueryClientProvider::new(ssr_client, || {
                let q = use_query_with::<GetItem>(
                    6,
                    QueryOptions::default().poll_interval_ms(Some(500)),
                );
                Text(move || q.data().map(|d| d.name.clone()).unwrap_or_default())
            })
            .sleep(sleep_h)
        }
    });
    let mut ssr_frame = 0u64;
    pump_settled(&mut ssr_surface, &mut ssr_frame);
    assert!(ssr_sleep.delays().is_empty(), "SSR mode must arm 0 poll timers");
}

#[test]
fn off_frame_query_bridge_session_and_realtime_ops_queue_via_surface_waker() {
    let clock: Shared<dyn Clock> = Shared::new(ManualClock::new(1_000));
    let bus = Shared::new(MemoryBroadcastBus::new());

    let transport_a = ControlledTransport::new(false);
    let client_a = erased_query_client_with_clock(
        transport_a.clone(),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 101);

    let transport_b = ControlledTransport::new(false);
    let client_b = erased_query_client_with_clock(
        transport_b,
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 202);
    let peer_h = client_b
        .subscribe::<GetItem>(&99, QueryOptions::default().stale_time_ms(60_000))
        .expect("sub peer");
    client_b
        .set_query_data::<GetItem>(
            &99,
            crate::common::Item {
                id: 99,
                name: "PeerBefore".into(),
            },
        )
        .expect("seed peer");

    let sleep = ManualPollSleep::default();
    let bridge_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let bridge_cap = Rc::clone(&bridge_slot);
    let store_slot: Rc<RefCell<Option<EntityStore>>> = Rc::new(RefCell::new(None));
    let store_cap = Rc::clone(&store_slot);
    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let show_cap = Rc::clone(&show_slot);

    let sleep_h = sleep.handle();
    let client_mount = client_a.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *show_cap.borrow_mut() = Some(show);
        Show::new(show, move || {
            let bridge_cap = Rc::clone(&bridge_cap);
            let store_cap = Rc::clone(&store_cap);
            let sleep_h = sleep_h.clone();
            let client_mount = client_mount.clone();
            QueryClientProvider::new(client_mount, move || {
                *bridge_cap.borrow_mut() = Some(use_query_bridge());
                *store_cap.borrow_mut() = Some(use_entity_store());
                let q = use_query_with::<GetItem>(1, QueryOptions::default().stale_time_ms(60_000));
                let rt = use_realtime();
                let ent = use_entity::<OffFrameItem, _>(EntityId::new("e1"));
                Text(move || {
                    format!(
                        "Q={}|RT={:?}|E={}",
                        q.data().map(|d| d.name.clone()).unwrap_or_else(|| "NONE".into()),
                        rt.state(),
                        ent.get().map(|e| e.label.clone()).unwrap_or_else(|| "NONE".into())
                    )
                })
            })
            .sleep(sleep_h)
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let bridge = bridge_slot.borrow().clone().expect("bridge");
    let store = store_slot.borrow().clone().expect("entity store");
    let show = show_slot.borrow().expect("show");

    assert!(live_texts(surface.store())
        .join("|")
        .contains("Q=Item#1v0|RT=Disconnected|E=NONE"));

    // 1. Off-frame attach_realtime (OUTSIDE any ReactiveRuntime) with coalescing enabled.
    let src1 = Shared::new(MemoryRealtimeSource::new());
    let _rt1 = bridge.attach_realtime(
        Shared::clone(&src1) as Shared<dyn nativeview_query::RealtimeSource>,
        default_tag_decoder(),
        RealtimeBridgeConfig::default().with_coalesce_ms(100),
    );
    src1.set_state(RealtimeConnectionState::Connected);
    // Deliver a coalesced event while still off-frame -> must queue coalesce timer & wake cleanly.
    src1.emit_event(RealtimeRawEvent::new(
        "invalidate",
        format!("{:x}", Tag64::keyed("item", 1u64).raw()),
        None,
    ));
    pump_settled(&mut surface, &mut frame);
    assert!(
        live_texts(surface.store())
            .join("|")
            .contains("RT=Connected"),
        "off-frame attach_realtime must notify use_realtime on next drain: {:?}",
        live_texts(surface.store())
    );
    assert_eq!(sleep.live_count(), 1, "coalesce timer armed on drain after off-frame attach");

    // 2. Off-frame detach_realtime (OUTSIDE any ReactiveRuntime) must cancel the coalesce timer
    //    on next drain and notify use_realtime observers!
    bridge.detach_realtime();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        sleep.live_count(),
        0,
        "off-frame detach_realtime must cancel pending coalesce timer on drain"
    );
    assert!(
        live_texts(surface.store())
            .join("|")
            .contains("RT=Disconnected"),
        "off-frame detach_realtime must notify use_realtime: {:?}",
        live_texts(surface.store())
    );

    // 3. Off-frame reset_session_local (OUTSIDE any ReactiveRuntime) clears local query + entity
    //    store and notifies UI without broadcasting ClearAll to peer tab B.
    store.upsert(OffFrameItem {
        id: "e1".into(),
        label: "AliceEntity".into(),
    });
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store()).join("|").contains("E=AliceEntity"));

    transport_a.state.lock().expect("lock").defer = true;
    transport_a.state.lock().expect("lock").version = 2;
    bridge.reset_session_local();
    // Peer tab B still has its seeded data because reset_session_local does not broadcast!
    assert_eq!(
        client_b.read::<GetItem>(peer_h).data.expect("peer kept").name,
        "PeerBefore"
    );
    pump_settled(&mut surface, &mut frame);
    assert!(
        live_texts(surface.store())
            .join("|")
            .contains("Q=NONE|RT=Disconnected|E=NONE"),
        "off-frame reset_session_local must wipe query & entity UI: {:?}",
        live_texts(surface.store())
    );
    transport_a.release();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store()).join("|").contains("Q=Item#1v2"));

    // 4. Off-frame reset_session from INSIDE a FOREIGN ReactiveRuntime (wrong runtime on same thread!)
    //    must also queue via SurfaceWaker without panicking and broadcast ClearAll to peer tab B!
    let src2 = Shared::new(MemoryRealtimeSource::new());
    let _rt2 = bridge.attach_realtime(
        Shared::clone(&src2) as Shared<dyn nativeview_query::RealtimeSource>,
        default_tag_decoder(),
        RealtimeBridgeConfig::default(),
    );
    src2.set_state(RealtimeConnectionState::Connected);
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store()).join("|").contains("RT=Connected"));

    transport_a.state.lock().expect("lock").defer = true;
    transport_a.state.lock().expect("lock").version = 3;
    let foreign_rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    foreign_rt.run(|| {
        bridge.reset_session();
    });
    // Broadcast reached peer tab B immediately.
    assert!(
        client_b.read::<GetItem>(peer_h).data.is_none(),
        "off-frame reset_session must broadcast ClearAll to sync peers"
    );
    pump_settled(&mut surface, &mut frame);
    assert!(
        live_texts(surface.store())
            .join("|")
            .contains("Q=NONE|RT=Disconnected|E=NONE"),
        "foreign-runtime reset_session must update owning surface on drain: {:?}",
        live_texts(surface.store())
    );
    transport_a.release();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store()).join("|").contains("Q=Item#1v3"));

    // 5. Off-frame calls after provider unmount must be safe no-ops (zero panics).
    surface.run_in_runtime(|| show.set(false));
    pump_settled(&mut surface, &mut frame);
    bridge.detach_realtime();
    bridge.reset_session_local();
    bridge.reset_session();
    let _ = bridge.attach_realtime(
        Shared::new(MemoryRealtimeSource::new()) as Shared<dyn nativeview_query::RealtimeSource>,
        default_tag_decoder(),
        RealtimeBridgeConfig::default(),
    );
    let _ = Tag64::of("noop");
}

#[test]
fn infinite_query_poll_interval_refetches_and_cancels_on_disable_and_unmount() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let sleep = ManualPollSleep::default();
    let show_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let show_cap = Rc::clone(&show_slot);
    let iq_slot: Rc<RefCell<Option<UseInfiniteQuery<GetItem, String, u64>>>> =
        Rc::new(RefCell::new(None));
    let iq_cap = Rc::clone(&iq_slot);

    let sleep_h = sleep.handle();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *show_cap.borrow_mut() = Some(show);
        QueryClientProvider::new(client, move || {
            let iq_inner = Rc::clone(&iq_cap);
            Show::new(show, move || {
                let iq = use_infinite_query_with::<GetItem, String, u64>(
                    InfiniteQueryOptions::default()
                        .query_options(QueryOptions::default().poll_interval_ms(Some(750))),
                    None,
                    |c| c.unwrap_or(1),
                    |it| InfinitePage::new(None, vec![it.name.clone()], None),
                );
                *iq_inner.borrow_mut() = Some(iq);
                Text(move || iq.items().join(","))
            })
        })
        .sleep(sleep_h)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let iq = iq_slot.borrow().expect("infinite handle");
    let show = show_slot.borrow().expect("show");

    assert_eq!(transport.call_count(), 1);
    assert_eq!(sleep.live_count(), 1);
    assert!(live_texts(surface.store()).join("|").contains("Item#1v0"));

    transport.state.lock().expect("lock").version = 1;
    assert!(sleep.complete_next_live());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 2);
    assert_eq!(sleep.live_count(), 1);
    assert!(live_texts(surface.store()).join("|").contains("Item#1v1"));

    surface.run_in_runtime(|| iq.set_enabled(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 0);

    surface.run_in_runtime(|| iq.set_enabled(true));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 1);

    surface.run_in_runtime(|| show.set(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(sleep.live_count(), 0);
}
