//! Real headless Chrome `wasm32-unknown-unknown` integration tests for
//! [`WebBroadcastTransport`] (`BroadcastChannel` over binary `Uint8Array` / `ArrayBuffer`) and
//! [`WebStoragePersister`] (`window.localStorage` / `window.sessionStorage`).
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-http-web --target wasm32-unknown-unknown --test wasm_browser`

#![cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "web-dom"))]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use bytes::Bytes;
use nativeview_http_web::{
    attach_browser_sync, BrowserWallClock, WebBroadcastTransport, WebStoragePersister,
};
use nativeview_query::sync::{encode_sync_packet, SyncMessageRef, MAX_SYNC_PACKET_BYTES};
use nativeview_query::{
    ManualClock, PersistConfig, PersistError, QueryClient, QueryClientConfig, QueryOptions,
    QueryPersister, Shared,
};
use nativeview_rpc::{
    procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, RpcCodec, Tag64, Transport,
    TransportError,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r#"
export function nvTestSetTimeout(cb, ms) {
  return globalThis.setTimeout(cb, ms);
}
export function nvTestClearTimeout(id) {
  globalThis.clearTimeout(id);
}
export function nvTestLocalGet(key) {
  const v = globalThis.localStorage.getItem(key);
  return v === null ? undefined : String(v);
}
export function nvTestLocalSet(key, val) {
  globalThis.localStorage.setItem(key, val);
}
export function nvTestSendHostilePeerFrames(name, oversizedLen, validAbBytes) {
  const ch = new globalThis.BroadcastChannel(name);
  ch.postMessage("ignore-string");
  ch.postMessage({ ignore: true });
  ch.postMessage(new Uint8Array(oversizedLen));
  const ab = new ArrayBuffer(validAbBytes.length);
  new Uint8Array(ab).set(validAbBytes);
  ch.postMessage(ab);
  ch.close();
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvTestSetTimeout)]
    fn nv_test_set_timeout(cb: &JsValue, ms: i32) -> i32;

    #[wasm_bindgen(js_name = nvTestClearTimeout)]
    fn nv_test_clear_timeout(id: i32);

    #[wasm_bindgen(js_name = nvTestLocalGet)]
    fn nv_test_local_get(key: &str) -> Option<String>;

    #[wasm_bindgen(js_name = nvTestLocalSet)]
    fn nv_test_local_set(key: &str, val: &str);

    #[wasm_bindgen(js_name = nvTestSendHostilePeerFrames)]
    fn nv_test_send_hostile_peer_frames(name: &str, oversized_len: u32, valid_ab_bytes: &[u8]);
}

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

/// Timeout future that cancels its browser timer via `clearTimeout` if dropped early.
struct TimeoutFuture {
    ms: i32,
    done: Rc<Cell<bool>>,
    waker: Rc<RefCell<Option<Waker>>>,
    timer_id: Option<i32>,
    callback: Option<Closure<dyn FnMut()>>,
}

impl TimeoutFuture {
    fn new(ms: i32) -> Self {
        Self {
            ms,
            done: Rc::new(Cell::new(false)),
            waker: Rc::new(RefCell::new(None)),
            timer_id: None,
            callback: None,
        }
    }
}

impl Future for TimeoutFuture {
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
            let id = nv_test_set_timeout(cb.as_ref(), self.ms);
            self.timer_id = Some(id);
            self.callback = Some(cb);
        }
        Poll::Pending
    }
}

impl Drop for TimeoutFuture {
    fn drop(&mut self) {
        if let Some(id) = self.timer_id.take()
            && !self.done.get()
        {
            nv_test_clear_timeout(id);
        }
    }
}

/// Event-driven wake tracker wired into `QueryClient::set_wake_callback`, replacing fixed sleeps
/// with immediate `BroadcastChannel` wakeup (+ bounded safety timeout).
#[derive(Clone, Default)]
struct WakeTracker {
    count: Rc<Cell<u32>>,
    waker: Rc<RefCell<Option<Waker>>>,
}

impl WakeTracker {
    fn count(&self) -> u32 {
        self.count.get()
    }

    fn callback(&self) -> Rc<dyn Fn()> {
        let count = Rc::clone(&self.count);
        let waker = Rc::clone(&self.waker);
        Rc::new(move || {
            count.set(count.get() + 1);
            if let Some(w) = waker.borrow_mut().take() {
                w.wake();
            }
        })
    }

    async fn wait_until(&self, target: u32, timeout_ms: i32) {
        struct WaitWake {
            tracker: WakeTracker,
            target: u32,
            timeout: TimeoutFuture,
        }
        impl Future for WaitWake {
            type Output = bool;
            fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<bool> {
                if self.tracker.count.get() >= self.target {
                    return Poll::Ready(true);
                }
                *self.tracker.waker.borrow_mut() = Some(cx.waker().clone());
                match Pin::new(&mut self.timeout).poll(cx) {
                    Poll::Ready(()) => Poll::Ready(self.tracker.count.get() >= self.target),
                    Poll::Pending => Poll::Pending,
                }
            }
        }
        let ok = WaitWake {
            tracker: self.clone(),
            target,
            timeout: TimeoutFuture::new(timeout_ms),
        }
        .await;
        assert!(
            ok,
            "timed out waiting for BroadcastChannel wake count >= {target} (got {})",
            self.count.get()
        );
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

    let wakes_a = WakeTracker::default();
    let wakes_b = WakeTracker::default();
    tab_a.set_wake_callback(wakes_a.callback());
    tab_b.set_wake_callback(wakes_b.callback());

    let bc_a = Rc::new(WebBroadcastTransport::new(&channel_name).expect("BroadcastChannel A"));
    let bc_b = Rc::new(WebBroadcastTransport::new(&channel_name).expect("BroadcastChannel B"));
    assert_eq!(bc_a.channel_name(), channel_name);

    let _handle_a = attach_browser_sync(&tab_a, Rc::clone(&bc_a));
    let handle_b = attach_browser_sync(&tab_b, Rc::clone(&bc_b));

    let ha = tab_a
        .subscribe::<FetchBrowserItem>(&7, QueryOptions::default().stale_time_ms(60_000))
        .expect("subscribe A");
    let hb = tab_b
        .subscribe::<FetchBrowserItem>(&7, QueryOptions::default().stale_time_ms(60_000))
        .expect("subscribe B");
    assert!(tab_b.read::<FetchBrowserItem>(hb).is_pending());

    // 1. Tab A fetches -> Tab B wakes immediately over real Chrome BroadcastChannel without
    //    calling Tab B's transport!
    let target_b = wakes_b.count() + 1;
    let _ = tab_a.fetch_handle::<FetchBrowserItem>(ha).await.expect("fetch A");
    wakes_b.wait_until(target_b, 1_000).await;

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

    let wakes_a_after_fetch = wakes_a.count();
    let wakes_b_after_fetch = wakes_b.count();

    // Confirm zero ping-pong loop across an additional browser turn.
    TimeoutFuture::new(15).await;
    assert_eq!(wakes_a.count(), wakes_a_after_fetch, "no ping-pong echo to Tab A");
    assert_eq!(wakes_b.count(), wakes_b_after_fetch, "no ping-pong echo to Tab B");

    // 2. Tab A invalidates by tag -> Tab B's slot marks invalidated live!
    let target_b = wakes_b.count() + 1;
    let _ = tab_a.invalidate_tags(&[Tag64::keyed("browser.item", 7)]);
    wakes_b.wait_until(target_b, 1_000).await;
    assert!(
        tab_b.read::<FetchBrowserItem>(hb).is_invalidated,
        "Tab B must observe remote invalidate_tags"
    );

    // 3. Advance past the invalidation millisecond and refetch -> Tab B updates live!
    TimeoutFuture::new(5).await;
    let target_b = wakes_b.count() + 1;
    let _ = tab_a.fetch_handle::<FetchBrowserItem>(ha).await.expect("refetch A");
    wakes_b.wait_until(target_b, 1_000).await;
    let snap_b2 = tab_b.read::<FetchBrowserItem>(hb);
    assert!(!snap_b2.is_invalidated);
    assert_eq!(
        snap_b2.data.as_deref().expect("refetched data").title,
        "Chrome Item 7 #2"
    );

    // 4. Tab A invalidates all -> Tab B's slot marks invalidated live!
    let target_b = wakes_b.count() + 1;
    let _ = tab_a.invalidate_all();
    wakes_b.wait_until(target_b, 1_000).await;
    assert!(
        tab_b.read::<FetchBrowserItem>(hb).is_invalidated,
        "Tab B must observe remote invalidate_all"
    );

    // 5. Tab A removes slot -> Tab B clears subscribed slot live!
    let target_b = wakes_b.count() + 1;
    assert!(tab_a.remove_query::<FetchBrowserItem>(&7).expect("remove A"));
    wakes_b.wait_until(target_b, 1_000).await;
    assert!(
        tab_b.read::<FetchBrowserItem>(hb).is_pending(),
        "Tab B must clear slot on remote remove_query"
    );

    // 6. Drop handle_b while keeping bc_b alive -> re-attaching MUST still work (Drop of
    //    SyncSubscription detaches listener without killing shared BroadcastChannel!).
    drop(handle_b);
    let handle_b2 = attach_browser_sync(&tab_b, Rc::clone(&bc_b));
    TimeoutFuture::new(5).await;
    let target_b = wakes_b.count() + 1;
    tab_a
        .set_query_data::<FetchBrowserItem>(
            &7,
            BrowserItem {
                id: 7,
                title: "Re-attached B".into(),
            },
        )
        .expect("set A after re-attach");
    wakes_b.wait_until(target_b, 1_000).await;
    assert_eq!(
        tab_b
            .read::<FetchBrowserItem>(hb)
            .data
            .as_deref()
            .expect("reattached")
            .title,
        "Re-attached B"
    );

    // 7. Non-binary (string/object), oversized Uint8Array (> MAX_SYNC_PACKET_BYTES), and valid
    //    ArrayBuffer frames posted on the same BroadcastChannel.
    let inv_all_bytes = encode_sync_packet(
        999_999,
        js_sys::Date::now() as i64,
        SyncMessageRef::InvalidateAll,
    )
    .expect("encode InvalidateAll");
    let target_b = wakes_b.count() + 1;
    nv_test_send_hostile_peer_frames(
        &channel_name,
        (MAX_SYNC_PACKET_BYTES + 16) as u32,
        &inv_all_bytes,
    );
    wakes_b.wait_until(target_b, 1_000).await;
    assert!(
        tab_b.read::<FetchBrowserItem>(hb).is_invalidated,
        "valid ArrayBuffer NVQB frame must be processed cleanly after hostile/oversized frames"
    );

    // 8. Drop final handle_b2 AND bc_b -> channel closes cleanly and stops receiving!
    let wakes_b_before_drop = wakes_b.count();
    drop(handle_b2);
    drop(bc_b);

    TimeoutFuture::new(5).await;
    tab_a
        .set_query_data::<FetchBrowserItem>(
            &7,
            BrowserItem {
                id: 7,
                title: "Post-Drop".into(),
            },
        )
        .expect("set A after drop");
    TimeoutFuture::new(20).await;

    assert_eq!(
        wakes_b.count(),
        wakes_b_before_drop,
        "dropping last transport & handle must close BroadcastChannel cleanly"
    );
}

#[wasm_bindgen_test]
fn web_storage_persister_local_and_session_storage_roundtrip_and_guards() {
    let key = format!("nv.query.browser.test.{}", js_sys::Date::now() as u64);
    let persister = WebStoragePersister::local_storage().expect("window.localStorage");
    let _ = persister.remove(&key);

    // Deterministic offline age & expiry verification against real localStorage.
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
    let saved_len = client_a
        .persist_to(&persister, &cfg)
        .expect("persist_to localStorage");
    assert!(saved_len > 33);
    assert!(nv_test_local_get(&key).is_some());

    // Reload into a brand-new QueryClient 3_000ms later (total age = 4_000ms).
    let clock_b = Rc::new(ManualClock::new(104_000));
    let client_b = QueryClient::with_clock(
        CountingTransport::default(),
        CborCodec::default(),
        Rc::clone(&clock_b) as Shared<dyn nativeview_query::Clock>,
        QueryClientConfig::default(),
    );
    assert_eq!(
        client_b.restore_from(&persister, &cfg).expect("restore B"),
        1
    );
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

    // Corrupt base64 in localStorage rejected with PersistError::Storage.
    nv_test_local_set(&key, "!!!not-valid-base64!!!");
    assert!(matches!(
        persister.load(&key),
        Err(PersistError::Storage(_))
    ));

    // Clean up localStorage.
    persister.remove(&key).expect("remove from localStorage");
    assert!(nv_test_local_get(&key).is_none());

    // Verify real BrowserWallClock (Date.now()) round-trip through sessionStorage.
    let session_persister =
        WebStoragePersister::session_storage().expect("window.sessionStorage");
    let wall_key = format!("{key}.session");
    let wall_cfg = PersistConfig::new(&wall_key, "session-v1", 60_000);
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
                title: "SessionStorage WallClock".into(),
            },
        )
        .expect("seed wall A");
    wall_a
        .persist_to(&session_persister, &wall_cfg)
        .expect("persist sessionStorage");
    let wall_b = QueryClient::with_clock(
        CountingTransport::default(),
        CborCodec::default(),
        Rc::new(BrowserWallClock::new()),
        QueryClientConfig::default(),
    );
    assert_eq!(
        wall_b
            .restore_from(&session_persister, &wall_cfg)
            .expect("restore sessionStorage"),
        1
    );
    let hw = wall_b
        .subscribe::<FetchBrowserItem>(&9, QueryOptions::default().stale_time_ms(60_000))
        .expect("subscribe wall B");
    assert_eq!(
        wall_b
            .read::<FetchBrowserItem>(hw)
            .data
            .as_deref()
            .expect("session data")
            .title,
        "SessionStorage WallClock"
    );
    session_persister
        .remove(&wall_key)
        .expect("remove session key");
}
