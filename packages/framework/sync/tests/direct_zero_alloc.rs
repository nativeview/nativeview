//! Zero-allocation steady-state wire dispatch guard and end-to-end EXT-3/EXT-4/EXT-5 wire tests
//! for `nativeview-sync`'s `impl = "rust"` Direct-FFI dispatcher.

use core::ffi::c_void;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use nativeview_abi::codec::{ByteReader, ByteWriter, NvDecode, NvEncode, SliceWriter, TransportError};
use nativeview_abi::{
    set_rust_module_event_sink, HostServiceId, NvDirectEventSink, SurfaceToken,
};
use nativeview_sync::spec::wire::dispatch_sync_wire;
use nativeview_sync::spec::{
    PeerPresence, RoomDirtyEvent, RoomStatus, SyncListItem, SyncOpId, SyncRoomHandle, SyncValue,
    NV_MOD_SYNC_EVENT_DOC_CHANGED, NV_MOD_SYNC_EVENT_OUTBOUND_READY,
    NV_MOD_SYNC_EVENT_PRESENCE_CHANGED, NV_MOD_SYNC_METHOD_CONNECT,
    NV_MOD_SYNC_METHOD_COUNTER_DECREMENT, NV_MOD_SYNC_METHOD_COUNTER_INCREMENT,
    NV_MOD_SYNC_METHOD_COUNTER_VALUE, NV_MOD_SYNC_METHOD_CREATE_ROOM,
    NV_MOD_SYNC_METHOD_DESTROY_ROOM, NV_MOD_SYNC_METHOD_EXPORT_SNAPSHOT,
    NV_MOD_SYNC_METHOD_GET_LWW, NV_MOD_SYNC_METHOD_INGEST_PRESENCE_FRAME,
    NV_MOD_SYNC_METHOD_INGEST_SYNC_FRAME, NV_MOD_SYNC_METHOD_LIST_DELETE,
    NV_MOD_SYNC_METHOD_LIST_PUSH, NV_MOD_SYNC_METHOD_LIST_READ,
    NV_MOD_SYNC_METHOD_LIVE_ROOM_COUNT, NV_MOD_SYNC_METHOD_PEERS,
    NV_MOD_SYNC_METHOD_POLL_PRESENCE_FRAME, NV_MOD_SYNC_METHOD_POP_SYNC_OUTBOUND,
    NV_MOD_SYNC_METHOD_SET_CURSOR, NV_MOD_SYNC_METHOD_SET_LWW,
    NV_MOD_SYNC_METHOD_SET_PRESENCE_META, NV_MOD_SYNC_METHOD_STATUS, NV_MOD_SYNC_SERVICE_ID,
};
use nativeview_sync::DirectSyncEngine;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static TEST_LOCK: Mutex<()> = Mutex::new(());
static OUTBOUND_EVENTS: AtomicUsize = AtomicUsize::new(0);
static DOC_EVENTS: Mutex<Vec<RoomDirtyEvent>> = Mutex::new(Vec::new());
static PRESENCE_EVENTS: Mutex<Vec<(u64, Vec<PeerPresence>)>> = Mutex::new(Vec::new());

unsafe extern "C" fn capture_event_sink(
    _ctx: *mut c_void,
    _surface: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    payload_ptr: *const u8,
    payload_len: usize,
) -> i32 {
    if service_id != NV_MOD_SYNC_SERVICE_ID {
        return 0;
    }
    let slice = if payload_ptr.is_null() || payload_len == 0 {
        &[]
    } else {
        // SAFETY: Valid payload slice passed synchronously by generated `emit_sync_*`.
        unsafe { core::slice::from_raw_parts(payload_ptr, payload_len) }
    };
    match event_id {
        NV_MOD_SYNC_EVENT_OUTBOUND_READY => {
            OUTBOUND_EVENTS.fetch_add(1, Ordering::SeqCst);
        }
        NV_MOD_SYNC_EVENT_DOC_CHANGED => {
            let mut r = ByteReader::new(slice);
            if let Ok(ev) = RoomDirtyEvent::decode(&mut r) {
                DOC_EVENTS.lock().expect("lock").push(ev);
            }
        }
        NV_MOD_SYNC_EVENT_PRESENCE_CHANGED => {
            let mut r = ByteReader::new(slice);
            if let (Ok(room_id), Ok(peers)) = (u64::decode(&mut r), Vec::<PeerPresence>::decode(&mut r))
            {
                PRESENCE_EVENTS.lock().expect("lock").push((room_id, peers));
            }
        }
        _ => {}
    }
    0
}

