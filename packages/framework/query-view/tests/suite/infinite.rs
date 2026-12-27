//! Reactive `use_infinite_query` / `use_infinite_query_with` integration tests:
//! forward/backward cursor pagination, non-destructive overlap retention across window eviction,
//! real `QueryClient::active_slot_count()` cleanup on eviction & unmount, live `QueryBridge`
//! slot-trigger reactivity (`set_query_data`, `invalidate_tags`, retry backoff), sequential
//! multi-page `refetch()`, `QueryMode::Ssr` prefetched read, and `count_allocs` zero-alloc guard.

use core::cell::RefCell;
use core::future::poll_fn;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::task::{Poll, Waker};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::SurfaceId;
use nativeview_query::{
    InfinitePage, InfiniteQueryOptions, ManualClock, QueryClientConfig, QueryMode, QueryOptions,
    Shared,
};
use nativeview_query_view::prelude::*;
use nativeview_reactive::Signal;
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, DomainStatus, Procedure, RawCall, RawReply, ReplyKind,
    RpcCodec, Tag64, Transport, TransportError,
};
use nativeview_test_support::count_allocs;
use nativeview_view::{ReactiveSurface, Show, Text};

use super::common::pump_settled;

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct FeedArgs {
    #[n(0)]
    cursor: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct FeedItem {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct FeedPageDto {
    #[n(0)]
    cursor: Option<u32>,
    #[n(1)]
    items: Vec<FeedItem>,
    #[n(2)]
    next_cursor: Option<u32>,
    #[n(3)]
    prev_cursor: Option<u32>,
    #[n(4)]
    total_count: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum FeedErr {
    #[n(0)]
    Failed,
}

impl DomainStatus for FeedErr {}

const FEED_TAG: Tag64 = Tag64::of("feed");

procedures! {
    query ListFeed = "test.v1.Feed/List" (FeedArgs) -> FeedPageDto, FeedErr,
        tags |_args, sink| {
            sink.push(FEED_TAG);
        };
}

#[derive(Clone, Default)]
struct FeedTransport {
    state: Arc<Mutex<FeedTransportState>>,
}

#[derive(Default)]
struct FeedTransportState {
    defer: bool,
    defer_cursor: Option<u32>,
    fail_cursor: Option<u32>,
    calls: usize,
    version: u64,
    fail_once: usize,
    wakers: Vec<Waker>,
}

impl FeedTransport {
    fn new(defer: bool) -> Self {
        let t = Self::default();
        t.state.lock().expect("lock").defer = defer;
        t
    }

    fn release(&self) {
        let wakers = {
            let mut g = self.state.lock().expect("lock");
            g.defer = false;
            g.defer_cursor = None;
            core::mem::take(&mut g.wakers)
        };
        for w in wakers {
            w.wake();
        }
    }
}

impl Transport for FeedTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            assert_eq!(req.name, ListFeed::NAME);
            let args: FeedArgs = CborCodec::default().decode_bounded(&req.body).expect("decode");
            let req_page = args.cursor.unwrap_or(0);
            poll_fn(|cx| {
                let mut g = state.lock().expect("lock");
                let blocked = g.defer || g.defer_cursor == Some(req_page);
                if blocked {
                    g.wakers.push(cx.waker().clone());
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
            .await;
            let version = {
                let mut g = state.lock().expect("lock");
                g.calls += 1;
                if g.fail_cursor == Some(req_page) {
                    return Err(TransportError::network("cursor-failed"));
                }
                if g.fail_once > 0 {
                    g.fail_once -= 1;
                    return Err(TransportError::network("transient-503"));
                }
                g.version
            };

            let page_num = args.cursor.unwrap_or(0);
            let dto = match page_num {
                0 => FeedPageDto {
                    cursor: None,
                    items: vec![
                        FeedItem { id: 1, title: format!("p0-a-v{version}") },
                        FeedItem { id: 2, title: format!("p0-b-v{version}") },
                    ],
                    next_cursor: Some(1),
                    prev_cursor: None,
                    total_count: Some(6),
                },
                1 => FeedPageDto {
                    cursor: Some(1),
                    // Overlaps id=2 so evicting Page 0 MUST still display id=2!
                    items: vec![
                        FeedItem { id: 2, title: format!("p1-b-v{version}") },
                        FeedItem { id: 3, title: format!("p1-c-v{version}") },
                        FeedItem { id: 4, title: format!("p1-d-v{version}") },
                    ],
                    next_cursor: Some(2),
                    prev_cursor: Some(0),
                    total_count: Some(6),
                },
                _ => FeedPageDto {
                    cursor: Some(2),
                    items: vec![
                        FeedItem { id: 5, title: format!("p2-e-v{version}") },
                        FeedItem { id: 6, title: format!("p2-f-v{version}") },
                    ],
                    next_cursor: None,
                    prev_cursor: Some(1),
                    total_count: Some(6),
                },
            };

            let mut body = Vec::new();
            CborCodec::default().encode_into(&dto, &mut body).expect("encode");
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
fn use_infinite_query_bridge_reactivity_retry_refetch_overlap_zero_alloc_and_cleanup() {
    let transport = FeedTransport::new(false);
    transport.state.lock().expect("lock").fail_once = 1;
    let sleep_calls = Arc::new(AtomicUsize::new(0));
    let sc = Arc::clone(&sleep_calls);
    let sleep = SleepHandle::new(move |_| {
        sc.fetch_add(1, Ordering::Relaxed);
        Box::pin(async {})
    });

    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let client_for_assert = client.clone();

    let handle_box: Rc<RefCell<Option<UseInfiniteQuery<ListFeed, FeedItem, u32>>>> =
        Rc::new(RefCell::new(None));
    let show_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let hb = Rc::clone(&handle_box);
    let sb = Rc::clone(&show_box);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sb.borrow_mut() = Some(show);
        QueryClientProvider::new(client.clone(), move || {
            let hb_inner = Rc::clone(&hb);
            Show::new(show, move || {
                let inf = use_infinite_query_with::<ListFeed, FeedItem, u32>(
                    InfiniteQueryOptions::default()
                        .max_pages(2)
                        .query_options(QueryOptions {
                            max_retries: 2,
                            ..QueryOptions::default()
                        }),
                    Some(|item| item.id),
                    |cursor| FeedArgs { cursor },
                    |dto| {
                        InfinitePage::new(dto.cursor, dto.items.clone(), dto.next_cursor)
                            .with_previous_cursor(dto.prev_cursor)
                            .with_total_count(dto.total_count)
                    },
                );
                *hb_inner.borrow_mut() = Some(inf);
                Text(move || format!("pages={}", inf.page_count()))
            })
        })
        .sleep(sleep)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);

    let inf = handle_box.borrow().expect("infinite handle");
    assert_eq!(sleep_calls.load(Ordering::Relaxed), 1, "initial transient failure must retry via bridge sleep");
    assert_eq!(surface.run_in_runtime(|| inf.retained_subscription_count()), 1);
    assert_eq!(client_for_assert.active_slot_count(), 1);

    // Fetch Page 1 -> dedups visible item 2 -> [1, 2, 3, 4], 2 live slots!
    surface.run_in_runtime(|| inf.fetch_next_page());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| inf.retained_subscription_count()), 2);
    assert_eq!(client_for_assert.active_slot_count(), 2);
    let ids1: Vec<u64> = surface.run_in_runtime(|| inf.items()).into_iter().map(|i| i.id).collect();
    assert_eq!(ids1, vec![1, 2, 3, 4]);

    // External `set_query_data` updates Page 0 via QueryBridge slot trigger in place!
    client_for_assert
        .set_query_data::<ListFeed>(
            &FeedArgs { cursor: None },
            FeedPageDto {
                cursor: None,
                items: vec![
                    FeedItem { id: 1, title: "patched-via-cache".into() },
                    FeedItem { id: 2, title: "p0-b-v0".into() },
                ],
                next_cursor: Some(1),
                prev_cursor: None,
                total_count: Some(6),
            },
        )
        .expect("set_query_data");
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        surface.run_in_runtime(|| inf.items()[0].title.clone()),
        "patched-via-cache"
    );

    // Sequential multi-page `refetch()` rebuilds BOTH pages in the 2-page window at v1!
    transport.state.lock().expect("lock").version = 1;
    surface.run_in_runtime(|| inf.refetch());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| inf.page_count()), 2, "refetch must rebuild full retained window");
    assert_eq!(surface.run_in_runtime(|| inf.items()[0].title.clone()), "p0-a-v1");
    assert_eq!(surface.run_in_runtime(|| inf.items()[2].title.clone()), "p1-c-v1");

    // Tag invalidation via QueryBridge slot trigger refreshes retained pages to v2!
    transport.state.lock().expect("lock").version = 2;
    client_for_assert.invalidate_tags(&[FEED_TAG]);
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| inf.items()[0].title.clone()), "p0-a-v2");

    // Fetch Page 2 -> evicts Page 0 and unsubscribes Page 0 (stays at 2 live slots!),
    // AND item 2 from Page 1 is STILL visible: [2, 3, 4, 5, 6]!
    surface.run_in_runtime(|| inf.fetch_next_page());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| inf.retained_subscription_count()), 2);
    assert_eq!(client_for_assert.active_slot_count(), 2);
    let ids2: Vec<u64> = surface.run_in_runtime(|| inf.items()).into_iter().map(|i| i.id).collect();
    assert_eq!(ids2, vec![2, 3, 4, 5, 6]);

    // Zero-alloc steady-state scalar reads!
    let (_, allocs) = surface.run_in_runtime(|| {
        count_allocs(|| {
            let _ = inf.page_count();
            let _ = inf.total_count();
            let _ = inf.has_next_page();
            let _ = inf.has_previous_page();
            let _ = inf.is_fetching();
            let _ = inf.with_pages(|p| p.len());
        })
    });
    assert_eq!(allocs, 0, "UseInfiniteQuery scalar reads must allocate 0 bytes");

    // Pause transport, start refetch, then unmount -> RAII SubDropGuard cleans ALL QueryClient slots!
    transport.state.lock().expect("lock").defer = true;
    surface.run_in_runtime(|| inf.refetch());
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| inf.is_fetching()));

    surface.run_in_runtime(|| show_box.borrow().expect("show").set(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        client_for_assert.active_slot_count(),
        0,
        "unmounting UseInfiniteQuery must release every QueryClient slot immediately"
    );
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(client_for_assert.active_slot_count(), 0);
}

