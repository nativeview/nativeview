//! TDD integration tests for `QueryClient::clear()` UI synchronization and dependent queries
//! (`QueryOptions::enabled`, `use_query_option`, `UseQuery::dependent`, `UseQuery::with_enabled`,
//! `UseInfiniteQuery::with_enabled`, `QuerySuspense` non-deadlock, and `CountingAlloc` zero-alloc
//! + zero-leak guards).

use core::cell::RefCell;
use core::task::Waker;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_query::{
    InfinitePage, InfiniteQueryOptions, ManualClock, QueryClientConfig, QueryOptions, Shared,
};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{try_use_context, Signal};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, RpcCodec, Tag64, Transport,
    TransportError,
};
use nativeview_test_support::count_allocs;
use nativeview_view::{ReactiveSurface, Text};

use super::common::{new_web_backend, pump_settled, ControlledTransport, GetItem, Item};

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct FeedPageWire {
    #[n(0)]
    cursor: Option<u32>,
    #[n(1)]
    items: Vec<String>,
    #[n(2)]
    next_cursor: Option<u32>,
}

procedures! {
    query ListFeed = "dep.v1.Feed/List" (Option<u32>) -> FeedPageWire, (),
        tags |_cur, sink| {
            sink.push(Tag64::of("dep.feed"));
        };
}

#[derive(Clone, Default)]
struct FeedTransport {
    state: Arc<Mutex<FeedState>>,
}

#[derive(Default)]
struct FeedState {
    defer: bool,
    calls: usize,
    prefix: String,
    wakers: Vec<Waker>,
}

impl FeedTransport {
    fn new(prefix: &str, defer: bool) -> Self {
        let t = Self::default();
        {
            let mut g = t.state.lock().expect("feed transport lock");
            g.prefix = prefix.to_owned();
            g.defer = defer;
        }
        t
    }

    fn set_defer(&self, defer: bool) {
        let wakers = {
            let mut g = self.state.lock().expect("feed transport lock");
            g.defer = defer;
            if !defer {
                core::mem::take(&mut g.wakers)
            } else {
                Vec::new()
            }
        };
        for w in wakers {
            w.wake();
        }
    }

    fn call_count(&self) -> usize {
        self.state.lock().expect("feed transport lock").calls
    }
}

impl Transport for FeedTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            core::future::poll_fn(|cx| {
                let mut g = state.lock().expect("feed transport lock");
                if g.defer {
                    g.wakers.push(cx.waker().clone());
                    core::task::Poll::Pending
                } else {
                    core::task::Poll::Ready(())
                }
            })
            .await;

            let cur: Option<u32> = CborCodec::default()
                .decode_bounded(&req.body)
                .expect("decode cursor");
            let (prefix, page_idx) = {
                let mut g = state.lock().expect("feed transport lock");
                g.calls += 1;
                (g.prefix.clone(), cur.unwrap_or(0))
            };
            let wire = FeedPageWire {
                cursor: cur,
                items: vec![format!("{prefix}-p{page_idx}")],
                next_cursor: (page_idx < 3).then_some(page_idx + 1),
            };
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(&wire, &mut body)
                .expect("encode feed page");
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: Bytes::from(body),
            })
        })
    }
}

