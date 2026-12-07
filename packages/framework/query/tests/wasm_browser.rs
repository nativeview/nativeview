//! Real headless Chrome `wasm32-unknown-unknown` integration tests for
//! [`WebBroadcastTransport`] (`BroadcastChannel` over binary `Uint8Array`) and
//! [`WebStoragePersister`] (`window.localStorage`).
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-query --target wasm32-unknown-unknown --test wasm_browser`

#![cfg(all(target_arch = "wasm32", target_os = "unknown"))]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use bytes::Bytes;
use nativeview_query::{
    BrowserWallClock, ManualClock, PersistConfig, PersistError, QueryClient, QueryClientConfig,
    QueryOptions, QueryPersister, Shared, WebBroadcastTransport, WebStoragePersister,
};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, RpcCodec, Tag64, Transport,
    TransportError,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct BrowserItem {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
}

procedures! {
    query FetchBrowserItem = "browser.v1.Items/Get" (u64) -> BrowserItem, (),
        tags |id, sink| {
            sink.push(Tag64::keyed("browser.item", *id));
        };
}

#[derive(Clone, Default)]
struct CountingTransport {
    calls: Rc<Cell<u32>>,
}

impl Transport for CountingTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let count = self.calls.get() + 1;
        self.calls.set(count);
        Box::pin(async move {
            let id: u64 = CborCodec::default()
                .decode_bounded(&req.body)
                .expect("decode id");
            let item = BrowserItem {
                id,
                title: format!("Chrome Item {id} #{count}"),
            };
            let mut body = Vec::new();
            CborCodec::default()
                .encode_into(&item, &mut body)
                .expect("encode item");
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

struct MacrotaskYield {
    ms: i32,
    done: Rc<Cell<bool>>,
    waker: Rc<RefCell<Option<Waker>>>,
    callback: Option<Closure<dyn FnMut()>>,
}

impl Future for MacrotaskYield {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.done.get() {
            return Poll::Ready(());
        }
        *self.waker.borrow_mut() = Some(cx.waker().clone());
        if self.callback.is_none() {
            let done = Rc::clone(&self.done);
            let waker = Rc::clone(&self.waker);
            let cb = Closure::<dyn FnMut()>::new(move || {
                done.set(true);
                if let Some(w) = waker.borrow_mut().take() {
                    w.wake();
                }
            });
            let window = web_sys::window().expect("browser window");
            window
                .set_timeout_with_callback_and_timeout_and_arguments_0(
                    cb.as_ref().unchecked_ref(),
                    self.ms,
                )
                .expect("window.setTimeout");
            self.callback = Some(cb);
        }
        Poll::Pending
    }
}

/// Yields across a browser macrotask so real `BroadcastChannel` `MessageEvent`s are delivered.
fn yield_macrotask_ms(ms: i32) -> MacrotaskYield {
    MacrotaskYield {
        ms,
        done: Rc::new(Cell::new(false)),
        waker: Rc::new(RefCell::new(None)),
        callback: None,
    }
}

#[wasm_bindgen_test]
async fn broadcast_channel_two_tabs_sync_and_clean_drop() {
    let channel_name = format!("nv-query-sync-test-{}", js_sys::Date::now() as u64);
    let clock_a: Shared<dyn nativeview_query::Clock> = Rc::new(BrowserWallClock::new());
    let clock_b: Shared<dyn nativeview_query::Clock> = Rc::new(BrowserWallClock::new());

    let transport_a = CountingTransport::default();
    let transport_b = CountingTransport::default();

    let tab_a = QueryClient::with_clock(
        transport_a.clone(),
        CborCodec::default(),
        clock_a,
        QueryClientConfig::default(),
    );
    let tab_b = QueryClient::with_clock(
        transport_b.clone(),
        CborCodec::default(),
        clock_b,
        QueryClientConfig::default(),
    );

    let wakes_a = Rc::new(Cell::new(0u32));
    let wakes_b = Rc::new(Cell::new(0u32));
    {
        let wa = Rc::clone(&wakes_a);
        tab_a.set_wake_callback(Rc::new(move || wa.set(wa.get() + 1)));
        let wb = Rc::clone(&wakes_b);
        tab_b.set_wake_callback(Rc::new(move || wb.set(wb.get() + 1)));
    }

    let bc_a = Rc::new(WebBroadcastTransport::new(&channel_name).expect("BroadcastChannel A"));
    let bc_b = Rc::new(WebBroadcastTransport::new(&channel_name).expect("BroadcastChannel B"));
    assert_eq!(bc_a.channel_name(), channel_name);

    let _handle_a = tab_a.attach_sync(bc_a);
    let handle_b = tab_b.attach_sync(bc_b);

    let ha = tab_a
        .subscribe::<FetchBrowserItem>(&7, QueryOptions::default().stale_time_ms(60_000))
        .expect("subscribe A");
    let hb = tab_b
        .subscribe::<FetchBrowserItem>(&7, QueryOptions::default().stale_time_ms(60_000))
        .expect("subscribe B");
    assert!(tab_b.read::<FetchBrowserItem>(hb).is_pending());

    // 1. Tab A fetches -> Tab B receives QuerySettled over real Chrome BroadcastChannel without
    //    calling Tab B's transport!
    let _ = tab_a.fetch_handle::<FetchBrowserItem>(ha).await.expect("fetch A");
    yield_macrotask_ms(25).await;

    assert_eq!(transport_a.calls.get(), 1);
    assert_eq!(
        transport_b.calls.get(),
        0,
        "Tab B must receive synced data without calling its own transport"
    );
    let snap_b = tab_b.read::<FetchBrowserItem>(hb);
    assert_eq!(
        snap_b.data.as_deref().expect("Tab B synced data").title,
        "Chrome Item 7 #1"
    );
    assert!(!snap_b.is_stale);

    let wakes_a_after_fetch = wakes_a.get();
    let wakes_b_after_fetch = wakes_b.get();
    assert!(wakes_b_after_fetch >= 1);

    // Confirm zero ping-pong loop across an additional browser tick.
    yield_macrotask_ms(25).await;
    assert_eq!(wakes_a.get(), wakes_a_after_fetch, "no ping-pong echo to Tab A");
    assert_eq!(wakes_b.get(), wakes_b_after_fetch, "no ping-pong echo to Tab B");

    // 2. Tab A invalidates by tag -> Tab B's slot marks invalidated live!
    let _ = tab_a.invalidate_tags(&[Tag64::keyed("browser.item", 7)]);
    yield_macrotask_ms(25).await;
    assert!(
        tab_b.read::<FetchBrowserItem>(hb).is_invalidated,
        "Tab B must observe remote invalidate_tags"
    );

    // 3. Tab A refetches (new data) -> Tab B updates live!
    yield_macrotask_ms(5).await;
    let _ = tab_a.fetch_handle::<FetchBrowserItem>(ha).await.expect("refetch A");
    yield_macrotask_ms(25).await;
    let snap_b2 = tab_b.read::<FetchBrowserItem>(hb);
    assert!(!snap_b2.is_invalidated);
    assert_eq!(
        snap_b2.data.as_deref().expect("refetched data").title,
        "Chrome Item 7 #2"
    );

    // 4. Tab A invalidates all -> Tab B's slot marks invalidated live!
    let _ = tab_a.invalidate_all();
    yield_macrotask_ms(25).await;
    assert!(
        tab_b.read::<FetchBrowserItem>(hb).is_invalidated,
        "Tab B must observe remote invalidate_all"
    );

    // 5. Tab A removes slot -> Tab B clears subscribed slot live!
    assert!(tab_a.remove_query::<FetchBrowserItem>(&7).expect("remove A"));
    yield_macrotask_ms(25).await;
    assert!(
        tab_b.read::<FetchBrowserItem>(hb).is_pending(),
        "Tab B must clear slot on remote remove_query"
    );

    // 6. Drop Tab B's sync handle -> BroadcastChannel closes cleanly and stops receiving!
    let wakes_b_before_drop = wakes_b.get();
    drop(handle_b);

    yield_macrotask_ms(5).await;
    tab_a
        .set_query_data::<FetchBrowserItem>(
            &7,
            BrowserItem {
                id: 7,
                title: "Post-Drop".into(),
            },
        )
        .expect("set A after drop");
    yield_macrotask_ms(25).await;

    assert_eq!(
        wakes_b.get(),
        wakes_b_before_drop,
        "dropped QuerySyncHandle must close BroadcastChannel cleanly"
    );
    assert!(tab_b.read::<FetchBrowserItem>(hb).is_pending());
}

#[wasm_bindgen_test]
fn web_storage_persister_local_storage_roundtrip_and_guards() {
    let key = format!("nv.query.browser.test.{}", js_sys::Date::now() as u64);
    let persister = WebStoragePersister::local_storage().expect("window.localStorage");
    let _ = persister.remove(&key);

    // Use ManualClock for deterministic offline age & expiry verification against real localStorage.
    let clock_a = Rc::new(ManualClock::new(100_000));
    let client_a = QueryClient::with_clock(
        CountingTransport::default(),
        CborCodec::default(),
        Rc::clone(&clock_a) as Shared<dyn nativeview_query::Clock>,
        QueryClientConfig::default(),
    );
    client_a
        .set_query_data::<FetchBrowserItem>(
            &42,
            BrowserItem {
                id: 42,
                title: "Persisted in Chrome localStorage".into(),
            },
        )
        .expect("seed A");
    clock_a.advance(1_000); // entry age = 1_000ms at save time (t = 101_000)

    let cfg = PersistConfig::new(&key, "chrome-v1", 10_000);
    let saved_len = client_a.persist_to(&persister, &cfg).expect("persist_to localStorage");
    assert!(saved_len > 33);

    // Verify real window.localStorage contains the base64-encoded entry.
    let raw_storage = web_sys::window()
        .expect("window")
        .local_storage()
        .expect("local_storage")
        .expect("Storage");
    assert!(raw_storage.get_item(&key).expect("get_item").is_some());

    // Reload into a brand-new QueryClient 3_000ms later (total age = 4_000ms):
    // Fresh under 5_000ms stale_time, stale under 3_000ms stale_time!
    let clock_b = Rc::new(ManualClock::new(104_000));
    let client_b = QueryClient::with_clock(
        CountingTransport::default(),
        CborCodec::default(),
        Rc::clone(&clock_b) as Shared<dyn nativeview_query::Clock>,
        QueryClientConfig::default(),
    );
    assert_eq!(client_b.restore_from(&persister, &cfg).expect("restore B"), 1);
    let hb = client_b
        .subscribe::<FetchBrowserItem>(&42, QueryOptions::default().stale_time_ms(3_000))
        .expect("subscribe B");
    let snap_b = client_b.read::<FetchBrowserItem>(hb);
    assert_eq!(
        snap_b.data.as_deref().expect("restored data").title,
        "Persisted in Chrome localStorage"
    );
    assert!(
        snap_b.is_stale,
        "4000ms offline-adjusted age must trigger revalidation for 3000ms stale_time"
    );

    // Mismatched buster rejected.
    let bad_buster_cfg = PersistConfig::new(&key, "chrome-v2", 10_000);
    assert_eq!(
        client_b.restore_from(&persister, &bad_buster_cfg),
        Err(PersistError::BusterMismatch)
    );

    // Expired snapshot rejected.
    let clock_expired = Rc::new(ManualClock::new(112_000));
    let client_expired = QueryClient::with_clock(
        CountingTransport::default(),
        CborCodec::default(),
        Rc::clone(&clock_expired) as Shared<dyn nativeview_query::Clock>,
        QueryClientConfig::default(),
    );
    assert_eq!(
        client_expired.restore_from(&persister, &cfg),
        Err(PersistError::Expired {
            age_ms: 11_000,
            max_age_ms: 10_000,
        })
    );

    // Clean up localStorage.
    persister.remove(&key).expect("remove from localStorage");
    assert!(raw_storage.get_item(&key).expect("get_item").is_none());

    // Also verify real BrowserWallClock (Date.now()) round-trip through localStorage.
    let wall_key = format!("{key}.wall");
    let wall_cfg = PersistConfig::new(&wall_key, "wall-v1", 60_000);
    let wall_a = QueryClient::with_clock(
        CountingTransport::default(),
        CborCodec::default(),
        Rc::new(BrowserWallClock::new()),
        QueryClientConfig::default(),
    );
    wall_a
        .set_query_data::<FetchBrowserItem>(
            &9,
            BrowserItem {
                id: 9,
                title: "WallClock live".into(),
            },
        )
        .expect("seed wall A");
    wall_a
        .persist_to(&persister, &wall_cfg)
        .expect("persist wall A");
    let wall_b = QueryClient::with_clock(
        CountingTransport::default(),
        CborCodec::default(),
        Rc::new(BrowserWallClock::new()),
        QueryClientConfig::default(),
    );
    assert_eq!(wall_b.restore_from(&persister, &wall_cfg).expect("restore wall B"), 1);
    let hw = wall_b
        .subscribe::<FetchBrowserItem>(&9, QueryOptions::default().stale_time_ms(60_000))
        .expect("subscribe wall B");
    assert_eq!(
        wall_b.read::<FetchBrowserItem>(hw).data.as_deref().expect("wall data").title,
        "WallClock live"
    );
    persister.remove(&wall_key).expect("remove wall key");
}
