#![cfg(not(target_arch = "wasm32"))]
//! Thread-local `CountingAlloc` zero-allocation steady-state guards for `nativeview-query-view`:
//! - Quiet `QueryBridge::flush_dirty_slots` = 0 heap allocations
//! - Steady-state dirty query slot flush -> `Trigger::notify` -> `ReactiveSurface::reconcile` = 0 allocs
//! - Warm `UseQuery::snapshot` / `UseQuery::data` cache hit = 0 heap allocations

use core::cell::RefCell;
use core::task::Waker;
use std::hint::black_box;
use std::rc::Rc;

use bytes::Bytes;
use nativeview_abi::SurfaceId;
use nativeview_query::{ManualClock, QueryClientConfig, QueryOptions, Shared};
use nativeview_query_view::prelude::*;
use nativeview_reactive::try_use_context;
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, RawCall, RawReply, ReplyKind, RpcCodec,
    RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_tables::tables::Visual;
use nativeview_tables::TestIdExt;
use nativeview_view::{table_effect, Node, ReactiveSurface};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct Metric {
    #[n(0)]
    id: u64,
    #[n(1)]
    score: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum MetricErr {
    #[n(0)]
    Missing,
}

impl DomainStatus for MetricErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::NotFound
    }
}

procedures! {
    query GetMetric = "zero_alloc.v1.Metrics/Get" (u64) -> Metric, MetricErr,
        tags |id, sink| {
            sink.push(Tag64::keyed("metric", *id));
        };
}

#[derive(Clone)]
struct InstantMetricTransport(Bytes);

impl InstantMetricTransport {
    fn new(score: u32) -> Self {
        let mut buf = Vec::new();
        CborCodec::default()
            .encode_into(&Metric { id: 1, score }, &mut buf)
            .expect("encode metric");
        Self(Bytes::from(buf))
    }
}

impl Transport for InstantMetricTransport {
    fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let body = self.0.clone();
        Box::pin(async move {
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body,
            })
        })
    }
}

#[test]
fn counting_alloc_positive_probe_observes_heap_alloc() {
    let (v, allocs) = count_allocs(|| black_box(vec![3u8; 64]));
    assert!(allocs >= 1 && v.len() == 64, "positive probe saw {allocs}");
}

