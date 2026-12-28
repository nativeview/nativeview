//! Live headless-Chrome `wasm-bindgen-test` suite for extended `nativeview-storage-web` APIs:
//! - `BrowserSessionStorage` (`window.sessionStorage`)
//! - `BrowserCookieStore` (`document.cookie`)
//! - `BrowserIndexedDb` (`window.indexedDB`: transactions, persistence, mid-flight cancel,
//!   competing two-handle schema upgrades, transaction abort, corrupt-value detection, and
//!   disposable-DB blocked deletion)
//! - `BrowserBroadcastChannel` (native `BroadcastChannel` + real same-origin `iframe`
//!   `StorageEvent` delivery + zero leaked listeners)

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use nativeview_storage::{
    AsyncObjectStore, BroadcastPayload, CookieBackend, CookieOptions, SameSite, StorageBackend,
    StorageEntry, StorageError, StorageWriteOp, StoreWriteOp,
};
use nativeview_storage_web::{
    BroadcastTransport, BrowserBroadcastChannel, BrowserCookieStore, BrowserIndexedDb,
    BrowserSessionStorage,
};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn noop_waker() -> Waker {
    const VTABLE: RawWakerVTable =
        RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
    // SAFETY: No-op vtable never dereferences the null data pointer.
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &VTABLE)) }
}

/// Event-driven future woken directly when `received.len() >= target` (zero arbitrary sleeps).
struct WaitCount {
    buf: Rc<RefCell<Vec<BroadcastPayload>>>,
    waker: Rc<RefCell<Option<Waker>>>,
    target: usize,
}