#[test]
fn clear_wipes_mounted_use_query_previous_data_cancels_in_flight_and_resets_infinite() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    // Seed an inactive cached entry #99 that must be evicted on clear().
    let inactive_h = client
        .subscribe::<GetItem>(&99, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client
        .set_query_data::<GetItem>(
            &99,
            Item {
                id: 99,
                name: "AliceInactive".into(),
            },
        )
        .unwrap();
    client.unsubscribe(inactive_h);

    let q_keep_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let q_inflight_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let qb1 = Rc::clone(&q_keep_box);
    let qb2 = Rc::clone(&q_inflight_box);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q_keep = use_query_with::<GetItem>(
                1,
                QueryOptions::default()
                    .stale_time_ms(60_000)
                    .keep_previous_data(true),
            );
            let q_inflight =
                use_query_with::<GetItem>(3, QueryOptions::default().enabled(false));
            *qb1.borrow_mut() = Some(q_keep);
            *qb2.borrow_mut() = Some(q_inflight);
            Text(move || {
                q_keep
                    .data()
                    .map(|it| format!("KEEP:{}", it.name))
                    .unwrap_or_else(|| "KEEP:NONE".to_owned())
            })
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let q_keep = q_keep_box.borrow().unwrap();
    let q_inflight = q_inflight_box.borrow().unwrap();

    // Load key 1 then rebind to key 2 while deferred so `previous_data` holds Alice's Item#1!
    assert_eq!(
        surface.run_in_runtime(|| q_keep.data().unwrap().name.clone()),
        "Item#1v0"
    );
    transport.state.lock().unwrap().defer = true;
    surface.run_in_runtime(|| {
        q_keep.rebind(
            2,
            QueryOptions::default()
                .stale_time_ms(60_000)
                .keep_previous_data(true),
        );
        q_inflight.set_enabled(true);
    });
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| q_keep.is_placeholder_data()));
    assert_eq!(
        surface.run_in_runtime(|| q_keep.data().unwrap().name.clone()),
        "Item#1v0"
    );
    assert!(surface.run_in_runtime(|| q_inflight.is_fetching()));

    // Now simulate user switch to User B (version=2) while transport is still deferred, then clear()!
    transport.state.lock().unwrap().version = 2;
    client.clear();

    // SYNCHRONOUSLY before reconcile: zero pre-clear data, zero placeholder data, inactive evicted!
    assert!(client.read::<GetItem>(inactive_h).data.is_none());
    assert!(surface.run_in_runtime(|| q_keep.snapshot().data.is_none()));
    assert!(surface.run_in_runtime(|| q_keep.data().is_none()));
    assert!(surface.run_in_runtime(|| !q_keep.is_placeholder_data()));
    assert!(surface.run_in_runtime(|| q_inflight.snapshot().data.is_none()));

    // First reconcile cancels pre-clear tasks and renders KEEP:NONE (never leaking Item#1v0!)
    // while spawning post-clear refetches for mounted enabled queries.
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit after clear");
    let html = web.render_html(surface.store());
    assert!(html.contains("KEEP:NONE"), "{html}");
    assert!(!html.contains("Item#1v0"), "pre-clear data leaked: {html}");

    // Release deferred transport: pre-clear responses are discarded, and mounted enabled queries
    // AUTOMATICALLY land User B's fresh data (v2) with NO manual `.refetch()` call!
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        surface.run_in_runtime(|| q_keep.data().unwrap().name.clone()),
        "Item#2v2"
    );
    assert_eq!(
        surface.run_in_runtime(|| q_inflight.data().unwrap().name.clone()),
        "Item#3v2"
    );

    // Also verify UseInfiniteQuery resets pages immediately on client.clear(), discards pre-clear
    // page 1, and AUTOMATICALLY reloads User B's page 0 (`Bob-p0`) with NO manual call!
    let feed_transport = FeedTransport::new("Alice", false);
    let feed_client = erased_query_client_with_clock(
        feed_transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let iq_box: Rc<RefCell<Option<UseInfiniteQuery<ListFeed, String, u32>>>> =
        Rc::new(RefCell::new(None));
    let iqb = Rc::clone(&iq_box);
    let fc_mount = feed_client.clone();
    let mut feed_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(fc_mount, move || {
            let iq = use_infinite_query::<ListFeed, String, u32>(
                |cur| cur,
                |w| InfinitePage::new(w.cursor, w.items.clone(), w.next_cursor),
            );
            *iqb.borrow_mut() = Some(iq);
            Text(move || format!("PAGES:{}", iq.page_count()))
        })
    });
    let mut feed_frame = 0u64;
    pump_settled(&mut feed_surface, &mut feed_frame);
    let iq = iq_box.borrow().unwrap();
    assert_eq!(feed_surface.run_in_runtime(|| iq.page_count()), 1);
    assert_eq!(feed_surface.run_in_runtime(|| iq.items()), vec!["Alice-p0"]);

    // Defer page 1 fetch, switch server to Bob, call clear() -> 0 pages synchronously, then
    // auto-reloads Bob-p0 with zero Alice items surviving!
    feed_transport.set_defer(true);
    feed_surface.run_in_runtime(|| iq.fetch_next_page());
    pump_settled(&mut feed_surface, &mut feed_frame);
    assert!(feed_surface.run_in_runtime(|| iq.is_fetching()));

    feed_transport.state.lock().unwrap().prefix = "Bob".to_owned();
    feed_client.clear();
    assert_eq!(feed_surface.run_in_runtime(|| iq.page_count()), 0);
    assert!(feed_surface.run_in_runtime(|| !iq.is_fetching()));

    feed_transport.set_defer(false);
    pump_settled(&mut feed_surface, &mut feed_frame);
    assert_eq!(feed_surface.run_in_runtime(|| iq.page_count()), 1);
    assert_eq!(feed_surface.run_in_runtime(|| iq.items()), vec!["Bob-p0"]);
}