#[test]
fn steady_state_query_flush_reconcile_and_warm_reads_are_zero_alloc() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = erased_query_client_with_clock(
        InstantMetricTransport::new(42),
        clock,
        QueryClientConfig::default(),
    );

    type Captured = (QueryBridge, UseQuery<GetMetric>);
    let captured: Rc<RefCell<Option<Captured>>> = Rc::new(RefCell::new(None));
    let cap_mount = Rc::clone(&captured);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_with::<GetMetric>(1u64, QueryOptions::default().stale_time_ms(60_000));
            let bridge = try_use_context::<QueryBridge>().expect("QueryBridge");
            *cap_mount.borrow_mut() = Some((bridge, q));
            Node::new().test_id("metric-node").with(table_effect(
                move || q.data().map_or(0u32, |m| m.score),
                |tx, node, &score: &u32| {
                    tx.edit::<Visual>(node).opacity((score % 100) as f32 * 0.01);
                },
            ))
        })
    });

    let noop = Waker::noop();
    let mut frame = 1u64;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    while surface.poll_work(noop) {
        frame += 1;
        let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    }

    let (bridge, q) = captured.borrow().clone().expect("captured");
    assert_eq!(
        surface.run_in_runtime(|| q.data().expect("settled data").score),
        42
    );

    // Warm dirty flush + reconcile + read buffers so steady-state Vec/ChangeSet capacities exist.
    for warm_score in 1..=3u32 {
        let _ = client
            .set_query_data::<GetMetric>(&1u64, Metric { id: 1, score: warm_score })
            .expect("warm set_query_data");
        surface.run_in_runtime(|| {
            let _ = bridge.flush_dirty_slots();
        });
        frame += 1;
        let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    }
    let _ = client
        .set_query_data::<GetMetric>(&1u64, Metric { id: 1, score: 42 })
        .expect("restore score 42");
    surface.run_in_runtime(|| {
        let _ = bridge.flush_dirty_slots();
        let _ = q.snapshot();
        let _ = q.data();
    });
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));

    let (_, probe) = count_allocs(|| black_box(vec![9u8; 32]));
    assert!(probe >= 1);

    // 1. Quiet flush_dirty_slots = 0 allocs.
    let (quiet_count, quiet_allocs) = surface.run_in_runtime(|| {
        count_allocs(|| {
            let mut total = 0usize;
            for _ in 0..100 {
                total += bridge.flush_dirty_slots();
            }
            total
        })
    });
    assert_eq!(quiet_count, 0);
    assert_eq!(
        quiet_allocs, 0,
        "quiet QueryBridge::flush_dirty_slots must do 0 allocs (saw {quiet_allocs})"
    );

    // 2. Warm UseQuery::snapshot + UseQuery::data = 0 allocs.
    let (sum, read_allocs) = surface.run_in_runtime(|| {
        count_allocs(|| {
            let mut acc = 0u64;
            for _ in 0..200 {
                let snap = q.snapshot();
                if let Some(m) = snap.data {
                    acc = acc.wrapping_add(u64::from(m.score));
                }
                if let Some(m) = q.data() {
                    acc = acc.wrapping_add(m.id);
                }
            }
            acc
        })
    });
    assert_eq!(sum, 200 * 43);
    assert_eq!(
        read_allocs, 0,
        "warm UseQuery::snapshot + data must do 0 allocs (saw {read_allocs})"
    );

    // 3. Steady-state ReactiveSurface::reconcile on clean frames = 0 allocs.
    let (_, reconcile_allocs) = count_allocs(|| {
        for _ in 0..50 {
            frame += 1;
            let _ = surface.poll_work(noop);
            let changes = surface.reconcile(nativeview_abi::FrameId(frame));
            black_box(changes.is_empty());
        }
    });
    assert_eq!(
        reconcile_allocs, 0,
        "steady-state QueryClientProvider poll_work + reconcile must do 0 allocs (saw {reconcile_allocs})"
    );

    // 4. Live dirty mutation: `set_query_data` -> `QueryBridge::flush_dirty_slots` ->
    //    `Trigger::notify` -> `ReactiveSurface::reconcile` -> `Visual::opacity` mutation = 0 allocs!
    let mut dirty_reconciled = 0usize;
    let mut dirty_allocs = 0usize;
    for score in 10..110u32 {
        let _ = client
            .set_query_data::<GetMetric>(&1u64, Metric { id: 1, score })
            .expect("live set_query_data");
        let (changed, step_allocs) = count_allocs(|| {
            let updated = surface.run_in_runtime(|| bridge.flush_dirty_slots());
            frame += 1;
            let changes = surface.reconcile(nativeview_abi::FrameId(frame));
            updated > 0 && !changes.is_empty()
        });
        assert!(changed, "live mutation score={score} must produce non-empty ChangeSet");
        dirty_reconciled += 1;
        dirty_allocs += step_allocs;
    }
    assert_eq!(dirty_reconciled, 100);
    assert_eq!(
        dirty_allocs, 0,
        "live dirty QueryBridge::flush_dirty_slots -> Trigger::notify -> ReactiveSurface::reconcile must do 0 allocs (saw {dirty_allocs})"
    );

    let metric_node = surface
        .store()
        .get_by_test_id("metric-node")
        .expect("metric node");
    let vis = surface
        .store()
        .try_row::<Visual>(metric_node)
        .expect("Visual row");
    assert!(
        (vis.opacity() - 0.09).abs() < 1e-6,
        "final Visual::opacity must reflect score=109 (0.09), got {}",
        vis.opacity()
    );
}
