//! Comprehensive unit, edge-case, fault-injection, zero-alloc, and zero-leak tests for Phase 1
//! extended storage APIs (`AsyncObjectStore`, `SessionStorage`, `CookieJar`, `BroadcastChannel`).

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_storage::{
    decode_cookie_value, encode_cookie_value, format_http_date, parse_cookie_header,
    prefix_upper_bound, serialize_set_cookie, AsyncObjectStore, BroadcastChannel, BroadcastMessage,
    BroadcastPayload, CookieBackend, CookieJar, CookieOptions, CookieOrigin, DurableObjectStore,
    LocalBroadcastHub, MemoryObjectStore, MemoryStorage, SameSite, SessionStorage, StorageBackend,
    StorageEntry, StorageError, StorageFuture, StorageWriteOp, StoreWriteOp, MAX_BATCH_OPS,
    MAX_BROADCAST_PAYLOAD_BYTES,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_storage::NativeStorage;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn hot_paths_storage_future_and_unsubscribed_broadcast_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let (val, allocs) = count_allocs(|| {
        let fut = StorageFuture::ready(Ok::<u64, StorageError>(42));
        fut.poll_now().expect("ready future resolves immediately").unwrap()
    });
    assert_eq!(val, 42);
    assert_eq!(allocs, 0, "StorageFuture::ready + poll_now must perform 0 heap allocations");

    // Posting on a channel with no OTHER subscribers (even when sender itself subscribes) does 0 allocs!
    let hub = LocalBroadcastHub::new();
    let ch = BroadcastChannel::open_in(Arc::clone(&hub), "hot:path").unwrap();
    let _self_sub = ch.subscribe(|_| {}).unwrap();
    // Warm mutex / channel state once before measuring.
    ch.post_text("warm").unwrap();
    let (_, post_allocs) = count_allocs(|| {
        for _ in 0..16 {
            ch.post_text(black_box("ping")).unwrap();
            ch.post_bytes(black_box(&[1, 2, 3, 4])).unwrap();
        }
    });
    assert_eq!(post_allocs, 0, "post_text/post_bytes with 0 other subscribers must perform 0 heap allocations");

    // Single-subscriber delivery of NONEMPTY owned payloads must perform 0 heap allocations AND
    // preserve exact heap buffer pointer identity (true zero-copy move)!
    let rx = BroadcastChannel::open_in(Arc::clone(&hub), "hot:path").unwrap();
    let seen_ptrs = Arc::new(AtomicUsize::new(0));
    let last_ptr = Arc::new(AtomicUsize::new(0));
    let seen_c = Arc::clone(&seen_ptrs);
    let ptr_c = Arc::clone(&last_ptr);
    let _rx_sub = rx
        .subscribe(move |msg| {
            let p = match &msg.payload {
                BroadcastPayload::Bytes(b) => b.as_ptr() as usize,
                BroadcastPayload::Text(s) => s.as_ptr() as usize,
            };
            ptr_c.store(p, Ordering::Relaxed);
            seen_c.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    let warm_bytes = vec![0xABu8; 64];
    ch.post(BroadcastPayload::Bytes(warm_bytes)).unwrap();

    // Preallocate nonempty payloads OUTSIDE count_allocs and record their heap pointers.
    let pre_bytes: Vec<(Vec<u8>, usize)> = (0..8)
        .map(|i| {
            let v = vec![i as u8; 64];
            let p = v.as_ptr() as usize;
            (v, p)
        })
        .collect();
    let pre_texts: Vec<(String, usize)> = (0..8)
        .map(|i| {
            let s = format!("nonempty-payload-message-{i:02}-0123456789abcdef");
            let p = s.as_ptr() as usize;
            (s, p)
        })
        .collect();

    let (all_ptrs_matched, single_sub_allocs) = count_allocs(|| {
        let mut matched = true;
        for (buf, expected_ptr) in pre_bytes {
            ch.post(BroadcastPayload::Bytes(buf)).unwrap();
            matched &= last_ptr.load(Ordering::Relaxed) == expected_ptr;
        }
        for (txt, expected_ptr) in pre_texts {
            ch.post(BroadcastPayload::Text(txt)).unwrap();
            matched &= last_ptr.load(Ordering::Relaxed) == expected_ptr;
        }
        matched
    });
    assert!(all_ptrs_matched, "single-subscriber delivery must move buffers with identical pointer identity");
    assert_eq!(
        single_sub_allocs, 0,
        "single-subscriber BroadcastChannel::post(nonempty payload) delivery must perform 0 heap allocations"
    );
    assert_eq!(seen_ptrs.load(Ordering::Relaxed), 17);
}

#[test]
fn prefix_upper_bound_handles_empty_normal_and_ff_edges() {
    assert_eq!(prefix_upper_bound(b""), None);
    assert_eq!(prefix_upper_bound(b"\xFF"), None);
    assert_eq!(prefix_upper_bound(b"\xFF\xFF\xFF"), None);
    assert_eq!(prefix_upper_bound(b"a"), Some(b"b".to_vec()));
    assert_eq!(prefix_upper_bound(b"a\xFF"), Some(b"b".to_vec()));
    assert_eq!(prefix_upper_bound(b"\x00\xFE\xFF"), Some(b"\x00\xFF".to_vec()));
}

#[test]
fn durable_object_store_in_memory_atomic_multi_store_and_unbounded_range() {
    let db = DurableObjectStore::in_memory("portable_db").unwrap();
    // Insert MAX_BATCH_OPS + 25 keys before "z/target" to verify get_range scans past first page!
    let total = MAX_BATCH_OPS + 25;
    for chunk_start in (0..total).step_by(512) {
        let end = (chunk_start + 512).min(total);
        let ops: Vec<StorageWriteOp> = (chunk_start..end)
            .map(|i| StorageWriteOp::Put {
                key: format!("a/{i:06}").into_bytes(),
                value: b"v".to_vec(),
            })
            .collect();
        db.commit_batch("items", &ops).poll_now().unwrap().unwrap();
    }
    db.put("items", b"z/target", b"found").poll_now().unwrap().unwrap();
    assert_eq!(db.count("items").poll_now().unwrap().unwrap(), (total + 1) as u64);

    let hits = db
        .get_range("items", Some(b"z/"), None, 10)
        .poll_now()
        .unwrap()
        .unwrap();
    assert_eq!(hits, vec![StorageEntry { key: b"z/target".to_vec(), value: b"found".to_vec() }]);

    // Atomic multi-store validation: invalid 2nd op leaves 1st store completely untouched!
    let err = db
        .commit_multi_batch(&[
            StoreWriteOp::Put { store: "s1".into(), key: b"k1".to_vec(), value: b"should_not_commit".to_vec() },
            StoreWriteOp::Put { store: "s2".into(), key: b"".to_vec(), value: b"bad".to_vec() },
        ])
        .poll_now()
        .unwrap()
        .unwrap_err();
    assert!(matches!(err, StorageError::InvalidArg(_)));
    assert_eq!(db.get("s1", b"k1").poll_now().unwrap().unwrap(), None);

    // Store prefix isolation: "a" vs "ab" must never collide.
    db.put("a", b"k", b"store-a").poll_now().unwrap().unwrap();
    db.put("ab", b"k", b"store-ab").poll_now().unwrap().unwrap();
    assert_eq!(db.get("a", b"k").poll_now().unwrap().unwrap(), Some(b"store-a".to_vec()));
    assert_eq!(db.get("ab", b"k").poll_now().unwrap().unwrap(), Some(b"store-ab".to_vec()));
    assert_eq!(db.count("a").poll_now().unwrap().unwrap(), 1);
    assert_eq!(db.count("ab").poll_now().unwrap().unwrap(), 1);

    // DurableObjectStore::with_backend also supports unbounded count & get_range past MAX_BATCH_OPS
    // across BOTH MemoryStorage AND SessionStorage backends!
    fn assert_unbounded_with_backend<B: StorageBackend>(db_name: &str, backend: B, total: usize) {
        let custom_db = DurableObjectStore::with_backend(db_name, backend).unwrap();
        for chunk_start in (0..total).step_by(512) {
            let end = (chunk_start + 512).min(total);
            let ops: Vec<StorageWriteOp> = (chunk_start..end)
                .map(|i| StorageWriteOp::Put { key: format!("a/{i:06}").into_bytes(), value: b"v".to_vec() })
                .collect();
            custom_db.commit_batch("items", &ops).poll_now().unwrap().unwrap();
        }
        custom_db.put("items", b"z/tail", b"tail-val").poll_now().unwrap().unwrap();
        assert_eq!(custom_db.count("items").poll_now().unwrap().unwrap(), (total + 1) as u64);
        let custom_hits = custom_db.get_range("items", Some(b"z/"), None, 10).poll_now().unwrap().unwrap();
        assert_eq!(custom_hits, vec![StorageEntry { key: b"z/tail".to_vec(), value: b"tail-val".to_vec() }]);
    }
    assert_unbounded_with_backend("custom_mem", MemoryStorage::new(), total);
    assert_unbounded_with_backend("custom_sess", SessionStorage::isolated(), total);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn durable_object_store_persists_on_disk_and_coordinates_shared_handles() {
    let tmp = std::env::temp_dir().join(format!(
        "nv_storage_objstore_{}_{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&tmp);

    {
        let native_kv = NativeStorage::with_root_dir(&tmp);
        native_kv.put("studio_db", b"kv_key", b"kv_val").unwrap();

        let db1 = DurableObjectStore::open(&tmp, "studio_db").expect("open db1");
        let db2 = DurableObjectStore::open(&tmp, "studio_db").expect("open shared db2");
        assert_eq!(db1.db_name(), "studio_db");

        // Opening NativeStorage + DurableObjectStore on the same (root, name) never collides.
        assert_eq!(native_kv.get("studio_db", b"kv_key").unwrap(), Some(b"kv_val".to_vec()));
        assert_eq!(db1.count("docs").poll_now().unwrap().unwrap(), 0);

        db1.put("docs", b"a/01", b"alpha").poll_now().unwrap().unwrap();
        db2.put("docs", b"a/02", b"beta").poll_now().unwrap().unwrap();
        db1.put("docs", b"b/01", b"\x00\x01\xFF").poll_now().unwrap().unwrap();
        db2.put_str("meta", "version", "2026.1").poll_now().unwrap().unwrap();

        // Both shared handles immediately observe each other's writes without WAL clobbering.
        assert_eq!(db1.count("docs").poll_now().unwrap().unwrap(), 3);
        assert_eq!(db2.get_str("meta", "version").poll_now().unwrap().unwrap(), Some("2026.1".to_owned()));
        assert!(matches!(db1.get_str("docs", "b/01").poll_now().unwrap(), Err(StorageError::Corrupt(_))));

        let pref = db1.scan_prefix("docs", b"a/", 10).poll_now().unwrap().unwrap();
        assert_eq!(
            pref,
            vec![
                StorageEntry { key: b"a/01".to_vec(), value: b"alpha".to_vec() },
                StorageEntry { key: b"a/02".to_vec(), value: b"beta".to_vec() },
            ]
        );
        let range = db1.get_range("docs", Some(b"a/02"), Some(b"b/01"), 10).poll_now().unwrap().unwrap();
        assert_eq!(range.len(), 1);
        assert_eq!(range[0].key, b"a/02");

        // Atomic single-WAL multi-store transaction.
        db1.commit_multi_batch(&[
            StoreWriteOp::Put { store: "docs".into(), key: b"a/03".to_vec(), value: b"gamma".to_vec() },
            StoreWriteOp::Delete { store: "docs".into(), key: b"a/01".to_vec() },
            StoreWriteOp::Put { store: "meta".into(), key: b"last_doc".to_vec(), value: b"a/03".to_vec() },
        ])
        .poll_now()
        .unwrap()
        .unwrap();
    }

    // Reopen fresh from disk after both handles dropped and verify full WAL replay.
    {
        let db = DurableObjectStore::open(&tmp, "studio_db").expect("reopen durable object store");
        assert_eq!(db.get("docs", b"a/01").poll_now().unwrap().unwrap(), None);
        assert_eq!(db.get("docs", b"a/03").poll_now().unwrap().unwrap(), Some(b"gamma".to_vec()));
        assert_eq!(db.get("meta", b"last_doc").poll_now().unwrap().unwrap(), Some(b"a/03".to_vec()));
        assert!(db.delete("docs", b"a/02").poll_now().unwrap().unwrap());
        assert!(!db.delete("docs", b"a/02").poll_now().unwrap().unwrap());
        db.clear("docs").poll_now().unwrap().unwrap();
        assert_eq!(db.count("docs").poll_now().unwrap().unwrap(), 0);
        assert_eq!(db.count("meta").poll_now().unwrap().unwrap(), 2);
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn memory_object_store_enforces_quota_atomicity_and_unavailable_faults() {
    let db = MemoryObjectStore::with_quota_bytes("mem_db", 64).unwrap();
    db.put("s1", b"k1", b"12345678").poll_now().unwrap().unwrap();

    let err = db
        .commit_multi_batch(&[
            StoreWriteOp::Put { store: "s1".into(), key: b"k2".to_vec(), value: b"ok".to_vec() },
            StoreWriteOp::Put { store: "s2".into(), key: b"big".to_vec(), value: vec![0xAA; 100] },
        ])
        .poll_now()
        .unwrap()
        .unwrap_err();
    assert!(matches!(err, StorageError::QuotaExceeded(_)), "got {err:?}");
    assert_eq!(db.get("s1", b"k2").poll_now().unwrap().unwrap(), None);
    assert_eq!(db.get("s2", b"big").poll_now().unwrap().unwrap(), None);

    assert!(matches!(db.put("../bad", b"k", b"v").poll_now().unwrap(), Err(StorageError::InvalidArg(_))));
    assert!(matches!(db.put("s1", b"", b"v").poll_now().unwrap(), Err(StorageError::InvalidArg(_))));

    db.set_unavailable(Some("private mode blocked IndexedDB".into()));
    assert!(matches!(db.get("s1", b"k1").poll_now().unwrap(), Err(StorageError::Unavailable(_))));
    assert!(matches!(db.count("s1").poll_now().unwrap(), Err(StorageError::Unavailable(_))));
    db.set_unavailable(None);
    assert_eq!(db.get("s1", b"k1").poll_now().unwrap().unwrap(), Some(b"12345678".to_vec()));
}

#[test]
fn session_storage_supports_typed_helpers_quota_rollback_and_global_scope() {
    let sess = SessionStorage::with_quota_bytes(48);
    sess.put_str("ui", "tab", "inspector").unwrap();
    assert_eq!(sess.get_str("ui", "tab").unwrap(), Some("inspector".into()));
    assert_eq!(sess.len_namespace("ui").unwrap(), 1);
    assert_eq!(sess.keys_namespace("ui").unwrap(), vec![b"tab".to_vec()]);

    let err = sess
        .commit_batch(
            "ui",
            &[
                StorageWriteOp::Put { key: b"small".to_vec(), value: b"1".to_vec() },
                StorageWriteOp::Put { key: b"huge".to_vec(), value: vec![b'x'; 80] },
            ],
        )
        .unwrap_err();
    assert!(matches!(err, StorageError::QuotaExceeded(_)));
    assert_eq!(sess.get("ui", b"small").unwrap(), None);

    sess.commit_batch(
        "ui",
        &[
            StorageWriteOp::Delete { key: b"tab".to_vec() },
            StorageWriteOp::Put { key: b"route".to_vec(), value: b"/settings/profile".to_vec() },
        ],
    )
    .unwrap();
    assert_eq!(sess.get_str("ui", "tab").unwrap(), None);
    assert_eq!(sess.get_str("ui", "route").unwrap(), Some("/settings/profile".into()));

    sess.clear_namespace("ui").unwrap();
    assert_eq!(sess.len_namespace("ui").unwrap(), 0);

    let g1 = SessionStorage::global();
    let g2 = SessionStorage::global();
    g1.put_str("test_global_sess", "k", "v").unwrap();
    assert_eq!(g2.get_str("test_global_sess", "k").unwrap(), Some("v".into()));
    g2.clear_namespace("test_global_sess").unwrap();
}

#[test]
fn cookie_jar_enforces_rfc6265_validation_default_path_origin_delete_and_quotas() {
    let weird = "hello world; a=b, 100% 🚀 \"quoted\"";
    let enc = encode_cookie_value(weird);
    assert!(!enc.contains(';') && !enc.contains(' ') && !enc.contains('"'));
    assert_eq!(decode_cookie_value(&enc), weird);
    assert_eq!(format_http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    assert_eq!(format_http_date(1_709_164_800), "Thu, 29 Feb 2024 00:00:00 GMT");

    let serialized = serialize_set_cookie(
        "session_id",
        weird,
        &CookieOptions::new().with_path("/app").with_max_age(3600).with_same_site(SameSite::Strict).with_secure(true),
    )
    .unwrap();
    assert!(serialized.contains("; Path=/app"));
    assert!(serialized.contains("; Max-Age=3600"));
    assert!(serialized.contains("; SameSite=Strict"));
    assert!(serialized.contains("; Secure"));

    let parsed = parse_cookie_header(&format!("a=1; session_id={enc}; malformed; empty="));
    assert_eq!(parsed, vec![("a".into(), "1".into()), ("session_id".into(), weird.into()), ("empty".into(), "".into())]);

    let opts = CookieOptions::new();
    assert!(matches!(serialize_set_cookie("bad;name", "v", &opts), Err(StorageError::InvalidArg(_))));
    assert!(matches!(serialize_set_cookie("ok", "v", &CookieOptions::new().with_path("/ok; evil=1")), Err(StorageError::InvalidArg(_))));
    assert!(matches!(serialize_set_cookie("ok", "v", &CookieOptions::new().with_same_site(SameSite::None)), Err(StorageError::InvalidArg(_))));
    assert!(matches!(serialize_set_cookie("ok", "v", &CookieOptions::new().with_partitioned(true).with_secure(false)), Err(StorageError::InvalidArg(_))));
    assert!(matches!(serialize_set_cookie("big", &"a".repeat(5000), &opts), Err(StorageError::QuotaExceeded(_))));

    let jar = CookieJar::new(CookieOrigin::new(true, "sub.example.com", "/app/settings"));
    jar.set_clock_secs(Some(1_700_000_000));

    // Omitted path defaults to request directory ("/app"), not "/".
    jar.set("scoped", "dir-default", &CookieOptions::default()).unwrap();
    assert_eq!(jar.get("scoped").unwrap(), Some("dir-default".into()));
    jar.set_origin(CookieOrigin::new(true, "sub.example.com", "/"));
    assert_eq!(jar.get("scoped").unwrap(), None, "omitted-path cookie must stay scoped to /app");
    jar.set_origin(CookieOrigin::new(true, "sub.example.com", "/app/settings"));
    jar.delete("scoped", &CookieOptions::default()).unwrap();
    assert_eq!(jar.get("scoped").unwrap(), None);

    jar.set("theme", "root", &CookieOptions::new().with_path("/")).unwrap();
    jar.set("theme", "app", &CookieOptions::new().with_path("/app")).unwrap();
    assert_eq!(jar.get("theme").unwrap(), Some("app".into()));

    jar.set("org", "acme", &CookieOptions::new().with_domain("example.com")).unwrap();
    assert_eq!(jar.get("org").unwrap(), Some("acme".into()));
    assert!(matches!(jar.set("evil", "1", &CookieOptions::new().with_domain("other.com")), Err(StorageError::InvalidArg(_))));
    assert!(matches!(jar.delete("evil", &CookieOptions::new().with_domain("other.com")), Err(StorageError::InvalidArg(_))));

    jar.set("ephemeral", "yes", &CookieOptions::new().with_max_age(60)).unwrap();
    jar.advance_secs(60);
    assert_eq!(jar.get("ephemeral").unwrap(), None);

    jar.set("sec", "secret", &CookieOptions::new().with_secure(true)).unwrap();
    jar.set_origin(CookieOrigin::new(false, "sub.example.com", "/app/settings"));
    assert_eq!(jar.get("sec").unwrap(), None);
    assert!(matches!(jar.set("sec2", "x", &CookieOptions::new().with_secure(true)), Err(StorageError::Unavailable(_))));
    assert!(matches!(jar.delete("sec", &CookieOptions::new().with_secure(true)), Err(StorageError::Unavailable(_))));

    // Path-scoped clear_all removes only matching cookies; quota cap applies deterministically across the jar.
    jar.set_origin(CookieOrigin::new(true, "sub.example.com", "/app/settings"));
    jar.clear_all().unwrap();
    assert!(jar.list().unwrap().is_empty());

    let quota_jar = CookieJar::new(CookieOrigin::new(true, "sub.example.com", "/"));
    quota_jar.set_max_cookies(2);
    quota_jar.set("c1", "1", &opts).unwrap();
    quota_jar.set("c2", "2", &opts).unwrap();
    assert!(matches!(quota_jar.set("c3", "3", &opts), Err(StorageError::QuotaExceeded(_))));
    quota_jar.delete("c1", &opts).unwrap();
    quota_jar.set("c3", "3", &opts).unwrap();
    assert_eq!(quota_jar.get("c3").unwrap(), Some("3".into()));
}

#[test]
fn broadcast_channel_fans_out_handles_reentrancy_and_drop_callbacks_without_deadlock() {
    let hub = LocalBroadcastHub::new();
    let tab_a = BroadcastChannel::open_in(Arc::clone(&hub), "sync:workspace").unwrap();
    let tab_b = BroadcastChannel::open_in(Arc::clone(&hub), "sync:workspace").unwrap();
    let other_ch = BroadcastChannel::open_in(Arc::clone(&hub), "sync:other").unwrap();

    let seen_a: Arc<Mutex<Vec<BroadcastMessage>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_b: Arc<Mutex<Vec<BroadcastMessage>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_other = Arc::new(AtomicUsize::new(0));

    let a_buf = Arc::clone(&seen_a);
    let sub_a = tab_a.subscribe(move |msg| a_buf.lock().unwrap().push(msg)).unwrap();
    let b_buf = Arc::clone(&seen_b);
    let sub_b = tab_b.subscribe(move |msg| b_buf.lock().unwrap().push(msg)).unwrap();
    let o_cnt = Arc::clone(&seen_other);
    let sub_other = other_ch.subscribe(move |_| { o_cnt.fetch_add(1, Ordering::Relaxed); }).unwrap();

    tab_a.post_text("theme=dark").unwrap();
    let bin: Vec<u8> = (0u8..=255u8).collect();
    tab_a.post_bytes(&bin).unwrap();

    assert!(seen_a.lock().unwrap().is_empty(), "sender must never receive own broadcast");
    assert_eq!(seen_other.load(Ordering::Relaxed), 0);
    {
        let msgs = seen_b.lock().unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].payload, BroadcastPayload::Text("theme=dark".into()));
        assert_eq!(msgs[1].payload, BroadcastPayload::Bytes(bin));
    }

    // Re-entrant post from inside a subscriber callback + Drop impl calling hub on unsubscribe!
    struct DropPoster(Arc<BroadcastChannel>, Arc<AtomicUsize>);
    impl Drop for DropPoster {
        fn drop(&mut self) {
            let _ = self.0.post_text("goodbye-from-drop");
            self.1.fetch_add(1, Ordering::Relaxed);
        }
    }
    let drop_ran = Arc::new(AtomicUsize::new(0));
    let tab_c = Arc::new(BroadcastChannel::open_in(Arc::clone(&hub), "sync:drop").unwrap());
    let tab_d = BroadcastChannel::open_in(Arc::clone(&hub), "sync:drop").unwrap();
    let d_seen = Arc::new(AtomicUsize::new(0));
    let d_seen_c = Arc::clone(&d_seen);
    let sub_d = tab_d.subscribe(move |_| { d_seen_c.fetch_add(1, Ordering::Relaxed); }).unwrap();
    let poster = DropPoster(Arc::clone(&tab_c), Arc::clone(&drop_ran));
    let sub_c = tab_c.subscribe(move |_| { let _ = &poster; }).unwrap();
    drop(sub_c);
    assert_eq!(drop_ran.load(Ordering::Relaxed), 1);
    assert_eq!(d_seen.load(Ordering::Relaxed), 1, "callback Drop must run outside hub mutex without deadlock");
    drop(sub_d);

    let too_big = vec![0u8; MAX_BROADCAST_PAYLOAD_BYTES + 1];
    assert!(matches!(tab_a.post_bytes(&too_big), Err(StorageError::QuotaExceeded(_))));
    assert!(matches!(BroadcastChannel::open_in(Arc::clone(&hub), "bad channel!"), Err(StorageError::InvalidArg(_))));

    drop(sub_b);
    tab_a.post_text("after-unsub").unwrap();
    assert_eq!(seen_b.lock().unwrap().len(), 2);

    tab_a.close();
    assert!(tab_a.is_closed());
    assert!(matches!(tab_a.post_text("closed"), Err(StorageError::Unavailable(_))));
    assert!(matches!(tab_a.subscribe(|_| {}), Err(StorageError::Unavailable(_))));

    drop(sub_a);
    drop(sub_other);
    assert_eq!(hub.active_channels(), 0, "hub must prune all empty channels with 0 leaks");
}