#[test]
fn dependent_query_disabled_on_mount_rebinds_without_fetch_and_handles_enable_toggles() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let q_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let qb = Rc::clone(&q_box);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_with::<GetItem>(
                1,
                QueryOptions::default()
                    .stale_time_ms(60_000)
                    .enabled(false),
            );
            *qb.borrow_mut() = Some(q);
            Text(move || {
                q.data()
                    .map(|it| it.name.clone())
                    .unwrap_or_else(|| "IDLE".to_owned())
            })
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let q = q_box.borrow().unwrap();

    // 1. Disabled on mount -> 0 fetches!
    assert_eq!(transport.call_count(), 0);
    assert!(surface.run_in_runtime(|| !q.is_enabled()));
    assert!(surface.run_in_runtime(|| q.data().is_none()));
    assert!(surface.run_in_runtime(|| !q.is_fetching()));

    // 2. Args change while disabled -> 0 fetches!
    for next_id in [2u64, 3u64, 4u64] {
        surface.run_in_runtime(|| {
            q.rebind(
                next_id,
                QueryOptions::default()
                    .stale_time_ms(60_000)
                    .enabled(false),
            );
        });
        pump_settled(&mut surface, &mut frame);
        assert_eq!(transport.call_count(), 0);
    }

    // 3. Flip false -> true -> exactly 1 fetch with latest args (id == 4)!
    surface.run_in_runtime(|| q.set_enabled(true));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
    assert!(surface.run_in_runtime(|| q.is_enabled()));
    assert_eq!(
        surface.run_in_runtime(|| q.data().unwrap().id),
        4
    );

    // 4. Flip true -> false while a new key fetch is IN FLIGHT -> cancels task & ignores response!
    transport.state.lock().unwrap().defer = true;
    surface.run_in_runtime(|| {
        q.rebind(5, QueryOptions::default().stale_time_ms(60_000).enabled(true));
    });
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| q.is_fetching()));

    surface.run_in_runtime(|| q.set_enabled(false));
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| !q.is_fetching()));

    // Release deferred transport and invalidate tag while disabled -> 0 commits, 0 refetches!
    transport.release();
    let calls_before_inv = transport.call_count();
    let _ = client.invalidate_tags(&[Tag64::keyed("item", 5)]);
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), calls_before_inv);
    assert!(surface.run_in_runtime(|| q.data().is_none()));

    // 5. Flip false -> true again -> fetches key 5 cleanly!
    surface.run_in_runtime(|| {
        q.rebind(5, QueryOptions::default().stale_time_ms(60_000).enabled(true));
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), calls_before_inv + 1);
    assert_eq!(surface.run_in_runtime(|| q.data().unwrap().id), 5);
}