unsafe extern "C" fn noop_zero_alloc_sink(
    _ctx: *mut c_void,
    _surface: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    _payload_ptr: *const u8,
    _payload_len: usize,
) -> i32 {
    if service_id == NV_MOD_SYNC_SERVICE_ID && event_id == NV_MOD_SYNC_EVENT_OUTBOUND_READY {
        OUTBOUND_EVENTS.fetch_add(1, Ordering::SeqCst);
    }
    0
}

fn call_wire<T: NvDecode>(
    engine: &mut DirectSyncEngine,
    method_id: u32,
    req: &[u8],
) -> Result<T, TransportError> {
    let mut decoded: Option<T> = None;
    dispatch_sync_wire(engine, method_id, req, |reply| {
        let mut r = ByteReader::new(reply);
        decoded = Some(T::decode(&mut r).expect("decode reply"));
        r.finish().expect("trailing reply bytes");
    })?;
    Ok(decoded.expect("reply delivered"))
}

fn call_wire_bytes(
    engine: &mut DirectSyncEngine,
    method_id: u32,
    req: &[u8],
) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    dispatch_sync_wire(engine, method_id, req, |reply| {
        out = reply.to_vec();
    })?;
    Ok(out)
}

fn call_wire_opt_bytes(
    engine: &mut DirectSyncEngine,
    method_id: u32,
    req: &[u8],
) -> Result<Option<Vec<u8>>, TransportError> {
    let mut out = None;
    dispatch_sync_wire(engine, method_id, req, |reply| {
        out = match reply.first() {
            Some(0) => {
                assert_eq!(reply.len(), 1);
                None
            }
            Some(1) => Some(reply[1..].to_vec()),
            other => unreachable!("unexpected Option<Bytes> tag: {other:?}"),
        };
    })?;
    Ok(out)
}

