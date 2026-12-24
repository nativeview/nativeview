use super::*;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use nativeview_codec::TransportError;

use crate::sink::direct::NvAsyncBytesDone;
use crate::sink::SurfaceToken;

const TEST_IFACE: InterfaceId = InterfaceId(0x7F01);
const TEST_HASH: u64 = 0x1234_5678_9ABC_DEF0;

struct CounterState {
    calls: AtomicUsize,
    dropped: Arc<AtomicBool>,
}

impl Drop for CounterState {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Release);
    }
}

unsafe extern "C" fn test_sync_bridge(
    ops: *const c_void,
    surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    // SAFETY: Forwarded test bridge contract.
    unsafe {
        dispatch_rust_sync_wire::<CounterState, _>(
            ops,
            surface,
            request_id,
            method_id,
            req_ptr,
            req_len,
            on_done,
            done_ctx,
            TEST_IFACE,
            TEST_HASH,
            |state, mid, req, reply| {
                state.calls.fetch_add(1, Ordering::AcqRel);
                if mid == 1 {
                    reply(req);
                    Ok(())
                } else if mid == 2 {
                    panic!("simulated panic");
                } else {
                    Err(TransportError::Unsupported)
                }
            },
        )
    }
}

unsafe extern "C" fn capture_done(
    ctx: *mut c_void,
    _req_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    // SAFETY: `ctx` points to a local `(i32, Vec<u8>)` in the test.
    let out = unsafe { &mut *ctx.cast::<(i32, Vec<u8>)>() };
    out.0 = status;
    if len > 0 && !ptr.is_null() {
        // SAFETY: Valid slice for the duration of `on_done`.
        out.1 = unsafe { core::slice::from_raw_parts(ptr, len) }.to_vec();
    } else {
        out.1.clear();
    }
}

#[test]
fn handle_dispatches_sync_wire_isolates_panic_and_drops_state() {
    let dropped = Arc::new(AtomicBool::new(false));
    let state = Arc::new(CounterState {
        calls: AtomicUsize::new(0),
        dropped: Arc::clone(&dropped),
    });
    let handle = RustServiceHandle::new(TEST_IFACE, TEST_HASH, state, test_sync_bridge);

    let mut captured = (-99i32, Vec::<u8>::new());
    let payload = b"hello";
    // SAFETY: Valid handle ops and local capture buffer.
    let rc = unsafe {
        test_sync_bridge(
            handle.ops_ptr(),
            SurfaceToken::NULL,
            1,
            1,
            payload.as_ptr(),
            payload.len(),
            capture_done,
            (&raw mut captured).cast(),
        )
    };
    assert_eq!(rc, NvModStatus::Ok.as_i32());
    assert_eq!(captured.0, NvModStatus::Ok.as_i32());
    assert_eq!(captured.1, b"hello");

    // Cancel sentinel (method_id == 0) returns Ok with empty payload.
    // SAFETY: the module handle is live, and `captured` outlives the synchronous call.
    let rc_cancel = unsafe {
        test_sync_bridge(
            handle.ops_ptr(),
            SurfaceToken::NULL,
            2,
            0,
            core::ptr::null(),
            0,
            capture_done,
            (&raw mut captured).cast(),
        )
    };
    assert_eq!(rc_cancel, NvModStatus::Ok.as_i32());
    assert_eq!(captured.0, NvModStatus::Ok.as_i32());
    assert!(captured.1.is_empty());

    // Panic is isolated cleanly as InternalError.
    // SAFETY: the module handle is live, and `captured` outlives the synchronous call.
    let rc_panic = unsafe {
        test_sync_bridge(
            handle.ops_ptr(),
            SurfaceToken::NULL,
            3,
            2,
            core::ptr::null(),
            0,
            capture_done,
            (&raw mut captured).cast(),
        )
    };
    assert_eq!(rc_panic, NvModStatus::InternalError.as_i32());

    assert!(!dropped.load(Ordering::Acquire));
    drop(handle);
    assert!(dropped.load(Ordering::Acquire));
}

#[test]
fn slot_replaces_and_clears_in_process_handle_cleanly() {
    let slot = RuntimeServiceSlot::new();
    let dropped1 = Arc::new(AtomicBool::new(false));
    let h1 = RustServiceHandle::new(
        TEST_IFACE,
        TEST_HASH,
        Arc::new(CounterState {
            calls: AtomicUsize::new(0),
            dropped: Arc::clone(&dropped1),
        }),
        test_sync_bridge,
    );
    assert_eq!(slot.replace_in_process(h1), NvModStatus::Ok);
    assert!(!DirectHostRegistry::global()
        .get_raw(TEST_IFACE, TEST_HASH, RustServiceHandle::ops_size())
        .is_null());

    let dropped2 = Arc::new(AtomicBool::new(false));
    let h2 = RustServiceHandle::new(
        TEST_IFACE,
        TEST_HASH,
        Arc::new(CounterState {
            calls: AtomicUsize::new(0),
            dropped: Arc::clone(&dropped2),
        }),
        test_sync_bridge,
    );
    assert_eq!(slot.replace_in_process(h2), NvModStatus::Ok);
    assert!(dropped1.load(Ordering::Acquire));
    assert!(!dropped2.load(Ordering::Acquire));

    slot.clear_in_process();
    assert!(dropped2.load(Ordering::Acquire));
    assert!(DirectHostRegistry::global()
        .get_raw(TEST_IFACE, TEST_HASH, RustServiceHandle::ops_size())
        .is_null());
}
