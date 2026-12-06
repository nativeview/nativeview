//! Edge-case tests for the shared Direct-FFI runtime primitives lifted into `nativeview_abi::sink`:
//! - `DirectHostOps` + `DirectClientCore` (`Static` & `Env` routing, rollback, zero-sized `()`)
//! - `BoxedAsyncHost` / `run_boxed_sync_op` / `run_boxed_async_op` / `run_boxed_cancel`
//! - `DirectBatchBuf` + `DirectBatchIter` + `BatchOpDecode` (limits, gen, panic attribution)
//! - `WireClientCore` + `run_wire_to_direct` + `read_validated_wire_slice` + `validate_wire_exact`
//! - `DirectEvent` + `emit_event` / `decode_event`

use core::ffi::c_void;
use core::mem::{size_of, size_of_val};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{
    ByteReader, ByteSink, ByteTransport, CodecError, NvDecode, NvEncode, TransportDoneFn,
    TransportError,
};
use nativeview_abi::{
    decode_event, decode_opt_raw_bytes_ref, decode_opt_raw_str_ref, drop_boxed_async_ctx,
    emit_event, into_boxed_async_ctx, read_validated_wire_slice, run_boxed_async_op,
    run_boxed_async_sync_op, run_boxed_cancel, run_wire_to_direct, send_async_wire,
    validate_wire_exact, BatchError, BatchOpDecode, DirectAsyncRoute, DirectBatchBuf,
    DirectBatchIter, DirectClientCore, DirectEvent, DirectHostOps, HostServiceId, InterfaceId,
    LocalAsyncTable, NvCodec, NvDirectCancelFn, NvDirectEventSink,
    NvDirectHostEnv, NvModStatus, SurfaceId, SurfaceToken, WireClientCore,
    NV_DIRECT_ABI_VERSION,
};

const TEST_SVC: HostServiceId = HostServiceId(0x00AA_BB01);
const TEST_HASH: u64 = 0x1234_5678_9ABC_DEF0;

#[repr(C)]
#[derive(Clone, Copy)]
struct SyncOps {
    abi_version: u32,
    struct_size: u32,
    interface_id: InterfaceId,
    reserved: u32,
    schema_hash: u64,
    host_ctx: *mut c_void,
}

// SAFETY: Test ops table holds immutable C pointers and valid header prefix.
unsafe impl Send for SyncOps {}
// SAFETY: Test ops table is immutable after creation.
unsafe impl Sync for SyncOps {}

// SAFETY: `SyncOps` starts with the 24-byte `DirectOpsHeader` layout.
unsafe impl DirectHostOps for SyncOps {
    const SERVICE_ID: HostServiceId = TEST_SVC;
    const SCHEMA_HASH: u64 = TEST_HASH;
    fn host_ctx(&self) -> *mut c_void {
        self.host_ctx
    }
}

#[test]
fn direct_client_core_sync_route_is_zero_sized_and_validates_header() {
    assert_eq!(size_of::<()>(), 0);
    let ops = SyncOps {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: size_of::<SyncOps>() as u32,
        interface_id: InterfaceId(TEST_SVC.0),
        reserved: 0,
        schema_hash: TEST_HASH,
        host_ctx: core::ptr::null_mut(),
    };
    let bad_hash = SyncOps {
        schema_hash: TEST_HASH ^ 1,
        ..ops
    };
    let surface = SurfaceToken::new(SurfaceId::new(3, 1), 7);

    // SAFETY: `ops` and `bad_hash` live for the duration of this test.
    assert!(unsafe { DirectClientCore::<SyncOps, ()>::from_static_ops(core::ptr::null(), surface) }.is_none());
    // SAFETY: `bad_hash` has a readable 24-byte header prefix.
    assert!(unsafe { DirectClientCore::<SyncOps, ()>::from_static_ops(&bad_hash, surface) }.is_none());
    // SAFETY: `ops` is valid for the duration of `client`.
    let client = unsafe { DirectClientCore::<SyncOps, ()>::from_static_ops(&ops, surface) }
        .expect("valid sync ops");
    assert_eq!(client.surface(), surface);
    assert_eq!(client.ops().schema_hash, TEST_HASH);
    assert!(size_of_val(&client) < size_of::<DirectClientCore<SyncOps, DirectAsyncRoute>>());
}

