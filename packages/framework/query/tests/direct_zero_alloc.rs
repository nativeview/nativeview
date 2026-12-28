//! Zero-allocation steady-state wire dispatch guard and live loopback HTTP RPC integration
//! tests for [`DirectQueryEngine`].

use core::ffi::c_void;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use nativeview_abi::codec::{ByteReader, ByteWriter, NvDecode, NvEncode};
use nativeview_abi::{
    set_rust_module_event_sink, HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken,
};
use nativeview_query::spec::wire::{dispatch_query_wire, dispatch_query_wire_async};
use nativeview_query::spec::{
    QueryClientConfig, QueryClientHandle, QueryDirtyEvent, QueryEntryState, QueryHybrid,
    QueryOptions, QuerySnapshot, NV_MOD_QUERY_EVENT_SLOTS_CHANGED, NV_MOD_QUERY_METHOD_FETCH,
    NV_MOD_QUERY_METHOD_IS_STALE, NV_MOD_QUERY_METHOD_LIVE_SLOT_COUNT,
    NV_MOD_QUERY_METHOD_RUN_ACTION, NV_MOD_QUERY_SERVICE_ID,
};
use nativeview_query::DirectQueryEngine;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static EVENT_LOG: Mutex<Vec<QueryDirtyEvent>> = Mutex::new(Vec::new());

unsafe extern "C" fn capture_event_sink(
    _ctx: *mut c_void,
    _surface: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    payload_ptr: *const u8,
    payload_len: usize,
) -> i32 {
    if service_id == NV_MOD_QUERY_SERVICE_ID && event_id == NV_MOD_QUERY_EVENT_SLOTS_CHANGED {
        let bytes = if payload_len == 0 || payload_ptr.is_null() {
            &[][..]
        } else {
            // SAFETY: Event emitter passes valid slice for the synchronous duration of the callback.
            unsafe { core::slice::from_raw_parts(payload_ptr, payload_len) }
        };
        let mut r = ByteReader::new(bytes);
        if let Ok(ev) = QueryDirtyEvent::decode(&mut r) {
            EVENT_LOG.lock().expect("event log lock").push(ev);
        }
    }
    NvModStatus::Ok.as_i32()
}

struct MockRpcServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    hits: Arc<AtomicUsize>,
    join: Option<thread::JoinHandle<()>>,
}

impl MockRpcServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        listener.set_nonblocking(true).expect("set nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);

        let join = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = [0u8; 4096];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            continue;
                        }
                        hits_bg.fetch_add(1, Ordering::Relaxed);
                        let req_text = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req_text.lines().next().unwrap_or("");
                        let path = first_line.split_whitespace().nth(1).unwrap_or("");

                        if path.contains("SlowProc") {
                            thread::sleep(Duration::from_millis(600));
                            let body = b"slow-done";
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/cbor\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(body);
                        } else if path.contains("UpdateUser") {
                            let body = b"updated-ok";
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/cbor\r\nNv-Invalidate: users\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(body);
                        } else {
                            let body = b"user:alice";
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/cbor\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(body);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            stop,
            hits,
            join: Some(join),
        }
    }
}

impl Drop for MockRpcServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn default_opts() -> QueryOptions {
    QueryOptions {
        stale_time_ms: Some(60_000),
        gc_time_ms: Some(300_000),
        retry_count: 0,
        refetch_on_focus: true,
        refetch_on_reconnect: true,
        enabled: None,
    }
}

