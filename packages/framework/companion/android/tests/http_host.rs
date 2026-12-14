//! Integration tests for `nv_companion_android::http_host`:
//! - Exact wire `request_id` cancellation via `method_id == 0`
//! - `allow_local_dev` policy mismatch rejection on re-entry
//! - Non-blocking `unregister_http_host()` (off-thread `DirectHttpEngine` teardown)
//! - Wire bridge error handling and panic containment.

use core::ffi::c_void;
use std::io::Read;
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use nativeview_abi::codec::NvEncode;
use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, InterfaceId, NvModStatus,
    SurfaceToken,
};
use nativeview_http::{
    HttpMethod, HttpRequest, NV_MOD_HTTP_METHOD_SEND, NV_MOD_HTTP_SCHEMA_HASH,
    NV_MOD_HTTP_SERVICE_ID,
};
use nv_companion_android::{register_http_host, unregister_http_host};

struct DoneReply {
    request_id: u64,
    status: i32,
}

unsafe extern "C" fn send_reply(
    ctx: *mut c_void,
    request_id: u64,
    status: i32,
    _ptr: *const u8,
    _len: usize,
) {
    // SAFETY: Test passes a live `Box::into_raw` `mpsc::Sender<DoneReply>` and reclaims it after join.
    let tx = unsafe { &*ctx.cast::<mpsc::Sender<DoneReply>>() };
    let _ = tx.send(DoneReply { request_id, status });
}