type PendingU32Callback = Box<dyn FnOnce(u32) + Send>;

struct MockAsyncBackend {
    cancelled: Mutex<Vec<u64>>,
    pending_cb: Mutex<Option<PendingU32Callback>>,
}

#[test]
fn boxed_async_host_handles_pending_cancel_and_active_cancel_and_panic() {
    let backend = Arc::new(MockAsyncBackend {
        cancelled: Mutex::new(Vec::new()),
        pending_cb: Mutex::new(None),
    });
    let ctx = into_boxed_async_ctx(Arc::clone(&backend));

    // Null ctx -> NullHandle
    // SAFETY: Null pointer is explicitly handled by `run_boxed_async_sync_op`.
    let rc_null =
        unsafe { run_boxed_async_sync_op::<MockAsyncBackend>(core::ptr::null_mut(), |_| 0) };
    assert_eq!(rc_null, NvModStatus::NullHandle.as_i32());

    // Panic inside sync op is caught and returns InternalError
    // SAFETY: `ctx` came from `into_boxed_async_ctx`.
    let rc_panic = unsafe {
        run_boxed_async_sync_op::<MockAsyncBackend>(ctx, |_| panic!("sync boom"))
    };
    assert_eq!(rc_panic, NvModStatus::InternalError.as_i32());

    // Async op: active cancel forwards backend id `77`
    let done_count = Arc::new(AtomicUsize::new(0));
    unsafe extern "C" fn count_done(
        user_ctx: *mut c_void,
        _req_id: u64,
        _status: i32,
        _ptr: *const u8,
        _len: usize,
    ) {
        // SAFETY: Test passes live `&AtomicUsize` as `user_ctx`.
        unsafe { &*user_ctx.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    let done_ptr = Arc::as_ptr(&done_count).cast_mut().cast::<c_void>();
    // SAFETY: `ctx` and `done_ptr` are valid for the test.
    let rc = unsafe {
        run_boxed_async_op::<MockAsyncBackend, (), u32>(
            ctx,
            42,
            Some(count_done),
            done_ptr,
            || Ok(()),
            |b, (), cb| {
                *b.pending_cb.lock().unwrap() = Some(cb);
                Some(77)
            },
            |sender, val| send_async_wire(sender, |w| val.encode(w)),
            |b, bid| b.cancelled.lock().unwrap().push(bid),
        )
    };
    assert_eq!(rc, NvModStatus::Ok.as_i32());

    // SAFETY: `ctx` is live.
    unsafe {
        run_boxed_cancel::<MockAsyncBackend>(ctx, 42, |b, bid| {
            b.cancelled.lock().unwrap().push(bid);
        });
    }
    assert_eq!(*backend.cancelled.lock().unwrap(), vec![77]);

    // Dropping the stashed callback after completion/cancel must not crash; invokes once with Cancelled.
    drop(backend.pending_cb.lock().unwrap().take());
    assert_eq!(done_count.load(Ordering::SeqCst), 1);

    // SAFETY: `ctx` was created by `into_boxed_async_ctx` and is not used after drop.
    unsafe { drop_boxed_async_ctx::<MockAsyncBackend>(ctx) };
}

#[derive(Debug, PartialEq, Eq)]
enum TestOp<'a> {
    Set { key: &'a str, val: u32 },
    Ping,
}

impl<'a> BatchOpDecode<'a> for TestOp<'a> {
    fn decode_op(r: &mut ByteReader<'a>) -> Result<Self, CodecError> {
        match r.read_u16()? {
            1 => Ok(Self::Set {
                key: r.read_str(1024)?,
                val: r.read_u32()?,
            }),
            2 => Ok(Self::Ping),
            other => Err(CodecError::BadVersion(other as u32)),
        }
    }
}

#[test]
fn direct_batch_buf_and_iter_roundtrip_and_reject_trailing_bytes() {
    let mut stack = [0u8; 256];
    let mut buf = DirectBatchBuf::<TEST_HASH>::new_in(&mut stack);
    assert!(buf.is_empty());
    let g1 = buf.batch_gen();

    buf.push_void_op(|w| {
        w.put_u16(1)?;
        w.put_str("alpha")?;
        w.put_u32(99)
    });
    buf.push_fixed_void_op::<2>(|w| w.put_u16(2));
    assert_eq!(buf.op_count(), 2);

    let bytes = buf.as_bytes().expect("batch bytes").to_vec();
    let mut seen = Vec::new();
    DirectBatchIter::<TestOp<'_>, TEST_HASH>::parse(&bytes)
        .expect("parse")
        .try_for_each_exact::<NvModStatus, _>(|idx, op| {
            seen.push((idx, format!("{op:?}")));
            Ok(())
        })
        .expect("exec");
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].0, 0);
    assert_eq!(seen[1].0, 1);

    // Trailing byte must fail with Protocol(Codec)
    let mut bad = bytes.clone();
    bad.push(0xFF);
    let err = DirectBatchIter::<TestOp<'_>, TEST_HASH>::parse(&bad)
        .expect("header valid")
        .try_for_each_exact::<NvModStatus, _>(|_, _| Ok(()))
        .unwrap_err();
    assert_eq!(err, BatchError::protocol(NvModStatus::Codec));

    buf.reset();
    assert!(buf.is_empty());
    assert_ne!(buf.batch_gen(), g1);
}

