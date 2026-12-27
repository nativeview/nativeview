//! Host integration tests for extended `nativeview-storage-web` APIs:
//! `BrowserSessionStorage`, `BrowserCookieStore`, `BrowserIndexedDb`, and
//! `BrowserBroadcastChannel`.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};

#[cfg(not(target_arch = "wasm32"))]
use nativeview_storage::{BroadcastPayload, LocalBroadcastHub};
use nativeview_storage::{
    AsyncObjectStore, CookieBackend, CookieOptions, SameSite, StorageBackend, StorageError,
    StorageWriteOp, StoreWriteOp,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_storage_web::{BroadcastTransport, BrowserBroadcastChannel};
use nativeview_storage_web::{
    BrowserCookieStore, BrowserIndexedDb, BrowserSessionStorage, DEFAULT_SESSION_KEY_PREFIX,
};

#[test]
fn browser_session_storage_roundtrips_clears_and_isolates_namespaces() {
    let session = BrowserSessionStorage::new();
    assert_eq!(session.key_prefix(), DEFAULT_SESSION_KEY_PREFIX);

    session.put_str("nav", "active_tab", "files").unwrap();
    session.put("nav", b"scroll", &[0x00, 0x01, 0xFE, 0xFF]).unwrap();
    session.put_str("other", "active_tab", "keep").unwrap();

    assert_eq!(session.get_str("nav", "active_tab").unwrap(), Some("files".into()));
    assert_eq!(session.get("nav", b"scroll").unwrap(), Some(vec![0x00, 0x01, 0xFE, 0xFF]));

    assert!(session.remove_str("nav", "active_tab").unwrap());
    assert!(!session.remove_str("nav", "active_tab").unwrap());

    session.clear_namespace("nav").unwrap();
    assert_eq!(session.open("nav").unwrap().key_count, 0);
    assert_eq!(session.get_str("other", "active_tab").unwrap(), Some("keep".into()));
}

#[test]
fn browser_cookie_store_roundtrips_typed_options_and_deletes() {
    let cookies = BrowserCookieStore::new();
    let opts = CookieOptions::new()
        .with_path("/")
        .with_max_age(3600)
        .with_same_site(SameSite::Lax);

    cookies.set("locale", "de-DE; utf8=🚀", &opts).unwrap();
    assert_eq!(cookies.get("locale").unwrap(), Some("de-DE; utf8=🚀".into()));
    assert_eq!(cookies.list().unwrap(), vec![("locale".into(), "de-DE; utf8=🚀".into())]);

    cookies.delete("locale", &opts).unwrap();
    assert_eq!(cookies.get("locale").unwrap(), None);

    assert!(matches!(
        cookies.set("bad;key", "v", &opts),
        Err(StorageError::InvalidArg(_))
    ));
}

#[test]
fn browser_indexed_db_host_fallback_exercises_full_async_object_store_contract() {
    let db = BrowserIndexedDb::open("web_app_db").unwrap();
    assert_eq!(db.db_name(), "web_app_db");

    db.put("blobs", b"\x00\x01", b"zero-one").poll_now().unwrap().unwrap();
    db.put("blobs", b"\x00\x02", b"zero-two").poll_now().unwrap().unwrap();
    db.put("blobs", b"\x01\x00", b"one-zero").poll_now().unwrap().unwrap();

    let scanned = db.scan_prefix("blobs", b"\x00", 10).poll_now().unwrap().unwrap();
    assert_eq!(scanned.len(), 2);
    assert_eq!(scanned[0].key, b"\x00\x01");
    assert_eq!(scanned[1].key, b"\x00\x02");

    db.commit_multi_batch(&[
        StoreWriteOp::Put {
            store: "settings".into(),
            key: b"theme".to_vec(),
            value: b"dark".to_vec(),
        },
        StoreWriteOp::Delete {
            store: "blobs".into(),
            key: b"\x00\x01".to_vec(),
        },
    ])
    .poll_now()
    .unwrap()
    .unwrap();

    assert_eq!(db.count("blobs").poll_now().unwrap().unwrap(), 2);
    assert_eq!(
        db.get_str("settings", "theme").poll_now().unwrap().unwrap(),
        Some("dark".into())
    );
    db.commit_batch(
        "settings",
        &[StorageWriteOp::Put {
            key: b"density".to_vec(),
            value: b"compact".to_vec(),
        }],
    )
    .poll_now()
    .unwrap()
    .unwrap();
    assert_eq!(db.count("settings").poll_now().unwrap().unwrap(), 2);

    db.clear("blobs").poll_now().unwrap().unwrap();
    assert_eq!(db.count("blobs").poll_now().unwrap().unwrap(), 0);
    db.close();
    BrowserIndexedDb::delete_database("web_app_db")
        .poll_now()
        .unwrap()
        .unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn browser_broadcast_channel_host_fallback_delivers_and_cleans_up_listeners() {
    let hub = LocalBroadcastHub::new();
    let ch1 = BrowserBroadcastChannel::open_in(Arc::clone(&hub), "tabs:auth").unwrap();
    let ch2 = BrowserBroadcastChannel::open_in(Arc::clone(&hub), "tabs:auth").unwrap();
    assert_eq!(ch1.transport(), BroadcastTransport::LocalHub);

    let received = Arc::new(Mutex::new(Vec::new()));
    let r = Arc::clone(&received);
    let sub = ch2
        .subscribe(move |msg| r.lock().unwrap().push(msg.payload))
        .unwrap();

    ch1.post_text("signed-out").unwrap();
    ch1.post_bytes(&[1, 2, 3, 4]).unwrap();

    {
        let msgs = received.lock().unwrap();
        assert_eq!(
            *msgs,
            vec![
                BroadcastPayload::Text("signed-out".into()),
                BroadcastPayload::Bytes(vec![1, 2, 3, 4]),
            ]
        );
    }

    sub.unsubscribe();
    ch1.post_text("ignored").unwrap();
    assert_eq!(received.lock().unwrap().len(), 2);
    assert_eq!(hub.active_channels(), 0);
}