#[test]
fn direct_sync_wire_zero_alloc_and_full_crdt_event_lifecycle() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    OUTBOUND_EVENTS.store(0, Ordering::SeqCst);
    DOC_EVENTS.lock().expect("lock").clear();
    PRESENCE_EVENTS.lock().expect("lock").clear();

    // Positive probe: verify CountingAlloc detects an intentional heap allocation.
    let (_, probe_allocs) = count_allocs(|| {
        let v: Vec<u8> = Vec::with_capacity(64);
        black_box(v.capacity())
    });
    assert!(
        probe_allocs > 0,
        "positive probe failed: expected CountingAlloc > 0, got {probe_allocs}"
    );

    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(capture_event_sink),
    });

    let mut engine = DirectSyncEngine::new();

    // 1. Create two rooms (Alice and Bob) using EXT-4 handles.
    let mut w = ByteWriter::new();
    "design-review".encode(&mut w).unwrap();
    let alice: SyncRoomHandle = call_wire(&mut engine, NV_MOD_SYNC_METHOD_CREATE_ROOM, w.as_slice()).unwrap();

    let mut w = ByteWriter::new();
    "design-review".encode(&mut w).unwrap();
    let bob: SyncRoomHandle = call_wire(&mut engine, NV_MOD_SYNC_METHOD_CREATE_ROOM, w.as_slice()).unwrap();

    let live: u32 = call_wire(&mut engine, NV_MOD_SYNC_METHOD_LIVE_ROOM_COUNT, &[]).unwrap();
    assert_eq!(live, 2);

    // 2. EXT-5 tagged enum SyncValue: test every variant via set_lww / get_lww.
    let variants = [
        ("k.null", SyncValue::Null),
        ("k.bool", SyncValue::Bool(true)),
        ("k.u32", SyncValue::Uint32(42)),
        ("k.u64", SyncValue::Uint64(9_000_000_000)),
        ("k.i64", SyncValue::Int64(-12345)),
        ("k.text", SyncValue::Text("Launch Plan".to_owned())),
        ("k.bytes", SyncValue::Bytes(vec![0xde, 0xad, 0xbe, 0xef])),
    ];
    let mut author = None;
    for (idx, (k, v)) in variants.iter().enumerate() {
        let mut w = ByteWriter::new();
        alice.encode(&mut w).unwrap();
        (*k).encode(&mut w).unwrap();
        v.encode(&mut w).unwrap();
        (1_000u64 + idx as u64).encode(&mut w).unwrap();
        let op: SyncOpId = call_wire(&mut engine, NV_MOD_SYNC_METHOD_SET_LWW, w.as_slice()).unwrap();
        let author = *author.get_or_insert(op.peer_id);
        assert_eq!((op.peer_id, op.seq), (author, idx as u64 + 1));

        let mut rw = ByteWriter::new();
        alice.encode(&mut rw).unwrap();
        (*k).encode(&mut rw).unwrap();
        let got: Option<SyncValue> = call_wire(&mut engine, NV_MOD_SYNC_METHOD_GET_LWW, rw.as_slice()).unwrap();
        assert_eq!(got.as_ref(), Some(v));
    }
    assert_eq!(DOC_EVENTS.lock().expect("lock").len(), variants.len());

    // 3. RGA ordered list push / read / delete.
    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    "tasks".encode(&mut w).unwrap();
    SyncValue::Text("Ship SDK".to_owned()).encode(&mut w).unwrap();
    let item1: SyncOpId = call_wire(&mut engine, NV_MOD_SYNC_METHOD_LIST_PUSH, w.as_slice()).unwrap();

    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    "tasks".encode(&mut w).unwrap();
    SyncValue::Text("Write docs".to_owned()).encode(&mut w).unwrap();
    let _item2: SyncOpId = call_wire(&mut engine, NV_MOD_SYNC_METHOD_LIST_PUSH, w.as_slice()).unwrap();

    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    "tasks".encode(&mut w).unwrap();
    item1.encode(&mut w).unwrap();
    let _del: SyncOpId = call_wire(&mut engine, NV_MOD_SYNC_METHOD_LIST_DELETE, w.as_slice()).unwrap();

    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    "tasks".encode(&mut w).unwrap();
    let items: Vec<SyncListItem> = call_wire(&mut engine, NV_MOD_SYNC_METHOD_LIST_READ, w.as_slice()).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].value, SyncValue::Text("Write docs".to_owned()));

    // 4. PN-Counter increment / decrement / read.
    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    "likes".encode(&mut w).unwrap();
    10u64.encode(&mut w).unwrap();
    let _: SyncOpId = call_wire(&mut engine, NV_MOD_SYNC_METHOD_COUNTER_INCREMENT, w.as_slice()).unwrap();

    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    "likes".encode(&mut w).unwrap();
    3u64.encode(&mut w).unwrap();
    let _: SyncOpId = call_wire(&mut engine, NV_MOD_SYNC_METHOD_COUNTER_DECREMENT, w.as_slice()).unwrap();

    // 5. Cross-peer snapshot convergence (export_snapshot -> ingest_sync_frame) + doc_changed event.
    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    let snap: Vec<u8> = call_wire_bytes(&mut engine, NV_MOD_SYNC_METHOD_EXPORT_SNAPSHOT, w.as_slice()).unwrap();

    let prev_doc_events = DOC_EVENTS.lock().expect("lock").len();
    let mut w = ByteWriter::new();
    bob.encode(&mut w).unwrap();
    snap.as_slice().encode(&mut w).unwrap();
    2_000u64.encode(&mut w).unwrap();
    let (): () = call_wire(&mut engine, NV_MOD_SYNC_METHOD_INGEST_SYNC_FRAME, w.as_slice()).unwrap();
    assert!(
        DOC_EVENTS.lock().expect("lock").len() > prev_doc_events,
        "ingest_sync_frame must push doc_changed"
    );

    let mut w = ByteWriter::new();
    bob.encode(&mut w).unwrap();
    "k.text".encode(&mut w).unwrap();
    let bob_title: Option<SyncValue> = call_wire(&mut engine, NV_MOD_SYNC_METHOD_GET_LWW, w.as_slice()).unwrap();
    assert_eq!(bob_title, Some(SyncValue::Text("Launch Plan".to_owned())));

    let mut w = ByteWriter::new();
    bob.encode(&mut w).unwrap();
    "likes".encode(&mut w).unwrap();
    let bob_likes: i64 = call_wire(&mut engine, NV_MOD_SYNC_METHOD_COUNTER_VALUE, w.as_slice()).unwrap();
    assert_eq!(bob_likes, 7);

    // 6. Presence round-trip (set_cursor + set_presence_meta -> poll_presence_frame -> ingest_presence_frame -> presence_changed).
    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    b"alice-meta".as_slice().encode(&mut w).unwrap();
    let (): () = call_wire(&mut engine, NV_MOD_SYNC_METHOD_SET_PRESENCE_META, w.as_slice()).unwrap();

    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    120.5f32.encode(&mut w).unwrap();
    240.25f32.encode(&mut w).unwrap();
    let (): () = call_wire(&mut engine, NV_MOD_SYNC_METHOD_SET_CURSOR, w.as_slice()).unwrap();

    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    3_000u64.encode(&mut w).unwrap();
    let presence_frame: Option<Vec<u8>> =
        call_wire_opt_bytes(&mut engine, NV_MOD_SYNC_METHOD_POLL_PRESENCE_FRAME, w.as_slice()).unwrap();
    let presence_bytes = presence_frame.expect("presence frame emitted");

    let mut w = ByteWriter::new();
    bob.encode(&mut w).unwrap();
    presence_bytes.as_slice().encode(&mut w).unwrap();
    3_010u64.encode(&mut w).unwrap();
    let applied: u32 = call_wire(&mut engine, NV_MOD_SYNC_METHOD_INGEST_PRESENCE_FRAME, w.as_slice()).unwrap();
    assert_eq!(applied, 1);

    let mut w = ByteWriter::new();
    bob.encode(&mut w).unwrap();
    let peers: Vec<PeerPresence> = call_wire(&mut engine, NV_MOD_SYNC_METHOD_PEERS, w.as_slice()).unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].peer_id, author.expect("author"));
    assert_eq!(peers[0].meta, b"alice-meta");
    assert_eq!(peers[0].cursor_x, Some(120.5));
    assert_eq!(peers[0].cursor_y, Some(240.25));
    assert_eq!(PRESENCE_EVENTS.lock().expect("lock").len(), 1);

    // 7. Connect queues outbound JoinRoom frame and emits outbound_ready.
    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    let (): () = call_wire(&mut engine, NV_MOD_SYNC_METHOD_CONNECT, w.as_slice()).unwrap();
    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    let out_frame: Option<Vec<u8>> =
        call_wire_opt_bytes(&mut engine, NV_MOD_SYNC_METHOD_POP_SYNC_OUTBOUND, w.as_slice()).unwrap();
    assert!(out_frame.is_some(), "connect must queue JoinRoom frame");

    // 8. ZERO-ALLOC STEADY-STATE GUARD under CountingAlloc:
    //    `status`, `counter_value`, AND `set_cursor` (including EXT-3 `outbound_ready` push event!)
    //    must perform 0 heap allocations through the full wire dispatcher.
    set_rust_module_event_sink(NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: Some(noop_zero_alloc_sink),
    });

    let mut req_buf = [0u8; 128];
    let status_len = {
        let mut sw = SliceWriter::new(&mut req_buf);
        alice.encode(&mut sw).unwrap();
        sw.written().len()
    };
    let mut got_status = RoomStatus::Offline;
    let (_, allocs_status) = count_allocs(|| {
        dispatch_sync_wire(&mut engine, NV_MOD_SYNC_METHOD_STATUS, &req_buf[..status_len], |reply| {
            let mut r = ByteReader::new(reply);
            got_status = RoomStatus::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_status, 0, "status wire dispatch must allocate 0 times");
    assert_eq!(got_status, RoomStatus::Connecting);

    let counter_len = {
        let mut sw = SliceWriter::new(&mut req_buf);
        alice.encode(&mut sw).unwrap();
        "likes".encode(&mut sw).unwrap();
        sw.written().len()
    };
    let mut got_count = 0i64;
    let (_, allocs_counter) = count_allocs(|| {
        dispatch_sync_wire(
            &mut engine,
            NV_MOD_SYNC_METHOD_COUNTER_VALUE,
            &req_buf[..counter_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_count = i64::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_counter, 0, "counter_value wire dispatch must allocate 0 times");
    assert_eq!(got_count, 7);

    let cursor_len = {
        let mut sw = SliceWriter::new(&mut req_buf);
        alice.encode(&mut sw).unwrap();
        300.0f32.encode(&mut sw).unwrap();
        400.0f32.encode(&mut sw).unwrap();
        sw.written().len()
    };
    let before_out = OUTBOUND_EVENTS.load(Ordering::SeqCst);
    let (_, allocs_cursor) = count_allocs(|| {
        dispatch_sync_wire(
            &mut engine,
            NV_MOD_SYNC_METHOD_SET_CURSOR,
            &req_buf[..cursor_len],
            |_reply| {},
        )
        .unwrap();
    });
    assert_eq!(
        allocs_cursor, 0,
        "set_cursor + outbound_ready push event must allocate 0 times"
    );
    assert_eq!(OUTBOUND_EVENTS.load(Ordering::SeqCst), before_out + 1);

    // 9. EXT-4 handle close, double-close, and use-after-close fail cleanly.
    let mut w = ByteWriter::new();
    alice.encode(&mut w).unwrap();
    let (): () = call_wire(&mut engine, NV_MOD_SYNC_METHOD_DESTROY_ROOM, w.as_slice()).unwrap();
    assert!(call_wire::<()>(&mut engine, NV_MOD_SYNC_METHOD_DESTROY_ROOM, w.as_slice()).is_err());
    assert!(call_wire::<RoomStatus>(&mut engine, NV_MOD_SYNC_METHOD_STATUS, w.as_slice()).is_err());

    let mut w = ByteWriter::new();
    bob.encode(&mut w).unwrap();
    let (): () = call_wire(&mut engine, NV_MOD_SYNC_METHOD_DESTROY_ROOM, w.as_slice()).unwrap();
    let live_after: u32 = call_wire(&mut engine, NV_MOD_SYNC_METHOD_LIVE_ROOM_COUNT, &[]).unwrap();
    assert_eq!(live_after, 0);

    set_rust_module_event_sink(NvDirectEventSink::EMPTY);
}