#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "nativeview_abi::codec")]
struct NestedCfg {
    name: String,
    count: u32,
}

#[test]
fn wire_to_direct_validates_wire_slices_without_reencode_and_handles_cancel() {
    let cfg = NestedCfg {
        name: "cam0".to_owned(),
        count: 3,
    };
    let encoded = {
        let mut w = nativeview_abi::codec::ByteWriter::new();
        w.put_u32(7).unwrap();
        cfg.encode(&mut w).unwrap();
        w.into_bytes()
    };
    let mut r = ByteReader::new(&encoded);
    assert_eq!(r.read_u32().unwrap(), 7);
    let slice = read_validated_wire_slice::<NestedCfg>(&mut r).unwrap();
    r.finish().unwrap();
    assert_eq!(NestedCfg::decode_exact(slice).unwrap(), cfg);
    assert_eq!(validate_wire_exact::<NestedCfg>(slice).unwrap(), slice);
    assert!(validate_wire_exact::<NestedCfg>(&slice[..slice.len() - 1]).is_err());

    // Opt raw helpers preserve exact framing & errors
    assert_eq!(decode_opt_raw_str_ref(&[0]).unwrap(), None);
    assert_eq!(decode_opt_raw_str_ref(&[1, b'h', b'i']).unwrap(), Some("hi"));
    assert!(decode_opt_raw_str_ref(&[0, 1]).is_err());
    assert!(decode_opt_raw_str_ref(&[2]).is_err());
    assert_eq!(decode_opt_raw_bytes_ref(&[1, 9, 8]).unwrap(), Some(&[9u8, 8][..]));

    // `run_wire_to_direct` handles method_id == 0 cancel cleanly
    let cancel_seen = AtomicU64::new(0);
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CancelOps {
        abi_version: u32,
        struct_size: u32,
        interface_id: InterfaceId,
        reserved: u32,
        schema_hash: u64,
        host_ctx: *mut c_void,
        cancel: Option<NvDirectCancelFn>,
    }
    // SAFETY: Test table holds valid C pointers.
    unsafe impl Send for CancelOps {}
    // SAFETY: Test table is immutable.
    unsafe impl Sync for CancelOps {}
    // SAFETY: Starts with 24-byte `DirectOpsHeader`.
    unsafe impl DirectHostOps for CancelOps {
        const SERVICE_ID: HostServiceId = TEST_SVC;
        const SCHEMA_HASH: u64 = TEST_HASH;
        fn host_ctx(&self) -> *mut c_void {
            self.host_ctx
        }
        fn cancel_fn(&self) -> Option<NvDirectCancelFn> {
            self.cancel
        }
    }
    unsafe extern "C" fn on_cancel(ctx: *mut c_void, _surface: SurfaceToken, req_id: u64) {
        // SAFETY: Test passes `&AtomicU64`.
        unsafe { &*ctx.cast::<AtomicU64>() }.store(req_id, Ordering::SeqCst);
    }
    unsafe extern "C" fn noop_done(_: *mut c_void, _: u64, _: i32, _: *const u8, _: usize) {}

    let ops = CancelOps {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: size_of::<CancelOps>() as u32,
        interface_id: InterfaceId(TEST_SVC.0),
        reserved: 0,
        schema_hash: TEST_HASH,
        host_ctx: (&cancel_seen as *const AtomicU64).cast_mut().cast(),
        cancel: Some(on_cancel),
    };
    let cancel_payload = 555u64.to_le_bytes();
    // SAFETY: `ops` and `cancel_payload` are live for the call.
    let rc = unsafe {
        run_wire_to_direct::<CancelOps>(
            (&ops as *const CancelOps).cast(),
            SurfaceToken::NULL,
            0,
            0,
            cancel_payload.as_ptr(),
            cancel_payload.len(),
            noop_done,
            core::ptr::null_mut(),
            |_, _, _, _, _, _, _, _| panic!("cancel must not reach dispatch"),
        )
    };
    assert_eq!(rc, NvModStatus::Ok.as_i32());
    assert_eq!(cancel_seen.load(Ordering::SeqCst), 555);
}

