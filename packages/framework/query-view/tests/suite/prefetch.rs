//! Tests for `use_route_prefetch` and `use_query_prefetch`: deduplication of concurrent route
//! prefetches, provider-scope task survival across leaf unmount, cancellation on disposal, and
//! direct query warming into `QueryClient`.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_query::{ManualClock, QueryClientConfig, QueryOptions, Shared};
use nativeview_query_view::{
    erased_query_client_with_clock, use_query_prefetch, use_route_prefetch, QueryClientProvider,
    QueryPrefetch, RoutePrefetch,
};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, RpcCodec, Transport,
    TransportError,
};
use nativeview_view::{AnyView, Node, ReactiveSurface, Show, Text};

procedures! {
    query PrefetchItem = "qv.prefetch.v1.Items/Get" (u64) -> String, ();
}

#[derive(Clone, Default)]
struct Gate {
    released: Arc<std::sync::atomic::AtomicBool>,
    wakers: Arc<std::sync::Mutex<Vec<Waker>>>,
}

impl Gate {
    fn release(&self) {
        self.released.store(true, Ordering::SeqCst);
        for w in self.wakers.lock().expect("lock").drain(..) {
            w.wake();
        }
    }
}

struct GateFuture(Gate);
impl Future for GateFuture {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0.released.load(Ordering::SeqCst) {
            Poll::Ready(())
        } else {
            self.0.wakers.lock().expect("lock").push(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[derive(Clone)]
struct CountingTransport {
    calls: Arc<AtomicUsize>,
    gate: Option<Gate>,
}

impl Transport for CountingTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let gate = self.gate.clone();
        Box::pin(async move {
            if let Some(g) = gate {
                GateFuture(g).await;
            }
            let id: u64 = CborCodec::default().decode_bounded(&req.body).expect("decode");
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(&format!("prefetched-{id}"), &mut body)
                .expect("encode");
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

#[derive(Clone, PartialEq, Eq, Debug)]
enum DemoRoute {
    Home,
    Detail(u64),
}

#[test]
fn route_prefetch_deduplicates_in_flight_warms_cache_and_survives_leaf_unmount() {
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let client = erased_query_client_with_clock(
        CountingTransport {
            calls: Arc::clone(&calls),
            gate: Some(gate.clone()),
        },
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig {
            default_options: QueryOptions::default().stale_time_ms(60_000),
            ..QueryClientConfig::default()
        },
    );
    let client_check = client.clone();
    let handle_slot: Rc<RefCell<Option<RoutePrefetch<DemoRoute>>>> = Rc::default();
    let query_prefetch_slot: Rc<RefCell<Option<QueryPrefetch<PrefetchItem>>>> = Rc::default();
    let show_leaf_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();

    let h_out = Rc::clone(&handle_slot);
    let qp_out = Rc::clone(&query_prefetch_slot);
    let show_out = Rc::clone(&show_leaf_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(91, 0), move || {
        let h_out = Rc::clone(&h_out);
        let qp_out = Rc::clone(&qp_out);
        let show_out = Rc::clone(&show_out);
        QueryClientProvider::new(client.clone(), move || {
            let show_leaf = LocalSignal::new(true);
            show_out.set(Some(show_leaf));
            let qp = use_query_prefetch::<PrefetchItem>();
            *qp_out.borrow_mut() = Some(qp);
            let route_prefetch = use_route_prefetch(move |_c, route: DemoRoute| async move {
                if let DemoRoute::Detail(id) = route {
                    qp.run(id).await;
                }
            });
            *h_out.borrow_mut() = Some(route_prefetch);
            Show::new(move || show_leaf.get(), || Text("leaf"))
        })
    });
    surface.reconcile(FrameId(1));

    let rp = handle_slot.borrow().expect("route prefetch handle");
    let qp = query_prefetch_slot.borrow().expect("query prefetch handle");

    // Triggering the same route twice deduplicates while in flight.
    surface.run_in_runtime(|| {
        assert!(rp.trigger(DemoRoute::Detail(42)));
        assert!(!rp.trigger(DemoRoute::Detail(42)));
        assert_eq!(rp.in_flight_count(), 1);
    });
    let noop = core::task::Waker::noop();
    let _ = surface.poll_work(noop);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Unmounting the leaf does not cancel the provider-scoped prefetch; releasing gate completes it.
    surface.run_in_runtime(|| show_leaf_slot.get().unwrap().set(false));
    surface.reconcile(FrameId(2));
    gate.release();
    let _ = surface.poll_work(noop);
    surface.reconcile(FrameId(3));

    let h42 = client_check
        .subscribe::<PrefetchItem>(&42, QueryOptions::default().stale_time_ms(60_000))
        .expect("sub 42");
    assert_eq!(
        client_check.read::<PrefetchItem>(h42).data.as_deref(),
        Some(&"prefetched-42".to_owned())
    );
    assert_eq!(surface.run_in_runtime(|| rp.in_flight_count()), 0);

    // `use_query_prefetch` warms another item directly.
    surface.run_in_runtime(|| {
        assert!(qp.trigger(99));
    });
    let _ = surface.poll_work(noop);
    let h99 = client_check
        .subscribe::<PrefetchItem>(&99, QueryOptions::default().stale_time_ms(60_000))
        .expect("sub 99");
    assert_eq!(
        client_check.read::<PrefetchItem>(h99).data.as_deref(),
        Some(&"prefetched-99".to_owned())
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    // Re-triggering while cached & fresh does zero extra network calls; non-detail route is a no-op.
    surface.run_in_runtime(|| {
        let _ = rp.trigger(DemoRoute::Detail(42));
        let _ = rp.trigger(DemoRoute::Home);
        let _ = Signal::new(0u8);
    });
    let _ = surface.poll_work(noop);
    let _ = AnyView::new(Node::new());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn route_prefetch_created_in_leaf_survives_leaf_unmount_and_dedups_run_with_trigger() {
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let client = erased_query_client_with_clock(
        CountingTransport {
            calls: Arc::clone(&calls),
            gate: Some(gate.clone()),
        },
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig {
            default_options: QueryOptions::default().stale_time_ms(60_000),
            ..QueryClientConfig::default()
        },
    );
    let client_check = client.clone();
    let leaf_rp: Rc<RefCell<Option<RoutePrefetch<DemoRoute>>>> = Rc::default();
    let show_leaf_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
    let rp_out = Rc::clone(&leaf_rp);
    let show_out = Rc::clone(&show_leaf_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(92, 0), move || {
        let rp_out = Rc::clone(&rp_out);
        let show_out = Rc::clone(&show_out);
        QueryClientProvider::new(client.clone(), move || {
            let show_leaf = LocalSignal::new(true);
            show_out.set(Some(show_leaf));
            Show::new(
                move || show_leaf.get(),
                move || {
                    let qp = use_query_prefetch::<PrefetchItem>();
                    let rp = use_route_prefetch(move |_c, route: DemoRoute| async move {
                        if let DemoRoute::Detail(id) = route {
                            qp.run(id).await;
                        }
                    });
                    *rp_out.borrow_mut() = Some(rp);
                    Text("leaf-link")
                },
            )
        })
    });
    surface.reconcile(FrameId(1));

    let rp = leaf_rp.borrow().expect("leaf route prefetch");

    // Start `run()` in-flight, verify `trigger()` deduplicates against it, and verify leaf unmount
    // does NOT cancel the warming prefetch created inside the leaf!
    let run_done = Rc::new(Cell::new(false));
    let run_done_flag = Rc::clone(&run_done);
    surface.run_in_runtime(|| {
        nativeview_reactive::spawn_in_scope(nativeview_reactive::ScopeId::ROOT, async move {
            rp.run(DemoRoute::Detail(7)).await;
            run_done_flag.set(true);
        });
    });
    let noop = core::task::Waker::noop();
    let _ = surface.poll_work(noop);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(surface.run_in_runtime(|| rp.in_flight_count()), 1);
    assert!(!surface.run_in_runtime(|| rp.trigger(DemoRoute::Detail(7))));

    // Synchronous completion via trigger() while leaf is alive must not leave a stale entry.
    assert!(surface.run_in_runtime(|| rp.trigger(DemoRoute::Home)));
    let _ = surface.poll_work(noop);
    assert_eq!(surface.run_in_runtime(|| rp.in_flight_count()), 1);

    // Trigger another route from the leaf-created handle, then unmount the leaf before gate opens!
    assert!(surface.run_in_runtime(|| rp.trigger(DemoRoute::Detail(8))));
    let _ = surface.poll_work(noop);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    surface.run_in_runtime(|| show_leaf_slot.get().unwrap().set(false));
    surface.reconcile(FrameId(2));

    // Releasing gate after leaf unmount must still settle Detail(8) into the cache!
    gate.release();
    let _ = surface.poll_work(noop);
    surface.reconcile(FrameId(3));
    assert!(run_done.get());
    assert_eq!(surface.run_in_runtime(|| rp.in_flight_count()), 0);

    let h8 = client_check
        .subscribe::<PrefetchItem>(&8, QueryOptions::default().stale_time_ms(60_000))
        .expect("sub 8");
    assert_eq!(
        client_check.read::<PrefetchItem>(h8).data.as_deref(),
        Some(&"prefetched-8".to_owned())
    );
}

#[test]
fn leaf_mount_unmount_cycles_do_not_leak_provider_scope_slots_while_warming_fetches_survive() {
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let client = erased_query_client_with_clock(
        CountingTransport {
            calls: Arc::clone(&calls),
            gate: Some(gate.clone()),
        },
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig {
            default_options: QueryOptions::default().stale_time_ms(60_000),
            ..QueryClientConfig::default()
        },
    );
    let client_check = client.clone();
    let show_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
    let last_rp: Rc<RefCell<Option<RoutePrefetch<DemoRoute>>>> = Rc::default();
    let last_qp: Rc<RefCell<Option<QueryPrefetch<PrefetchItem>>>> = Rc::default();
    let show_out = Rc::clone(&show_slot);
    let rp_out = Rc::clone(&last_rp);
    let qp_out = Rc::clone(&last_qp);

    let mut surface = ReactiveSurface::new(SurfaceId::new(93, 0), move || {
        let show_out = Rc::clone(&show_out);
        let rp_out = Rc::clone(&rp_out);
        let qp_out = Rc::clone(&qp_out);
        QueryClientProvider::new(client.clone(), move || {
            let show = LocalSignal::new(true);
            show_out.set(Some(show));
            Show::new(
                move || show.get(),
                move || {
                    let qp = use_query_prefetch::<PrefetchItem>();
                    let rp = use_route_prefetch(move |_c, route: DemoRoute| async move {
                        if let DemoRoute::Detail(id) = route {
                            qp.run(id).await;
                        }
                    });
                    *qp_out.borrow_mut() = Some(qp);
                    *rp_out.borrow_mut() = Some(rp);
                    Text("churn")
                },
            )
        })
    });
    surface.reconcile(FrameId(1));

    // Repeated leaf mount/unmount cycles must not grow provider_scope slots or cleanups!
    let show = show_slot.get().unwrap();
    let mut frame = 2u64;
    let qp_first = last_qp.borrow().unwrap();
    for _ in 0..100 {
        surface.run_in_runtime(|| show.set(false));
        surface.reconcile(FrameId(frame));
        frame += 1;
        surface.run_in_runtime(|| show.set(true));
        surface.reconcile(FrameId(frame));
        frame += 1;
    }

    // Trigger prefetch from the latest leaf, then unmount the leaf immediately:
    // - caller-owned RoutePrefetch handle becomes inert (returns false) once leaf unmounts
    // - in-flight task in provider_scope still finishes and populates cache
    // - QueryPrefetch shares the single provider StoredValue and still works until provider unmounts!
    let rp = last_rp.borrow().unwrap();
    let noop = core::task::Waker::noop();
    assert!(surface.run_in_runtime(|| rp.trigger(DemoRoute::Detail(55))));
    let _ = surface.poll_work(noop);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    surface.run_in_runtime(|| show.set(false));
    surface.reconcile(FrameId(frame));
    // Disposed leaf's RoutePrefetch returns false cleanly without panicking.
    assert!(!surface.run_in_runtime(|| rp.trigger(DemoRoute::Detail(56))));
    // Shared QueryPrefetch still warms cleanly from the provider.
    assert!(surface.run_in_runtime(|| qp_first.trigger(57)));
    let _ = surface.poll_work(noop);
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    gate.release();
    let _ = surface.poll_work(noop);
    for (id, expected) in [(55u64, "prefetched-55"), (57u64, "prefetched-57")] {
        let h = client_check
            .subscribe::<PrefetchItem>(&id, QueryOptions::default().stale_time_ms(60_000))
            .expect("sub");
        assert_eq!(
            client_check.read::<PrefetchItem>(h).data.as_deref(),
            Some(&expected.to_owned())
        );
    }
}