#[test]
fn reactive_dependent_query_option_args_enabled_prop_and_suspense_never_deadlock() {
    let transport = ControlledTransport::new(true);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let bridge_box: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let parent_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let child_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let gated_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let ready_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let opt_sig_box: Rc<RefCell<Option<Signal<Option<u64>>>>> = Rc::new(RefCell::new(None));

    let bb = Rc::clone(&bridge_box);
    let pb = Rc::clone(&parent_box);
    let cb = Rc::clone(&child_box);
    let gb = Rc::clone(&gated_box);
    let rb = Rc::clone(&ready_box);
    let ob = Rc::clone(&opt_sig_box);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            *bb.borrow_mut() = try_use_context::<QueryBridge>();
            let ready = Signal::new(false);
            let opt_sig = Signal::new(None::<u64>);
            *rb.borrow_mut() = Some(ready);
            *ob.borrow_mut() = Some(opt_sig);

            let parent = use_query_with::<GetItem>(10, QueryOptions::default().stale_time_ms(60_000));
            let child = UseQuery::<GetItem>::dependent(
                move || parent.data().map(|it| it.id + 100),
                QueryOptions::default().stale_time_ms(60_000),
            );
            let gated = UseQuery::<GetItem>::with_enabled(
                50,
                ready,
                QueryOptions::default().stale_time_ms(60_000),
            );
            let _opt_driven = use_dependent_query::<GetItem, _>(
                opt_sig,
                QueryOptions::default().stale_time_ms(60_000),
            );

            *pb.borrow_mut() = Some(parent);
            *cb.borrow_mut() = Some(child);
            *gb.borrow_mut() = Some(gated);

            // Disabled query inside QuerySuspense MUST NOT deadlock fallback!
            QuerySuspense::new(
                move || {
                    let rendered = gated.suspend().map(|it| it.name.clone());
                    Text(rendered.unwrap_or_else(|| "GATED_IDLE".to_owned()))
                },
                || Text("GATED_SUSPENDED"),
            )
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let bridge = bridge_box.borrow().clone().unwrap();
    let child = child_box.borrow().unwrap();
    let gated = gated_box.borrow().unwrap();
    let ready = ready_box.borrow().unwrap();
    let opt_sig = opt_sig_box.borrow().unwrap();

    // While parent is still deferred, child is unbound (None -> 0 slots) and gated is disabled!
    assert_eq!(bridge.live_trigger_count(), 2); // parent (10) + gated (50); child & opt_driven are None!
    assert!(surface.run_in_runtime(|| !child.is_enabled()));
    assert!(surface.run_in_runtime(|| !gated.is_enabled()));

    // QuerySuspense is NOT stuck on fallback while `gated` is disabled!
    surface.commit_to(FrameId(frame), &mut web).unwrap();
    let html_idle = web.render_html(surface.store());
    assert!(html_idle.contains("GATED_IDLE"), "{html_idle}");
    assert!(!html_idle.contains("GATED_SUSPENDED"), "{html_idle}");

    // Release transport: parent resolves -> child auto-binds id=110 and fetches -> gated still idle!
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 2); // parent(10) + child(110)
    assert_eq!(surface.run_in_runtime(|| child.data().unwrap().id), 110);
    assert!(surface.run_in_runtime(|| gated.data().is_none()));

    // Flip `ready = true` -> gated fetches Item#50 and renders through QuerySuspense!
    surface.run_in_runtime(|| ready.set(true));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 3);
    assert_eq!(surface.run_in_runtime(|| gated.data().unwrap().id), 50);

    // Cycle `opt_sig`: None -> Some(70) -> Some(71) -> None -> zero leaked triggers!
    let base_triggers = bridge.live_trigger_count();
    surface.run_in_runtime(|| opt_sig.set(Some(70)));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(bridge.live_trigger_count(), base_triggers + 1);
    surface.run_in_runtime(|| opt_sig.set(Some(71)));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(bridge.live_trigger_count(), base_triggers + 1);
    surface.run_in_runtime(|| opt_sig.set(None));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(bridge.live_trigger_count(), base_triggers);
}