#[test]
fn use_infinite_query_reads_prefetched_page_synchronously_in_ssr_mode() {
    let transport = FeedTransport::new(false);
    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig {
            mode: QueryMode::Ssr,
            ..QueryClientConfig::default()
        },
    );
    client
        .set_query_data::<ListFeed>(
            &FeedArgs { cursor: None },
            FeedPageDto {
                cursor: None,
                items: vec![FeedItem { id: 42, title: "ssr-prefetched".into() }],
                next_cursor: Some(1),
                prev_cursor: None,
                total_count: Some(10),
            },
        )
        .expect("seed ssr");

    let handle_box: Rc<RefCell<Option<UseInfiniteQuery<ListFeed, FeedItem, u32>>>> =
        Rc::new(RefCell::new(None));
    let hb = Rc::clone(&handle_box);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client.clone(), move || {
            let inf = use_infinite_query::<ListFeed, FeedItem, u32>(
                |cursor| FeedArgs { cursor },
                |dto| {
                    InfinitePage::new(dto.cursor, dto.items.clone(), dto.next_cursor)
                        .with_total_count(dto.total_count)
                },
            );
            *hb.borrow_mut() = Some(inf);
            Text(move || format!("ssr={}", inf.page_count()))
        })
    });
    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let inf = handle_box.borrow().expect("inf");
    assert_eq!(surface.run_in_runtime(|| inf.page_count()), 1);
    assert_eq!(surface.run_in_runtime(|| inf.items()[0].id), 42);
    assert_eq!(surface.run_in_runtime(|| inf.total_count()), Some(10));
}