#[test]
fn http_host_policy_mismatch_wire_cancel_and_nonblocking_teardown() {
    let iface = InterfaceId(NV_MOD_HTTP_SERVICE_ID.0);
    let min_ops_size = core::mem::size_of::<DirectOpsHeader>();

    // 1. Mismatched `allow_local_dev` re-entry must be rejected without mutating refcount.
    assert_eq!(register_http_host(false), NvModStatus::Ok);
    assert_eq!(register_http_host(true), NvModStatus::InvalidArg);
    assert_eq!(register_http_host(false), NvModStatus::Ok);
    assert_eq!(unregister_http_host(), NvModStatus::Ok);
    assert!(DirectHostRegistry::global()
        .acquire_raw(iface, NV_MOD_HTTP_SCHEMA_HASH, min_ops_size)
        .is_some());
    assert_eq!(unregister_http_host(), NvModStatus::Ok);
    assert!(DirectHostRegistry::global()
        .acquire_raw(iface, NV_MOD_HTTP_SCHEMA_HASH, min_ops_size)
        .is_none());

    // 2. Re-register with `allow_local_dev = true` and verify exact `request_id` wire cancellation.
    assert_eq!(register_http_host(true), NvModStatus::Ok);
    let (ops, keep_alive) = DirectHostRegistry::global()
        .acquire_raw(iface, NV_MOD_HTTP_SCHEMA_HASH, min_ops_size)
        .expect("HTTP host ops registered");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let addr = listener.local_addr().expect("local addr");
    let (accepted_tx, accepted_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 256];
            let _ = stream.read(&mut buf);
            let _ = accepted_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        }
    });

    let req = HttpRequest {
        method: HttpMethod::Get,
        url: format!("http://{addr}/slow"),
        headers: Vec::new(),
        body: Vec::new(),
        timeout_ms: 10_000,
        follow_redirects: false,
        max_response_bytes: 0,
    };
    let wire_req = req.encode_to_vec().expect("encode HttpRequest");

    let (done_tx, done_rx) = mpsc::channel::<DoneReply>();
    let done_tx_ptr = Box::into_raw(Box::new(done_tx)).cast::<c_void>();
    let wire_request_id: u64 = 4242;

    // SAFETY: `ops` is pinned by `keep_alive`; `done_tx_ptr` stays live until after `done_rx` completes.
    let start_rc = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            wire_request_id,
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            ops,
            SurfaceToken::NULL,
            NV_MOD_HTTP_METHOD_SEND,
            &wire_req,
            send_reply,
            done_tx_ptr,
        )
    };
    assert_eq!(start_rc, NvModStatus::Ok.as_i32());

    // Wait until the worker thread has actually connected to our stalled server.
    accepted_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("worker connected to loopback server");

    // Cancel using the exact DirectWireDispatcher `request_id` (`4242`).
    let (cancel_tx, cancel_rx) = mpsc::channel::<DoneReply>();
    let cancel_tx_ptr = Box::into_raw(Box::new(cancel_tx)).cast::<c_void>();
    let cancel_payload = wire_request_id.to_le_bytes();
    // SAFETY: `ops` is pinned by `keep_alive`; `cancel_tx_ptr` is reclaimed after the synchronous call.
    let cancel_rc = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            9999,
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            ops,
            SurfaceToken::NULL,
            0,
            &cancel_payload,
            send_reply,
            cancel_tx_ptr,
        )
    };
    assert_eq!(cancel_rc, NvModStatus::Ok.as_i32());
    let cancel_reply = cancel_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("cancel ack");
    assert_eq!(cancel_reply.status, NvModStatus::Ok.as_i32());
    // SAFETY: `cancel_tx_ptr` is no longer referenced after synchronous cancel returned.
    unsafe { drop(Box::from_raw(cancel_tx_ptr.cast::<mpsc::Sender<DoneReply>>())) };

    // The in-flight HTTP request must terminate promptly with `Cancelled` (well before 10s timeout).
    let req_reply = done_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("cancelled HTTP request reply");
    assert_eq!(req_reply.request_id, wire_request_id);
    assert_eq!(req_reply.status, NvModStatus::Cancelled.as_i32());
    // SAFETY: Request `4242` already completed; reclaim sender box.
    unsafe { drop(Box::from_raw(done_tx_ptr.cast::<mpsc::Sender<DoneReply>>())) };

    // 3. Unsupported method_id and malformed cancel payload deliver structured error statuses.
    let (err_tx, err_rx) = mpsc::channel::<DoneReply>();
    let err_tx_ptr = Box::into_raw(Box::new(err_tx)).cast::<c_void>();
    // SAFETY: `ops` is pinned by `keep_alive`; `method_id == 999` invokes `on_done` synchronously.
    let unsupported_rc = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            7777,
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            ops,
            SurfaceToken::NULL,
            999,
            &[],
            send_reply,
            err_tx_ptr,
        )
    };
    assert_eq!(unsupported_rc, NvModStatus::Ok.as_i32());
    let unsupported_reply = err_rx.recv_timeout(Duration::from_secs(1)).expect("unsupported reply");
    assert_eq!(unsupported_reply.request_id, 7777);
    assert_eq!(unsupported_reply.status, NvModStatus::Unsupported.as_i32());

    // SAFETY: `ops` is pinned by `keep_alive`; malformed 3-byte cancel payload invokes `on_done` synchronously.
    let bad_cancel_rc = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            7778,
            iface,
            NV_MOD_HTTP_SCHEMA_HASH,
            ops,
            SurfaceToken::NULL,
            0,
            &[1, 2, 3],
            send_reply,
            err_tx_ptr,
        )
    };
    assert_eq!(bad_cancel_rc, NvModStatus::Ok.as_i32());
    let bad_cancel_reply = err_rx.recv_timeout(Duration::from_secs(1)).expect("bad cancel reply");
    assert_eq!(bad_cancel_reply.request_id, 7778);
    assert_eq!(bad_cancel_reply.status, NvModStatus::InvalidArg.as_i32());
    // SAFETY: All synchronous calls using `err_tx_ptr` have completed.
    unsafe { drop(Box::from_raw(err_tx_ptr.cast::<mpsc::Sender<DoneReply>>())) };

    drop(keep_alive);
    let _ = release_tx.send(());
    let _ = server.join();

    // 4. `unregister_http_host()` must unregister immediately without blocking on worker teardown.
    let start = Instant::now();
    assert_eq!(unregister_http_host(), NvModStatus::Ok);
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "unregister_http_host must return without blocking UI thread"
    );
    assert!(DirectHostRegistry::global()
        .acquire_raw(iface, NV_MOD_HTTP_SCHEMA_HASH, min_ops_size)
        .is_none());
}