#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
#[nativeview_codec(crate_path = "nativeview_abi::codec")]
struct SampleEvent {
    id: u32,
    ok: bool,
}

impl DirectEvent for SampleEvent {
    const SERVICE_ID: HostServiceId = TEST_SVC;
    const EVENT_ID: u32 = 3;
    const RETAINED: bool = true;
    const FIXED_SIZE: Option<usize> = Some(5);
}

#[test]
fn direct_event_emits_and_decodes_with_exact_metadata() {
    let captured = Mutex::new(Vec::<(u32, u32, Vec<u8>)>::new());
    unsafe extern "C" fn capture(
        ctx: *mut c_void,
        _target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: Test passes live `&Mutex<Vec<_>>` and valid `(ptr, len)`.
        let bytes = unsafe { nativeview_abi::sink_bytes(ptr, len) }.unwrap().to_vec();
        assert_eq!(service_id, TEST_SVC);
        // SAFETY: Valid test context.
        unsafe { &*ctx.cast::<Mutex<Vec<(u32, u32, Vec<u8>)>>>() }
            .lock()
            .unwrap()
            .push((event_id, flags, bytes));
        NvModStatus::Ok.as_i32()
    }
    let sink = NvDirectEventSink {
        sink_ctx: (&captured as *const Mutex<_>).cast_mut().cast(),
        emit_fn: Some(capture),
    };
    let ev = SampleEvent { id: 123, ok: true };
    assert_eq!(emit_event(sink, SurfaceToken::NULL, &ev), NvModStatus::Ok);
    let rows = captured.lock().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, 3);
    assert_eq!(rows[0].1, nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED);
    assert_eq!(rows[0].2.len(), 5);
    assert_eq!(decode_event::<SampleEvent>(&rows[0].2).unwrap(), ev);
}

struct EchoTransport;
impl ByteTransport for EchoTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        _method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        on_reply(req);
        Ok(())
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Ok(req));
    }
}