#[test]
fn infinite_query_enabled_flag_gates_mount_fetch_and_cancels_on_disable() {
    let transport = FeedTransport::new("Feed", false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let ready_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let iq_box: Rc<RefCell<Option<UseInfiniteQuery<ListFeed, String, u32>>>> =
        Rc::new(RefCell::new(None));
    let rb = Rc::clone(&ready_box);
    let iqb = Rc::clone(&iq_box);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let ready = Signal::new(false);
            *rb.borrow_mut() = Some(ready);
            let iq = UseInfiniteQuery::<ListFeed, String, u32>::with_enabled(
                InfiniteQueryOptions::default(),
                None,
                ready,
                |cur| cur,
                |w| InfinitePage::new(w.cursor, w.items.clone(), w.next_cursor),
            );
            *iqb.borrow_mut() = Some(iq);
            Text(move || format!("N:{}", iq.page_count()))
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let ready = ready_box.borrow().unwrap();
    let iq = iq_box.borrow().unwrap();

    // Disabled on mount -> 0 fetches!
    assert_eq!(transport.call_count(), 0);
    assert!(surface.run_in_runtime(|| !iq.is_enabled()));
    assert_eq!(surface.run_in_runtime(|| iq.page_count()), 0);

    // Flip false -> true -> fetches initial page immediately!
    surface.run_in_runtime(|| ready.set(true));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
    assert_eq!(surface.run_in_runtime(|| iq.page_count()), 1);

    // Start deferred page 1 fetch, then flip true -> false -> cancels in-flight & pauses invalidations!
    transport.set_defer(true);
    surface.run_in_runtime(|| iq.fetch_next_page());
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| iq.is_fetching()));

    surface.run_in_runtime(|| ready.set(false));
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| !iq.is_fetching()));

    transport.set_defer(false);
    let calls_before_inv = transport.call_count();
    let _ = client.invalidate_tags(&[Tag64::of("dep.feed")]);
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), calls_before_inv);
    assert_eq!(surface.run_in_runtime(|| iq.page_count()), 1);
}

#[test]
fn disabled_and_unbound_reads_are_zero_alloc_and_rebind_cycles_leak_zero_slots() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let bridge_box: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let unbound_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let disabled_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let bb = Rc::clone(&bridge_box);
    let ub = Rc::clone(&unbound_box);
    let db = Rc::clone(&disabled_box);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            *bb.borrow_mut() = try_use_context::<QueryBridge>();
            let unbound = use_query_option::<GetItem>(None, QueryOptions::default());
            let disabled =
                use_query_with::<GetItem>(1, QueryOptions::default().enabled(false));
            *ub.borrow_mut() = Some(unbound);
            *db.borrow_mut() = Some(disabled);
            Text("ZERO_ALLOC_DEP")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let bridge = bridge_box.borrow().clone().unwrap();
    let unbound = unbound_box.borrow().unwrap();
    let disabled = disabled_box.borrow().unwrap();

    // Warm reads.
    surface.run_in_runtime(|| {
        let _ = unbound.snapshot();
        let _ = unbound.data();
        let _ = unbound.is_enabled();
        let _ = disabled.snapshot();
        let _ = disabled.data();
        let _ = disabled.is_enabled();
    });

    let (_, probe) = count_allocs(|| black_box(vec![1u8; 32]));
    assert!(probe >= 1);

    let (_, allocs) = surface.run_in_runtime(|| {
        count_allocs(|| {
            for _ in 0..200 {
                black_box(unbound.snapshot().data.is_none());
                black_box(unbound.data().is_none());
                black_box(unbound.is_enabled());
                black_box(disabled.snapshot().data.is_none());
                black_box(disabled.data().is_none());
                black_box(disabled.is_enabled());
            }
        })
    });
    assert_eq!(
        allocs, 0,
        "unbound/disabled UseQuery reads must perform 0 heap allocations (saw {allocs})"
    );

    // 25 None <-> Some(k) rebind cycles while disabled must leak 0 triggers and 0 active slots!
    let base_trigger_slots = surface.runtime().trigger_slot_count();
    for k in 10..35u64 {
        surface.run_in_runtime(|| {
            unbound.rebind_option(Some(k), QueryOptions::default().enabled(false));
        });
        pump_settled(&mut surface, &mut frame);
        assert_eq!(bridge.live_trigger_count(), 2);
        surface.run_in_runtime(|| {
            unbound.rebind_option(None, QueryOptions::default().enabled(false));
        });
        pump_settled(&mut surface, &mut frame);
        assert_eq!(bridge.live_trigger_count(), 1);
    }
    assert!(surface.runtime().trigger_slot_count() <= base_trigger_slots + 2);
    assert_eq!(client.active_slot_count(), 1);
}