#[test]
fn use_infinite_query_preserves_concurrent_external_updates_during_refetch() {
    let transport = FeedTransport::new(false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let client_ext = client.clone();

    let handle_box: Rc<RefCell<Option<UseInfiniteQuery<ListFeed, FeedItem, u32>>>> =
        Rc::new(RefCell::new(None));
    let hb = Rc::clone(&handle_box);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client.clone(), move || {
            let inf = use_infinite_query_with::<ListFeed, FeedItem, u32>(
                InfiniteQueryOptions::default()
                    .max_pages(2)
                    .query_options(QueryOptions {
                        max_retries: 0,
                        ..QueryOptions::default()
                    }),
                Some(|item| item.id),
                |cursor| FeedArgs { cursor },
                |dto| {
                    InfinitePage::new(dto.cursor, dto.items.clone(), dto.next_cursor)
                        .with_previous_cursor(dto.prev_cursor)
                        .with_total_count(dto.total_count)
                },
            );
            *hb.borrow_mut() = Some(inf);
            Text(move || format!("n={}", inf.page_count()))
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let inf = handle_box.borrow().expect("inf");
    surface.run_in_runtime(|| inf.fetch_next_page());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| inf.page_count()), 2);

    // 1. Defer page 1 of refetch -> external set_query_data updates page 0 while page 1 is in flight!
    //    When page 1 completes, page 0 MUST preserve the concurrent external update!
    {
        let mut g = transport.state.lock().expect("lock");
        g.version = 1;
        g.defer_cursor = Some(1);
    }
    surface.run_in_runtime(|| inf.refetch());
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| inf.is_fetching()));

    client_ext
        .set_query_data::<ListFeed>(
            &FeedArgs { cursor: None },
            FeedPageDto {
                cursor: None,
                items: vec![
                    FeedItem { id: 1, title: "external-during-refetch".into() },
                    FeedItem { id: 2, title: "p0-b-ext".into() },
                ],
                next_cursor: Some(1),
                prev_cursor: None,
                total_count: Some(6),
            },
        )
        .expect("ext set");
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        surface.run_in_runtime(|| inf.items()[0].title.clone()),
        "external-during-refetch",
        "refetch completion must reconcile concurrent external write on earlier page"
    );

    // 2. Defer & deterministically fail page 1 of refetch (max_retries = 0) -> independent
    //    external update on page 1 must NOT be swallowed!
    {
        let mut g = transport.state.lock().expect("lock");
        g.version = 2;
        g.defer_cursor = Some(1);
        g.fail_cursor = Some(1);
    }
    surface.run_in_runtime(|| inf.refetch());
    pump_settled(&mut surface, &mut frame);
    client_ext
        .set_query_data::<ListFeed>(
            &FeedArgs { cursor: Some(1) },
            FeedPageDto {
                cursor: Some(1),
                items: vec![
                    FeedItem { id: 2, title: "p1-b-ext".into() },
                    FeedItem { id: 3, title: "external-during-failed-refetch".into() },
                ],
                next_cursor: Some(2),
                prev_cursor: Some(0),
                total_count: Some(6),
            },
        )
        .expect("ext set p1");
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert!(!surface.run_in_runtime(|| inf.is_fetching()), "failed refetch must settle");
    assert!(surface.run_in_runtime(|| inf.error()).is_some(), "failed page 1 must surface error");
    assert_eq!(
        surface.run_in_runtime(|| inf.items()[2].title.clone()),
        "external-during-failed-refetch",
        "failed refetch must not swallow independent concurrent external write"
    );

    // 3. Defer page 0 itself -> externally supersede page 0 via `set_query_data` while page 0's
    //    fetch is in flight -> release page 0 -> fail page 1 -> page 0's external write MUST NOT
    //    be misclassified as refetch-owned or suppressed!
    {
        let mut g = transport.state.lock().expect("lock");
        g.version = 3;
        g.defer_cursor = Some(0);
        g.fail_cursor = Some(1);
    }
    surface.run_in_runtime(|| inf.refetch());
    pump_settled(&mut surface, &mut frame);
    client_ext
        .set_query_data::<ListFeed>(
            &FeedArgs { cursor: None },
            FeedPageDto {
                cursor: None,
                items: vec![
                    FeedItem { id: 1, title: "external-superseded-page0".into() },
                    FeedItem { id: 2, title: "p0-b-superseded".into() },
                ],
                next_cursor: Some(1),
                prev_cursor: None,
                total_count: Some(6),
            },
        )
        .expect("ext supersede p0");
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert!(!surface.run_in_runtime(|| inf.is_fetching()), "superseded refetch must settle");
    assert!(surface.run_in_runtime(|| inf.error()).is_some(), "page 1 failure must surface error");
    assert_eq!(
        surface.run_in_runtime(|| inf.items()[0].title.clone()),
        "external-superseded-page0",
        "external set_query_data superseding in-flight page 0 must survive later page 1 failure"
    );
}