#[test]
fn wire_client_core_sync_and_async_roundtrip() {
    let client: WireClientCore<EchoTransport, 0x99> = WireClientCore::new(EchoTransport);
    let val: u32 = client
        .call_sync_fixed::<4, _, NvModStatus>(
            1,
            |w| 42u32.encode(w),
            nativeview_abi::wire_decode_exact::<u32>,
            NvModStatus::from,
        )
        .unwrap();
    assert_eq!(val, 42);

    let got = Arc::new(AtomicBool::new(false));
    let got_c = Arc::clone(&got);
    client.call_async_bytes(
        2,
        b"ping",
        Box::new(move |res: Result<String, NvModStatus>| {
            assert_eq!(res.unwrap(), "ping");
            got_c.store(true, Ordering::SeqCst);
        }),
        nativeview_abi::wire_decode_raw_str,
        NvModStatus::from,
    );
    assert!(got.load(Ordering::SeqCst));

    // Verify DirectClientCore::from_env returns None on empty env without crashing
    let local = Arc::new(LocalAsyncTable::new());
    // SAFETY: `NvDirectHostEnv::EMPTY` is a valid empty env descriptor.
    assert!(unsafe { DirectClientCore::<SyncOps, DirectAsyncRoute>::from_env(NvDirectHostEnv::EMPTY, local) }.is_none());
}

#[test]
fn decode_async_string_err_surfaces_corrupt_slice_even_when_status_negative() {
    let res: Result<u32, String> = nativeview_abi::decode_async_string_err_payload(
        NvModStatus::NotFound.as_i32(),
        Err(nativeview_abi::BytesSinkError::CorruptSlice { len: 4 }),
        |_| Ok(1),
    );
    assert_eq!(res.unwrap_err(), NvModStatus::Codec.label());

    let opt_res: Result<Option<u32>, String> = nativeview_abi::decode_async_opt_string_err_payload(
        NvModStatus::PermissionDenied.as_i32(),
        Err(nativeview_abi::BytesSinkError::CorruptSlice { len: 4 }),
        |_| Ok(1),
    );
    assert_eq!(opt_res.unwrap_err(), NvModStatus::Codec.label());
}

#[test]
fn boxed_async_host_handles_pending_cancel_race_panic_and_duplicate_request_id() {
    use std::sync::atomic::AtomicUsize;

    struct RaceBackend {
        cancel_calls: AtomicUsize,
        panic_on_cancel: AtomicBool,
    }

    let ctx = nativeview_abi::into_boxed_async_ctx(Arc::new(RaceBackend {
        cancel_calls: AtomicUsize::new(0),
        panic_on_cancel: AtomicBool::new(true),
    }));

    unsafe extern "C" fn noop_done(
        _ctx: *mut c_void,
        _req_id: u64,
        _status: i32,
        _ptr: *const u8,
        _len: usize,
    ) {
    }

    // 1. Racing cancel while Pending + panicking cancel_backend must still return Ok (0)
    // so `rc < 0 => on_done never fires` is never violated.
    // SAFETY: `ctx` was returned by `into_boxed_async_ctx::<RaceBackend>`.
    let rc = unsafe {
        nativeview_abi::run_boxed_async_op::<RaceBackend, (), ()>(
            ctx,
            101,
            Some(noop_done),
            std::ptr::null_mut(),
            || Ok(()),
            |_b, (), _cb| {
                // Simulate concurrent cancel arriving while slot is still `Pending`.
                nativeview_abi::run_boxed_cancel::<RaceBackend>(ctx, 101, |_, _| {});
                Some(555)
            },
            |_sender, ()| {},
            |b, bid| {
                assert_eq!(bid, 555);
                b.cancel_calls.fetch_add(1, Ordering::SeqCst);
                if b.panic_on_cancel.load(Ordering::SeqCst) {
                    panic!("simulated cancel panic");
                }
            },
        )
    };
    assert_eq!(rc, NvModStatus::Ok.as_i32());

    // 2. Duplicate in-flight request_id is rejected with InvalidArg.
    type UnitCb = Box<dyn FnOnce(()) + Send>;
    let saved_cb: std::sync::Mutex<Option<UnitCb>> = std::sync::Mutex::new(None);
    // SAFETY: `ctx` is live.
    let rc1 = unsafe {
        nativeview_abi::run_boxed_async_op::<RaceBackend, (), ()>(
            ctx,
            202,
            Some(noop_done),
            std::ptr::null_mut(),
            || Ok(()),
            |_b, (), cb| {
                *saved_cb.lock().unwrap() = Some(cb);
                Some(777)
            },
            |_sender, ()| {},
            |_, _| {},
        )
    };
    assert_eq!(rc1, NvModStatus::Ok.as_i32());

    // SAFETY: `ctx` is live.
    let rc_dup = unsafe {
        nativeview_abi::run_boxed_async_op::<RaceBackend, (), ()>(
            ctx,
            202,
            Some(noop_done),
            std::ptr::null_mut(),
            || Ok(()),
            |_b, (), _cb| panic!("duplicate request_id must not invoke start"),
            |_sender, ()| {},
            |_, _| {},
        )
    };
    assert_eq!(rc_dup, NvModStatus::InvalidArg.as_i32());

    drop(saved_cb.lock().unwrap().take());
    // SAFETY: `ctx` is dropped exactly once after all callbacks have finished.
    unsafe { nativeview_abi::drop_boxed_async_ctx::<RaceBackend>(ctx) };
}