impl Future for WaitCount {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.buf.borrow().len() >= self.target {
            Poll::Ready(())
        } else {
            *self.waker.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[wasm_bindgen_test]
fn browser_session_storage_and_cookies_live_roundtrip() {
    // 1. Live window.sessionStorage roundtrip + binary payload + clear_namespace.
    let session = BrowserSessionStorage::with_prefix("nv:test:sess_live:v1:");
    session.clear_namespace("app").expect("clear session");

    session.put_str("app", "draft", "hello session").expect("put_str");
    let binary: Vec<u8> = (0u8..=255u8).collect();
    session.put("app", b"bin", &binary).expect("put binary");
    assert_eq!(session.get_str("app", "draft").expect("get_str"), Some("hello session".into()));
    assert_eq!(session.get("app", b"bin").expect("get binary"), Some(binary));
    assert_eq!(session.open("app").expect("open session").key_count, 2);

    session.clear_namespace("app").expect("clear session");
    assert_eq!(session.open("app").expect("open empty").key_count, 0);

    // 2. Live document.cookie roundtrip with special characters, SameSite=Lax, and deletion.
    let cookies = BrowserCookieStore::new();
    let opts = CookieOptions::new().with_path("/").with_max_age(300).with_same_site(SameSite::Lax);
    let val = "theme=dark; locale=en-US 🚀";
    cookies.set("nv_test_pref", val, &opts).expect("set cookie");
    assert_eq!(cookies.get("nv_test_pref").expect("get cookie"), Some(val.into()));
    assert!(cookies.list().expect("list cookies").iter().any(|(k, v)| k == "nv_test_pref" && v == val));

    cookies.delete("nv_test_pref", &opts).expect("delete cookie");
    assert_eq!(cookies.get("nv_test_pref").expect("get deleted"), None);
    assert!(matches!(cookies.set("bad;name", "x", &opts), Err(StorageError::InvalidArg(_))));
}

#[wasm_bindgen_test]
async fn browser_indexed_db_live_transactions_ranges_and_persistence() {
    let db_name = "nv_test_idb_live_v1";
    BrowserIndexedDb::delete_database(db_name)
        .await
        .expect("clean pre-existing test database");
    let bin_256: Vec<u8> = (0u8..=255u8).collect();

    {
        let db = BrowserIndexedDb::open(db_name).expect("open BrowserIndexedDb");
        db.put("records", b"\x00\x01", b"first").await.expect("put 1");
        db.put("records", b"\x00\x02", b"second").await.expect("put 2");
        db.put("records", b"\x01\x00", &bin_256).await.expect("put bin");
        db.put_str("meta", "owner", "nativeview").await.expect("put meta");

        assert_eq!(db.count("records").await.expect("count"), 3);
        assert_eq!(db.get("records", b"\x01\x00").await.expect("get bin"), Some(bin_256.clone()));
        assert_eq!(db.get_str("meta", "owner").await.expect("get meta"), Some("nativeview".into()));

        let scanned = db.scan_prefix("records", b"\x00", 10).await.expect("scan_prefix");
        assert_eq!(
            scanned,
            vec![
                StorageEntry { key: b"\x00\x01".to_vec(), value: b"first".to_vec() },
                StorageEntry { key: b"\x00\x02".to_vec(), value: b"second".to_vec() },
            ]
        );

        db.commit_multi_batch(&[
            StoreWriteOp::Put { store: "records".into(), key: b"\x00\x03".to_vec(), value: b"third".to_vec() },
            StoreWriteOp::Delete { store: "records".into(), key: b"\x00\x01".to_vec() },
            StoreWriteOp::Put { store: "meta".into(), key: b"rev".to_vec(), value: b"2".to_vec() },
        ])
        .await
        .expect("commit_multi_batch");

        db.commit_batch("meta", &[StorageWriteOp::Put { key: b"batch".to_vec(), value: b"ok".to_vec() }])
            .await
            .expect("commit_batch");
        assert_eq!(db.count("records").await.expect("count after multi"), 3);

        // Poll a pending IndexedDB future ONCE to Poll::Pending (registering Promise.then2),
        // then drop mid-flight: must not UAF/panic when the JS Promise settles!
        let mut pending_drop = db.get("records", b"\x00\x03");
        let waker = noop_waker();
        let mut cx = Context::from_waker(&waker);
        assert!(
            matches!(Pin::new(&mut pending_drop).poll(&mut cx), Poll::Pending),
            "live IndexedDB get future must return Poll::Pending"
        );
        drop(pending_drop);
        assert_eq!(db.get("records", b"\x00\x03").await.expect("get after cancel"), Some(b"third".to_vec()));

        // Inject a non-binary value directly into IndexedDB and assert StorageError::Corrupt.
        let inject_bad = js_sys::Function::new_with_args(
            "dbName",
            r#"
            return new Promise((res, rej) => {
              const req = window.indexedDB.open(dbName);
              req.onerror = () => rej(req.error);
              req.onsuccess = () => {
                const db = req.result;
                const tx = db.transaction(["records"], "readwrite");
                tx.objectStore("records").put({ notBytes: true }, new Uint8Array([0xFE, 0xFF]));
                tx.oncomplete = () => { db.close(); res(); };
                tx.onerror = () => { db.close(); rej(tx.error); };
              };
            });
            "#,
        );
        let p: js_sys::Promise = inject_bad
            .call1(&JsValue::UNDEFINED, &JsValue::from_str(db_name))
            .expect("call inject_bad")
            .unchecked_into();
        p.await.expect("commit injected malformed record");
        let bad_res = db.get("records", b"\xFE\xFF").await;
        assert!(matches!(bad_res, Err(StorageError::Corrupt(_))), "expected StorageError::Corrupt, got: {bad_res:?}");
        assert!(db.delete("records", b"\xFE\xFF").await.expect("cleanup bad entry"));
    }

    assert_eq!(BrowserIndexedDb::active_connection_count(), 0, "dropping BrowserIndexedDb must leak 0 connections");

    // Reopen fresh handle and verify full binary persistence before any deletion test runs.
    {
        let db = BrowserIndexedDb::open(db_name).expect("reopen BrowserIndexedDb");
        assert_eq!(db.get("records", b"\x00\x01").await.expect("get deleted"), None);
        assert_eq!(db.get("records", b"\x01\x00").await.expect("get persisted bin"), Some(bin_256));
        assert!(db.delete("records", b"\x00\x03").await.expect("delete existing"));
        assert!(!db.delete("records", b"\x00\x03").await.expect("delete missing"));
        db.clear("records").await.expect("clear records");
        assert_eq!(db.count("records").await.expect("count cleared"), 0);
    }

    assert_eq!(BrowserIndexedDb::active_connection_count(), 0);
    BrowserIndexedDb::delete_database(db_name).await.expect("delete_database");
}

#[wasm_bindgen_test]
async fn browser_indexed_db_competing_upgrades_tx_abort_and_blocked_delete() {
    // 1. Two handles opening the same DB concurrently and requesting distinct missing stores
    //    must serialize upgrades per dbName so neither misses its store or hits VersionError.
    let race_db = "nv_test_idb_race_v1";
    BrowserIndexedDb::delete_database(race_db).await.expect("clean race db");
    {
        let h1 = BrowserIndexedDb::open(race_db).expect("open h1");
        let h2 = BrowserIndexedDb::open(race_db).expect("open h2");
        // Kick off both puts before awaiting either so both enqueue concurrently on `dbChains`.
        let mut f1 = h1.put("store_alpha", b"k1", b"v1");
        let mut f2 = h2.put("store_beta", b"k2", b"v2");
        let waker = noop_waker();
        let mut cx = Context::from_waker(&waker);
        let _ = Pin::new(&mut f1).poll(&mut cx);
        let _ = Pin::new(&mut f2).poll(&mut cx);
        f1.await.expect("h1 store_alpha put must succeed");
        f2.await.expect("h2 store_beta put must succeed");
        assert_eq!(h1.get("store_alpha", b"k1").await.expect("read alpha"), Some(b"v1".to_vec()));
        assert_eq!(h2.get("store_beta", b"k2").await.expect("read beta"), Some(b"v2".to_vec()));
    }
    assert_eq!(BrowserIndexedDb::active_connection_count(), 0);

    // 2. Synchronous enqueue abort inside a readwrite transaction must abort cleanly (no partial commit,
    //    no unhandled rejection) and surface typed QuotaExceededError.
    {
        let db = BrowserIndexedDb::open(race_db).expect("open abort db");
        db.put("store_alpha", b"keep", b"before").await.expect("seed keep");
        let patch = js_sys::Function::new_no_args(
            r#"
            const proto = IDBObjectStore.prototype;
            globalThis.__nvOrigIdbPut = proto.put;
            let n = 0;
            proto.put = function(...args) {
              n++;
              if (n === 2) throw new DOMException("injected quota abort", "QuotaExceededError");
              return globalThis.__nvOrigIdbPut.apply(this, args);
            };
            "#,
        );
        let _ = patch.call0(&JsValue::UNDEFINED);
        let abort_res = db
            .commit_batch(
                "store_alpha",
                &[
                    StorageWriteOp::Put { key: b"keep".to_vec(), value: b"partial".to_vec() },
                    StorageWriteOp::Put { key: b"fail".to_vec(), value: b"boom".to_vec() },
                ],
            )
            .await;
        let _ = js_sys::Function::new_no_args(
            "if (globalThis.__nvOrigIdbPut) { IDBObjectStore.prototype.put = globalThis.__nvOrigIdbPut; delete globalThis.__nvOrigIdbPut; }",
        )
        .call0(&JsValue::UNDEFINED);
        assert!(matches!(abort_res, Err(StorageError::QuotaExceeded(_))), "expected QuotaExceeded abort, got: {abort_res:?}");
        assert_eq!(db.get("store_alpha", b"keep").await.expect("verify rollback"), Some(b"before".to_vec()));
    }
    assert_eq!(BrowserIndexedDb::active_connection_count(), 0);
    BrowserIndexedDb::delete_database(race_db).await.expect("cleanup race db");

    // 3. Blocked deleteDatabase on an independent disposable DB returns StorageError::Unavailable.
    let blocked_db = "nv_test_idb_blocked_disposable_v1";
    BrowserIndexedDb::delete_database(blocked_db).await.expect("clean blocked db");
    let open_blocker = js_sys::Function::new_with_args(
        "dbName",
        r#"
        return new Promise((res, rej) => {
          const req = window.indexedDB.open(dbName, 1);
          req.onerror = () => rej(req.error);
          req.onsuccess = () => { globalThis.__nvIdbBlocker = req.result; res(); };
        });
        "#,
    );
    let bp: js_sys::Promise = open_blocker
        .call1(&JsValue::UNDEFINED, &JsValue::from_str(blocked_db))
        .expect("call open_blocker")
        .unchecked_into();
    bp.await.expect("open raw blocker");
    let blocked = BrowserIndexedDb::delete_database(blocked_db).await;
    let _ = js_sys::Function::new_no_args(
        "if (globalThis.__nvIdbBlocker) { globalThis.__nvIdbBlocker.close(); delete globalThis.__nvIdbBlocker; }",
    )
    .call0(&JsValue::UNDEFINED);
    assert!(matches!(blocked, Err(StorageError::Unavailable(_))), "blocked delete_database must return Unavailable, got: {blocked:?}");
    BrowserIndexedDb::delete_database(blocked_db).await.expect("cleanup blocked db");
}

#[wasm_bindgen_test]
async fn browser_broadcast_channel_live_native_and_real_iframe_storage_fallback() {
    assert_eq!(BrowserBroadcastChannel::active_browser_resources(), 0);

    // 1. Live native BroadcastChannel (text + binary Uint8Array, zero self-echo, RAII cleanup).
    {
        let ch1 = BrowserBroadcastChannel::open("nv:test:bc_live").expect("open ch1");
        let ch2 = BrowserBroadcastChannel::open("nv:test:bc_live").expect("open ch2");
        assert_eq!(ch1.transport(), BroadcastTransport::NativeBroadcastChannel);

        let seen1: Rc<RefCell<Vec<BroadcastPayload>>> = Rc::new(RefCell::new(Vec::new()));
        let seen2: Rc<RefCell<Vec<BroadcastPayload>>> = Rc::new(RefCell::new(Vec::new()));
        let waker2: Rc<RefCell<Option<Waker>>> = Rc::new(RefCell::new(None));
        let (s1, s2, w2) = (Rc::clone(&seen1), Rc::clone(&seen2), Rc::clone(&waker2));
        let sub1 = ch1.subscribe(move |msg| s1.borrow_mut().push(msg.payload)).expect("sub1");
        let sub2 = ch2
            .subscribe(move |msg| {
                s2.borrow_mut().push(msg.payload);
                if let Some(w) = w2.borrow_mut().take() { w.wake(); }
            })
            .expect("sub2");

        ch1.post_text("hello-tabs").expect("post_text");
        ch1.post_bytes(&[0xDE, 0xAD, 0xBE, 0xEF]).expect("post_bytes");
        WaitCount { buf: Rc::clone(&seen2), waker: Rc::clone(&waker2), target: 2 }.await;

        assert!(seen1.borrow().is_empty(), "native BroadcastChannel must not echo to sender");
        assert_eq!(
            *seen2.borrow(),
            vec![
                BroadcastPayload::Text("hello-tabs".into()),
                BroadcastPayload::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF]),
            ]
        );

        drop(sub2);
        let ch3 = BrowserBroadcastChannel::open("nv:test:bc_live").expect("open ch3");
        let seen3: Rc<RefCell<Vec<BroadcastPayload>>> = Rc::new(RefCell::new(Vec::new()));
        let waker3: Rc<RefCell<Option<Waker>>> = Rc::new(RefCell::new(None));
        let (s3, w3) = (Rc::clone(&seen3), Rc::clone(&waker3));
        let sub3 = ch3
            .subscribe(move |msg| {
                s3.borrow_mut().push(msg.payload);
                if let Some(w) = w3.borrow_mut().take() { w.wake(); }
            })
            .expect("sub3");
        ch1.post_text("after-unsub").expect("post after unsub");
        WaitCount { buf: Rc::clone(&seen3), waker: Rc::clone(&waker3), target: 1 }.await;
        assert_eq!(seen2.borrow().len(), 2);
        drop(sub3);
        drop(sub1);
    }