#[test]
fn steady_state_wire_dispatch_is_zero_alloc_and_http_rpc_works() {
    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(capture_event_sink),
    });
    EVENT_LOG.lock().unwrap().clear();

    let server = MockRpcServer::start();
    let mut engine = DirectQueryEngine::new();
    let client = engine
        .create_client(QueryClientConfig {
            base_url: server.base_url.clone(),
            rpc_prefix: "/rpc".to_owned(),
            default_stale_time_ms: 60_000,
            default_gc_time_ms: 300_000,
            bearer_token: Some("tok-123".to_owned()),
            allow_loopback: true,
            timeout_ms: 5_000,
        })
        .expect("create_client");
    assert_eq!(engine.live_client_count(), 1);

    let handle = engine
        .subscribe(
            client,
            "app.v1.Users/Get",
            b"id=42",
            vec!["users".to_owned()],
            default_opts(),
        )
        .expect("subscribe");

    let initial = engine.read(client, handle).expect("read");
    assert_eq!(initial.state, QueryEntryState::Pending);

    // Pre-encode steady-state wire requests outside the zero-alloc window.
    let mut req_stale = ByteWriter::new();
    client.raw().encode(&mut req_stale).unwrap();
    handle.encode(&mut req_stale).unwrap();

    let mut req_slots = ByteWriter::new();
    client.raw().encode(&mut req_slots).unwrap();

    // Warm up once, then measure steady-state 0-alloc wire dispatch.
    let mut got_stale = false;
    let mut got_slots = 0u32;
    dispatch_query_wire(
        &mut engine,
        NV_MOD_QUERY_METHOD_IS_STALE,
        req_stale.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            got_stale = bool::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    dispatch_query_wire(
        &mut engine,
        NV_MOD_QUERY_METHOD_LIVE_SLOT_COUNT,
        req_slots.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            got_slots = u32::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_eq!(got_slots, 1);

    let (_, allocs_stale) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_query_wire(
                &mut engine,
                NV_MOD_QUERY_METHOD_IS_STALE,
                req_stale.as_slice(),
                |reply| {
                    let mut r = ByteReader::new(reply);
                    got_stale = bool::decode(&mut r).unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(
        allocs_stale, 0,
        "is_stale steady-state wire dispatch must allocate 0 times"
    );

    let (_, allocs_slots) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_query_wire(
                &mut engine,
                NV_MOD_QUERY_METHOD_LIVE_SLOT_COUNT,
                req_slots.as_slice(),
                |reply| {
                    let mut r = ByteReader::new(reply);
                    got_slots = u32::decode(&mut r).unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(
        allocs_slots, 0,
        "live_slot_count steady-state wire dispatch must allocate 0 times"
    );
    assert_eq!(got_slots, 1);

    // Live EXT-2 async fetch over built-in nativeview-http transport.
    let (tx, rx) = mpsc::channel::<Result<Vec<u8>, String>>();
    dispatch_query_wire_async(
        &mut engine,
        101,
        NV_MOD_QUERY_METHOD_FETCH,
        req_stale.as_slice(),
        Box::new(move |res| {
            let _ = tx.send(res.map(<[u8]>::to_vec).map_err(|e| format!("{e:?}")));
        }),
    );
    let snap_bytes = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("fetch reply")
        .expect("fetch ok");
    let mut r = ByteReader::new(&snap_bytes);
    let snap = QuerySnapshot::decode(&mut r).expect("decode snapshot");
    assert_eq!(snap.state, QueryEntryState::Fresh);
    assert_eq!(snap.data_bytes.as_deref(), Some(b"user:alice".as_slice()));
    assert!(!engine.is_stale(client, handle).unwrap());

    // Live EXT-2 async run_action returning Nv-Invalidate: users -> invalidates slot + emits slots_changed.
    let mut req_action = ByteWriter::new();
    client.raw().encode(&mut req_action).unwrap();
    "app.v1.Users/UpdateUser".encode(&mut req_action).unwrap();
    b"payload".as_slice().encode(&mut req_action).unwrap();
    let (atx, arx) = mpsc::channel::<Result<Vec<u8>, String>>();
    dispatch_query_wire_async(
        &mut engine,
        102,
        NV_MOD_QUERY_METHOD_RUN_ACTION,
        req_action.as_slice(),
        Box::new(move |res| {
            let _ = atx.send(res.map(<[u8]>::to_vec).map_err(|e| format!("{e:?}")));
        }),
    );
    let action_bytes = arx
        .recv_timeout(Duration::from_secs(5))
        .expect("action reply")
        .expect("action ok");
    assert_eq!(action_bytes, b"updated-ok");
    assert!(
        engine.is_stale(client, handle).unwrap(),
        "server Nv-Invalidate must mark slot stale"
    );
    assert!(engine.on_focus(client).unwrap().contains(&handle));
    assert!(engine.on_reconnect(client).unwrap().contains(&handle));

    // Dehydrate / hydrate NV0Q v2 into a fresh client.
    let nv0q = engine.dehydrate(client).expect("dehydrate");
    assert!(nv0q.starts_with(b"NV0Q"));
    let client2 = engine
        .create_client(QueryClientConfig {
            base_url: server.base_url.clone(),
            rpc_prefix: "/rpc".to_owned(),
            default_stale_time_ms: 60_000,
            default_gc_time_ms: 300_000,
            bearer_token: None,
            allow_loopback: true,
            timeout_ms: 5_000,
        })
        .expect("create client2");
    assert_eq!(engine.hydrate(client2, &nv0q).expect("hydrate"), 1);
    let handle2 = engine
        .subscribe(client2, "app.v1.Users/Get", b"id=42", vec![], default_opts())
        .expect("subscribe client2");
    assert_eq!(
        engine.read(client2, handle2).unwrap().data_bytes.as_deref(),
        Some(b"user:alice".as_slice())
    );

    // Cooperative cancellation on SlowProc.
    let slow_h = engine
        .subscribe(client, "app.v1.Users/SlowProc", b"1", vec![], default_opts())
        .expect("subscribe slow");
    let mut req_slow = ByteWriter::new();
    client.raw().encode(&mut req_slow).unwrap();
    slow_h.encode(&mut req_slow).unwrap();
    let (ctx, crx) = mpsc::channel::<Result<Vec<u8>, String>>();
    dispatch_query_wire_async(
        &mut engine,
        103,
        NV_MOD_QUERY_METHOD_FETCH,
        req_slow.as_slice(),
        Box::new(move |res| {
            let _ = ctx.send(res.map(<[u8]>::to_vec).map_err(|e| format!("{e:?}")));
        }),
    );
    thread::sleep(Duration::from_millis(25));
    // Cancel via method_id == 0 sentinel.
    dispatch_query_wire_async(&mut engine, 103, 0, &[], Box::new(|_| {}));
    let _ = crx.recv_timeout(Duration::from_secs(3));
    assert!(server.hits.load(Ordering::Relaxed) >= 2);

    // Verify slots_changed push events fired.
    assert!(
        !EVENT_LOG.lock().unwrap().is_empty(),
        "slots_changed push events must fire on fetch/invalidation/hydrate"
    );

    engine.destroy_client(client2).expect("destroy client2");
    engine.destroy_client(client).expect("destroy client");
    assert_eq!(engine.live_client_count(), 0);
    assert_eq!(
        engine.destroy_client(QueryClientHandle(client.raw())),
        Err(NvModStatus::NullHandle)
    );
    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: None,
    });
}

#[test]
fn direct_query_engine_clear_and_disabled_options_work() {
    let mut engine = DirectQueryEngine::new();
    let client = engine
        .create_client(QueryClientConfig {
            base_url: "http://127.0.0.1:1".to_owned(),
            rpc_prefix: "/rpc".to_owned(),
            default_stale_time_ms: 60_000,
            default_gc_time_ms: 300_000,
            bearer_token: None,
            allow_loopback: true,
            timeout_ms: 1_000,
        })
        .expect("create_client");

    let mut disabled_opts = default_opts();
    disabled_opts.enabled = Some(false);
    let h_disabled = engine
        .subscribe(client, "demo.v1/Disabled", b"a", vec!["t".into()], disabled_opts)
        .expect("subscribe disabled");
    assert!(engine.on_focus(client).expect("on_focus").is_empty());
    assert!(engine.on_reconnect(client).expect("on_reconnect").is_empty());
    assert_eq!(engine.invalidate_all(client).expect("invalidate_all"), 0);

    // Omitting `enabled` (`None`) MUST default to enabled (`true`) and appear in `on_focus()`.
    let h_active = engine
        .subscribe(client, "demo.v1/Active", b"b", vec!["t".into()], default_opts())
        .expect("subscribe active");
    assert_eq!(engine.on_focus(client).expect("on_focus default None"), vec![h_active]);
    assert_eq!(engine.on_reconnect(client).expect("on_reconnect default None"), vec![h_active]);
    assert_eq!(engine.invalidate_all(client).expect("invalidate_all default None"), 1);

    // Out-of-order mixed enabled + disabled subscribers on shared slots (zero-alloc exact tracking):
    // 1. A (`enabled: None`/true) + B (`enabled: Some(false)`) -> A unsubscribes FIRST -> disabled!
    let mut disabled_opts_b = default_opts();
    disabled_opts_b.enabled = Some(false);
    let h_o1_a = engine
        .subscribe(client, "demo.v1/Mix1", b"m1", vec!["t".into()], default_opts())
        .expect("subscribe Mix1 A enabled");
    let h_o1_b = engine
        .subscribe(client, "demo.v1/Mix1", b"m1", vec!["t".into()], disabled_opts_b.clone())
        .expect("subscribe Mix1 B disabled");
    assert_eq!(h_o1_a, h_o1_b);
    assert_eq!(engine.on_focus(client).expect("Mix1 enabled").len(), 2);
    engine
        .unsubscribe_with_enabled(client, h_o1_a, true)
        .expect("unsub Mix1 A (enabled) first");
    assert_eq!(
        engine.on_focus(client).expect("Mix1 becomes disabled after A unmounts"),
        vec![h_active]
    );
    assert_eq!(
        engine.on_reconnect(client).expect("Mix1 skipped on reconnect"),
        vec![h_active]
    );
    assert_eq!(engine.invalidate_all(client).expect("Mix1 skipped on invalidate_all"), 1);
    // Toggle remaining B `false -> true` via adjust_slot_enabled (plus idempotent no-op `(true, true)`).
    engine
        .adjust_slot_enabled(client, h_o1_b, false, true)
        .expect("enable Mix1 B");
    engine
        .adjust_slot_enabled(client, h_o1_b, true, true)
        .expect("idempotent adjust");
    assert_eq!(engine.on_focus(client).expect("Mix1 re-enabled").len(), 2);
    engine
        .unsubscribe_with_enabled(client, h_o1_b, true)
        .expect("unsub Mix1 B");

    // 2. A (`enabled: Some(false)`) + B (`enabled: None`/true) -> A unsubscribes FIRST -> stays enabled!
    let h_o2_a = engine
        .subscribe(client, "demo.v1/Mix2", b"m2", vec!["t".into()], disabled_opts_b)
        .expect("subscribe Mix2 A disabled");
    let h_o2_b = engine
        .subscribe(client, "demo.v1/Mix2", b"m2", vec!["t".into()], default_opts())
        .expect("subscribe Mix2 B enabled");
    assert_eq!(h_o2_a, h_o2_b);
    engine
        .unsubscribe_with_enabled(client, h_o2_a, false)
        .expect("unsub Mix2 A (disabled) first");
    assert_eq!(engine.on_focus(client).expect("Mix2 stays enabled").len(), 2);
    assert_eq!(engine.on_reconnect(client).expect("Mix2 stays on reconnect").len(), 2);
    assert_eq!(engine.invalidate_all(client).expect("Mix2 stays on invalidate_all"), 2);
    engine
        .unsubscribe_with_enabled(client, h_o2_b, true)
        .expect("unsub Mix2 B");

    let h_inactive = engine
        .subscribe(client, "demo.v1/Inactive", b"c", vec!["t".into()], default_opts())
        .expect("subscribe inactive");
    engine
        .set_query_data(client, "demo.v1/Active", b"b", b"ALICE_A")
        .expect("set active");
    engine
        .set_query_data(client, "demo.v1/Inactive", b"c", b"ALICE_I")
        .expect("set inactive");
    engine.unsubscribe(client, h_inactive).expect("unsub inactive");
    assert_eq!(engine.live_slot_count(client).expect("live"), 5);

    engine.clear(client).expect("clear");
    assert_eq!(engine.live_slot_count(client).expect("live after clear"), 2);
    let snap = engine.read(client, h_active).expect("read active");
    assert_eq!(snap.state, QueryEntryState::Pending);
    assert!(snap.data_bytes.is_none());
    assert!(engine.read(client, h_inactive).is_err());
    engine.unsubscribe_with_enabled(client, h_disabled, false).expect("unsub disabled");
    engine.unsubscribe(client, h_active).expect("unsub active");
    engine.destroy_client(client).expect("destroy");
}