#[test]
fn read_validated_wire_slice_slices_exact_encoded_bytes() {
    let encoded = "hello".to_owned().encode_to_vec().unwrap();
    let mut r = ByteReader::new(&encoded);
    let slice = nativeview_abi::read_validated_wire_slice::<String>(&mut r).unwrap();
    assert_eq!(slice, encoded.as_slice());
}

#[test]
fn run_boxed_batch_ops_guard_null_and_clone_arc_across_execution() {
    struct DropTrack {
        value: u32,
        dropped: Arc<AtomicBool>,
    }

    impl Drop for DropTrack {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    // (a) Null-handle rejection for both sync and async boxed batch ops.
    let mut failed_op = 0u32;
    // SAFETY: Null pointer is explicitly guarded by `run_boxed_sync_batch_op`.
    let sync_null_rc = unsafe {
        nativeview_abi::run_boxed_sync_batch_op::<u32>(
            core::ptr::null_mut(),
            core::ptr::null(),
            0,
            &mut failed_op,
            false,
            None,
            |_, _| panic!("null sync ctx must not run"),
        )
    };
    assert_eq!(sync_null_rc, NvModStatus::NullHandle.as_i32());
    assert_eq!(failed_op, nativeview_abi::NV_DIRECT_BATCH_NO_OP_INDEX);

    failed_op = 0;
    // SAFETY: Null pointer is explicitly guarded by `run_boxed_async_batch_op`.
    let async_null_rc = unsafe {
        nativeview_abi::run_boxed_async_batch_op::<u32>(
            core::ptr::null_mut(),
            core::ptr::null(),
            0,
            &mut failed_op,
            false,
            None,
            |_, _| panic!("null async ctx must not run"),
        )
    };
    assert_eq!(async_null_rc, NvModStatus::NullHandle.as_i32());
    assert_eq!(failed_op, nativeview_abi::NV_DIRECT_BATCH_NO_OP_INDEX);

    // (b) Dropping the outer `sync_ctx` / `async_ctx` *inside* the closure `f` must remain sound
    // because `run_boxed_*_batch_op` clones the `Arc` before entering `f`.
    let sync_dropped = Arc::new(AtomicBool::new(false));
    let sync_ctx = nativeview_abi::into_boxed_sync_ctx(Arc::new(DropTrack {
        value: 41,
        dropped: Arc::clone(&sync_dropped),
    }));
    // SAFETY: `sync_ctx` came from `into_boxed_sync_ctx::<DropTrack>` and is dropped once inside `f`.
    let ok_rc = unsafe {
        nativeview_abi::run_boxed_sync_batch_op::<DropTrack>(
            sync_ctx,
            b"abc".as_ptr(),
            3,
            &mut failed_op,
            false,
            None,
            |b, cmds| {
                assert_eq!(cmds, b"abc");
                assert!(!sync_dropped.load(Ordering::SeqCst));
                // Free the outer `Box<Arc<DropTrack>>` while `b` is still borrowed.
                nativeview_abi::drop_boxed_arc::<DropTrack>(sync_ctx);
                assert!(
                    !sync_dropped.load(Ordering::SeqCst),
                    "cloned Arc must keep sync backend alive across closure execution"
                );
                assert_eq!(b.value, 41);
                NvModStatus::Ok.as_i32()
            },
        )
    };
    assert_eq!(ok_rc, NvModStatus::Ok.as_i32());
    assert!(
        sync_dropped.load(Ordering::SeqCst),
        "sync backend must drop once `run_boxed_sync_batch_op` exits"
    );

    let async_dropped = Arc::new(AtomicBool::new(false));
    let async_ctx = nativeview_abi::into_boxed_async_ctx(Arc::new(DropTrack {
        value: 99,
        dropped: Arc::clone(&async_dropped),
    }));
    // SAFETY: `async_ctx` came from `into_boxed_async_ctx::<DropTrack>` and is dropped once inside `f`.
    let async_rc = unsafe {
        nativeview_abi::run_boxed_async_batch_op::<DropTrack>(
            async_ctx,
            b"xy".as_ptr(),
            2,
            &mut failed_op,
            false,
            None,
            |b, cmds| {
                assert_eq!(cmds, b"xy");
                assert!(!async_dropped.load(Ordering::SeqCst));
                // Free the outer `Box<Arc<BoxedAsyncHost<DropTrack>>>` while `b` is still borrowed.
                nativeview_abi::drop_boxed_async_ctx::<DropTrack>(async_ctx);
                assert!(
                    !async_dropped.load(Ordering::SeqCst),
                    "cloned Arc must keep async backend alive across closure execution"
                );
                assert_eq!(b.value, 99);
                NvModStatus::Ok.as_i32()
            },
        )
    };
    assert_eq!(async_rc, NvModStatus::Ok.as_i32());
    assert!(
        async_dropped.load(Ordering::SeqCst),
        "async backend must drop once `run_boxed_async_batch_op` exits"
    );

    // (c) `catch_unwind` isolation on panicking sync & async batch closures, preserving op index.
    let sync_panic_ctx = nativeview_abi::into_boxed_sync_ctx(Arc::new(7u32));
    failed_op = 0;
    // SAFETY: `sync_panic_ctx` came from `into_boxed_sync_ctx::<u32>`.
    let sync_panic_rc = unsafe {
        nativeview_abi::run_boxed_sync_batch_op::<u32>(
            sync_panic_ctx,
            b"p".as_ptr(),
            1,
            &mut failed_op,
            false,
            None,
            |_, _| {
                nativeview_abi::set_current_batch_op(3);
                panic!("sync batch boom");
            },
        )
    };
    assert_eq!(sync_panic_rc, NvModStatus::InternalError.as_i32());
    assert_eq!(failed_op, 3);
    // SAFETY: `sync_panic_ctx` is dropped once after the call.
    unsafe { nativeview_abi::drop_boxed_arc::<u32>(sync_panic_ctx) };

    let async_panic_ctx = nativeview_abi::into_boxed_async_ctx(Arc::new(8u32));
    failed_op = 0;
    // SAFETY: `async_panic_ctx` came from `into_boxed_async_ctx::<u32>`.
    let async_panic_rc = unsafe {
        nativeview_abi::run_boxed_async_batch_op::<u32>(
            async_panic_ctx,
            b"q".as_ptr(),
            1,
            &mut failed_op,
            false,
            None,
            |_, _| {
                nativeview_abi::set_current_batch_op(5);
                panic!("async batch boom");
            },
        )
    };
    assert_eq!(async_panic_rc, NvModStatus::InternalError.as_i32());
    assert_eq!(failed_op, 5);
    // SAFETY: `async_panic_ctx` is dropped once after the call.
    unsafe { nativeview_abi::drop_boxed_async_ctx::<u32>(async_panic_ctx) };
}