    assert_eq!(BrowserBroadcastChannel::active_browser_resources(), 0, "native BroadcastChannel must leak 0 resources");

    // 2. Real same-origin iframe writing localStorage triggers a genuine browser StorageEvent
    //    received by BrowserBroadcastChannel::open_with_storage_fallback (plus same-doc sibling!).
    {
        let fb1 = BrowserBroadcastChannel::open_with_storage_fallback("nv:test:bc_fb").expect("open fb1");
        let fb2 = BrowserBroadcastChannel::open_with_storage_fallback("nv:test:bc_fb").expect("open fb2");
        assert_eq!(fb1.transport(), BroadcastTransport::StorageEventFallback);

        let seen: Rc<RefCell<Vec<BroadcastPayload>>> = Rc::new(RefCell::new(Vec::new()));
        let waker: Rc<RefCell<Option<Waker>>> = Rc::new(RefCell::new(None));
        let (s, w) = (Rc::clone(&seen), Rc::clone(&waker));
        let sub = fb2
            .subscribe(move |msg| {
                s.borrow_mut().push(msg.payload);
                if let Some(wk) = w.borrow_mut().take() { wk.wake(); }
            })
            .expect("sub fb2");

        // Same-document sibling delivery.
        fb1.post_text("same-doc-text").expect("post sibling text");
        fb1.post_bytes(&[9, 8, 7]).expect("post sibling bytes");

        // Real second same-origin document (hidden iframe) writing localStorage -> genuine browser StorageEvent.
        let trigger_iframe = js_sys::Function::new_with_args(
            "key, textEnv, binEnv",
            r#"
            return new Promise((res, rej) => {
              const iframe = document.createElement("iframe");
              iframe.style.display = "none";
              iframe.onload = () => {
                try {
                  const ils = iframe.contentWindow.localStorage;
                  ils.setItem(key, textEnv);
                  ils.removeItem(key);
                  ils.setItem(key, binEnv);
                  ils.removeItem(key);
                  iframe.remove();
                  res();
                } catch (err) {
                  iframe.remove();
                  rej(err);
                }
              };
              document.body.appendChild(iframe);
            });
            "#,
        );
        let p: js_sys::Promise = trigger_iframe
            .call3(
                &JsValue::UNDEFINED,
                &JsValue::from_str("nv:bc:v1:nv:test:bc_fb"),
                &JsValue::from_str(r#"{"__nv":1,"r":"iframe-realm:1","s":999999,"n":"1","b":false,"d":"from-iframe"}"#),
                &JsValue::from_str(r#"{"__nv":1,"r":"iframe-realm:1","s":999999,"n":"2","b":true,"d":"AQID/w=="}"#),
            )
            .expect("call trigger_iframe")
            .unchecked_into();
        p.await.expect("iframe localStorage write");
        WaitCount { buf: Rc::clone(&seen), waker: Rc::clone(&waker), target: 4 }.await;

        assert_eq!(
            *seen.borrow(),
            vec![
                BroadcastPayload::Text("same-doc-text".into()),
                BroadcastPayload::Bytes(vec![9, 8, 7]),
                BroadcastPayload::Text("from-iframe".into()),
                BroadcastPayload::Bytes(vec![1, 2, 3, 255]),
            ]
        );
        let ls = web_sys::window().expect("window").local_storage().expect("ls").expect("ls some");
        assert_eq!(ls.get_item("nv:bc:v1:nv:test:bc_fb").expect("get_item"), None);
        drop(sub);
    }

    assert_eq!(BrowserBroadcastChannel::active_browser_resources(), 0, "storage-event fallback must leak 0 listeners");
}
