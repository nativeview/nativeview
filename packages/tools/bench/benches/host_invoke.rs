//! Criterion latency + `CountingAlloc` allocation benchmarks for Phase 1 host-side service
//! invocation (`RuntimeHostRouter::invoke_from_host`, async completion, cancellation, and
//! host-side event observation).

use std::ffi::c_void;
use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{
    HostRequestId, HostServiceId, NvBufferSlice, NvHostCallbacks, NvHostStatus, NvOwnedBuf,
    NvSharedBytes, NV_EVENT_WINDOW_KEYBOARD_INSETS, SERVICE_WINDOW,
};
use nativeview_host_services::{
    CompletionSink, HandlerReply, HostServiceHandler, HostServiceRegistry, ResponseBuf,
    ServiceError,
};
use nativeview_test_support::count_allocs;
use nv_runtime::RuntimeBuilder;

nativeview_test_support::install_counting_allocator!();

const SVC_BENCH: u32 = nativeview_abi::Key64::of("nv.bench.host_invoke.echo").lo();

struct BenchEchoHandler;

impl HostServiceHandler for BenchEchoHandler {
    fn service_id(&self) -> u32 {
        SVC_BENCH
    }

    fn handle(
        &self,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
        _sink: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        match method_id {
            1 => Ok(HandlerReply::ready(ResponseBuf::from_slice_or_vec(request))),
            2 => Ok(HandlerReply::Pending),
            _ => Err(ServiceError::Unsupported),
        }
    }
}

unsafe extern "C" fn cb_echo_invoke(
    _ctx: *mut c_void,
    _service_id: u32,
    method_id: u32,
    _req_id: u64,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if method_id == 2 {
        if !out_len.is_null() {
            // SAFETY: `out_len` is not null and points to a writable `usize` of the caller.
            unsafe { *out_len = 0 };
        }
        return NvHostStatus::Pending.as_i32();
    }
    // SAFETY: the runtime lends a live buffer for the duration of this callback.
    let slice = unsafe { request.try_as_slice() }.unwrap_or(&[]);
    if !out_len.is_null() {
        // SAFETY: `out_len` is not null and points to a writable `usize` of the caller.
        unsafe { *out_len = slice.len() };
    }
    if slice.len() > out_cap {
        return NvHostStatus::BufferTooSmall.as_i32();
    }
    if !slice.is_empty() && !out_buf.is_null() {
        // SAFETY: `out_buf` has at least this many writable bytes, checked above.
        unsafe { std::ptr::copy_nonoverlapping(slice.as_ptr(), out_buf, slice.len()) };
    }
    NvHostStatus::Ok.as_i32()
}

unsafe extern "C" fn noop_complete(
    ctx: *mut c_void,
    _req_id: HostRequestId,
    _status: i32,
    payload: NvOwnedBuf,
) {
    // SAFETY: this callback owns `payload` and does not use it afterwards.
    unsafe { payload.release_now() };
    // SAFETY: the context is the local this callback was registered with.
    let counter = unsafe { &*(ctx.cast::<AtomicUsize>()) };
    counter.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn noop_event(
    ctx: *mut c_void,
    _service_id: HostServiceId,
    _event_id: u32,
    _flags: u32,
    payload: NvOwnedBuf,
) {
    // SAFETY: this callback owns `payload` and does not use it afterwards.
    unsafe { payload.release_now() };
    // SAFETY: the context is the local this callback was registered with.
    let counter = unsafe { &*(ctx.cast::<AtomicUsize>()) };
    counter.fetch_add(1, Ordering::Relaxed);
}

fn bench_host_invoke(c: &mut Criterion) {
    let mut group = c.benchmark_group("host_invoke");
    let req = b"clipboard-hello";
    let mut out = [0u8; 64];
    let mut out_len = 0usize;

    // 1. C-callback sync path
    let mut rt_cb = RuntimeBuilder::new().headless(true).build();
    rt_cb
        .set_host_callbacks(Some(NvHostCallbacks {
            host_ctx: std::ptr::null_mut(),
            invoke: Some(cb_echo_invoke),
            channel_publish: None,
        }))
        .expect("set callbacks");

    // Warm & verify 0 allocs
    for _ in 0..16 {
        // SAFETY: the request, reply buffer and length are locals that outlive the call.
        let rc = unsafe {
            rt_cb.invoke_host_service(
                1,
                HostServiceId(SVC_BENCH),
                1,
                NvBufferSlice::from_slice(req),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len,
                std::ptr::null_mut(),
                None,
                std::ptr::null_mut(),
            )
        };
        assert_eq!(rc, 0);
    }
    let (_, allocs) = count_allocs(|| {
        for _ in 0..1000 {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_cb.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH),
                    1,
                    NvBufferSlice::from_slice(req),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    std::ptr::null_mut(),
                    None,
                    std::ptr::null_mut(),
                )
            };
            black_box(rc);
        }
    });
    assert_eq!(allocs, 0, "sync callback invoke must allocate 0 bytes");

    group.bench_function("sync_callbacks_15b", |b| {
        b.iter(|| {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_cb.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH),
                    1,
                    NvBufferSlice::from_slice(black_box(req)),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    std::ptr::null_mut(),
                    None,
                    std::ptr::null_mut(),
                )
            };
            black_box((rc, out_len))
        });
    });

    // 2. HostServiceRegistry provider sync path
    let mut rt_reg = RuntimeBuilder::new().headless(true).build();
    let reg = Arc::new(HostServiceRegistry::new().with_handler(BenchEchoHandler));
    rt_reg.set_host_provider(Some(reg)).expect("set provider");

    let (_, allocs) = count_allocs(|| {
        for _ in 0..1000 {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_reg.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH),
                    1,
                    NvBufferSlice::from_slice(req),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    std::ptr::null_mut(),
                    None,
                    std::ptr::null_mut(),
                )
            };
            black_box(rc);
        }
    });
    assert_eq!(allocs, 0, "sync provider invoke must allocate 0 bytes");

    group.bench_function("sync_registry_15b", |b| {
        b.iter(|| {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_reg.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH),
                    1,
                    NvBufferSlice::from_slice(black_box(req)),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    std::ptr::null_mut(),
                    None,
                    std::ptr::null_mut(),
                )
            };
            black_box((rc, out_len))
        });
    });

    // 3. Async Pending + complete_host_request round-trip (inline slot table)
    let done_count = AtomicUsize::new(0);
    let done_ptr = (&done_count as *const AtomicUsize).cast_mut().cast::<c_void>();
    let mut req_id = HostRequestId(0);
    let (_, allocs) = count_allocs(|| {
        for _ in 0..1000 {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_cb.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH),
                    2,
                    NvBufferSlice::EMPTY,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    Some(noop_complete),
                    done_ptr,
                )
            };
            debug_assert_eq!(rc, NvHostStatus::Pending.as_i32());
            let resolved = rt_cb
                .complete_host_request(req_id, NvHostStatus::Ok, req)
                .expect("complete");
            black_box(resolved);
        }
    });
    assert_eq!(allocs, 0, "async invoke+complete must allocate 0 bytes");

    group.bench_function("async_pending_and_complete_15b", |b| {
        b.iter(|| {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_cb.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH),
                    2,
                    NvBufferSlice::EMPTY,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    Some(noop_complete),
                    done_ptr,
                )
            };
            let resolved = rt_cb
                .complete_host_request(req_id, NvHostStatus::Ok, black_box(req))
                .expect("complete");
            black_box((rc, resolved))
        });
    });

    // 4. Event observer dispatch on latched window event
    let ev_count = AtomicUsize::new(0);
    let ev_ptr = (&ev_count as *const AtomicUsize).cast_mut().cast::<c_void>();
    rt_cb
        .set_host_event_callback(Some(noop_event), ev_ptr)
        .expect("set event cb");
    let kb_payload = [0u8; 8];
    rt_cb
        .push_host_event(
            HostServiceId(SERVICE_WINDOW),
            NV_EVENT_WINDOW_KEYBOARD_INSETS,
            &kb_payload,
        )
        .expect("warm event");
    let (_, allocs) = count_allocs(|| {
        for _ in 0..1000 {
            rt_cb
                .push_host_event(
                    HostServiceId(SERVICE_WINDOW),
                    NV_EVENT_WINDOW_KEYBOARD_INSETS,
                    &kb_payload,
                )
                .expect("push event");
        }
    });
    assert_eq!(allocs, 0, "event observer dispatch must allocate 0 bytes");

    group.bench_function("event_observer_dispatch_8b", |b| {
        b.iter(|| {
            rt_cb
                .push_host_event(
                    HostServiceId(SERVICE_WINDOW),
                    NV_EVENT_WINDOW_KEYBOARD_INSETS,
                    black_box(&kb_payload),
                )
                .expect("push");
        });
    });

    // 5. DirectWireBridge sync fallback (0 heap allocations)
    const SVC_BENCH_DIRECT: u32 = nativeview_abi::Key64::of("nv.bench.host_invoke.direct").lo();
    const SCHEMA_BENCH_DIRECT: u64 = 0x6102_0000_0001;
    static BENCH_OPS: nativeview_abi::DirectOpsHeader = nativeview_abi::DirectOpsHeader {
        abi_version: nativeview_abi::NV_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<nativeview_abi::DirectOpsHeader>() as u32,
        interface_id: nativeview_abi::InterfaceId(SVC_BENCH_DIRECT),
        reserved: 0,
        schema_hash: SCHEMA_BENCH_DIRECT,
    };
    unsafe extern "C" fn bench_bridge(
        _: *const c_void,
        _: nativeview_abi::SurfaceToken,
        request_id: u64,
        _: u32,
        req_ptr: *const u8,
        req_len: usize,
        on_done: nativeview_abi::NvAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32 {
        // SAFETY: the caller passed `on_done` with its context and waits for exactly one completion.
        unsafe {
            on_done(
                done_ctx,
                request_id,
                nativeview_abi::NvModStatus::Ok.as_i32(),
                req_ptr,
                req_len,
            );
        }
        nativeview_abi::NvModStatus::Ok.as_i32()
    }
    let bench_iface = nativeview_abi::InterfaceId(SVC_BENCH_DIRECT);
    // SAFETY: the operations table is a static, so it outlives the registry.
    unsafe {
        let _ = nativeview_abi::DirectHostRegistry::global().register(
            bench_iface,
            SCHEMA_BENCH_DIRECT,
            (&raw const BENCH_OPS).cast(),
            std::mem::size_of::<nativeview_abi::DirectOpsHeader>(),
        );
        nativeview_abi::DirectWireBridgeRegistry::global().register_wire_bridge(
            bench_iface,
            SCHEMA_BENCH_DIRECT,
            bench_bridge,
        );
    }
    let rt_bridge = RuntimeBuilder::new().build();
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let _ = unsafe {
        rt_bridge.invoke_host_service(
            1,
            HostServiceId(SVC_BENCH_DIRECT),
            1,
            NvBufferSlice::from_slice(req),
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id,
            None,
            std::ptr::null_mut(),
        )
    };
    let (_, bridge_allocs) = count_allocs(|| {
        for _ in 0..1000 {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_bridge.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH_DIRECT),
                    1,
                    NvBufferSlice::from_slice(req),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    None,
                    std::ptr::null_mut(),
                )
            };
            debug_assert_eq!(rc, NvHostStatus::Ok.as_i32());
        }
    });
    assert_eq!(bridge_allocs, 0, "DirectWireBridge sync must allocate 0 bytes");
    group.bench_function("direct_wire_bridge_sync_15b", |b| {
        b.iter(|| {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_bridge.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH_DIRECT),
                    1,
                    NvBufferSlice::from_slice(black_box(req)),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    None,
                    std::ptr::null_mut(),
                )
            };
            black_box((rc, out_len))
        });
    });
    let _ = nativeview_abi::DirectHostRegistry::global().unregister_and_wait(
        bench_iface,
        SCHEMA_BENCH_DIRECT,
        (&raw const BENCH_OPS).cast(),
    );

    // 6. DirectEventHub -> host event observer (unlatched module service; tracks real path)
    let _ = nv_runtime::DirectEventHub::global().emit(
        nativeview_abi::SurfaceToken::NULL,
        HostServiceId(0x6100),
        1,
        0,
        &kb_payload,
    );
    let (_, hub_ev_allocs) = count_allocs(|| {
        for _ in 0..1000 {
            let _ = nv_runtime::DirectEventHub::global().emit(
                nativeview_abi::SurfaceToken::NULL,
                HostServiceId(0x6100),
                1,
                0,
                &kb_payload,
            );
        }
    });
    assert_eq!(hub_ev_allocs, 0, "DirectEventHub observer dispatch must allocate 0 bytes");
    group.bench_function("direct_event_hub_observer_8b", |b| {
        b.iter(|| {
            let _ = nv_runtime::DirectEventHub::global().emit(
                nativeview_abi::SurfaceToken::NULL,
                HostServiceId(0x6100),
                1,
                0,
                black_box(&kb_payload),
            );
        });
    });

    // 7. Zero-copy owned-buffer transfer (1 KiB NvSharedBytes -> NvOwnedBuf) through owned trampolines
    let shared_1k = NvSharedBytes::from_slice(&[0x5Au8; 1024]);
    let mut owned_done_ctx = nv_runtime::c_api::NvOwnedCompleteCtx {
        inner_cb: Some(noop_complete),
        inner_ctx: done_ptr,
    };
    let mut owned_ev_ctx = nv_runtime::c_api::NvOwnedEventCtx {
        inner_cb: Some(noop_event),
        inner_ctx: ev_ptr,
    };
    rt_cb
        .set_host_event_callback(
            Some(nv_runtime::c_api::nv_runtime_owned_event_trampoline),
            (&mut owned_ev_ctx as *mut nv_runtime::c_api::NvOwnedEventCtx).cast(),
        )
        .expect("set owned event cb");
    let (_, owned_allocs) = count_allocs(|| {
        for _ in 0..1000 {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_cb.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH),
                    2,
                    NvBufferSlice::EMPTY,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    Some(nv_runtime::c_api::nv_runtime_owned_complete_trampoline),
                    (&mut owned_done_ctx as *mut nv_runtime::c_api::NvOwnedCompleteCtx).cast(),
                )
            };
            debug_assert_eq!(rc, NvHostStatus::Pending.as_i32());
            let resolved = rt_cb
                .complete_host_request_owned(req_id, NvHostStatus::Ok, shared_1k.to_owned_buf())
                .expect("complete owned");
            black_box(resolved);
            let _ = nv_runtime::DirectEventHub::global().emit_shared(
                nativeview_abi::SurfaceToken::NULL,
                HostServiceId(0x6100),
                1,
                0,
                shared_1k.clone(),
            );
        }
    });
    assert_eq!(owned_allocs, 0, "owned transfer completion+event must allocate 0 bytes");

    group.bench_function("async_owned_transfer_1k", |b| {
        b.iter(|| {
            // SAFETY: the request, reply buffer and length are locals that outlive the call.
            let rc = unsafe {
                rt_cb.invoke_host_service(
                    1,
                    HostServiceId(SVC_BENCH),
                    2,
                    NvBufferSlice::EMPTY,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    Some(nv_runtime::c_api::nv_runtime_owned_complete_trampoline),
                    (&mut owned_done_ctx as *mut nv_runtime::c_api::NvOwnedCompleteCtx).cast(),
                )
            };
            let resolved = rt_cb
                .complete_host_request_owned(
                    req_id,
                    NvHostStatus::Ok,
                    black_box(&shared_1k).to_owned_buf(),
                )
                .expect("complete owned");
            black_box((rc, resolved))
        });
    });

    group.bench_function("direct_event_hub_owned_transfer_1k", |b| {
        b.iter(|| {
            let _ = nv_runtime::DirectEventHub::global().emit_shared(
                nativeview_abi::SurfaceToken::NULL,
                HostServiceId(0x6100),
                1,
                0,
                black_box(&shared_1k).clone(),
            );
        });
    });

    rt_cb
        .set_host_event_callback(None, std::ptr::null_mut())
        .expect("clear event cb");
    group.finish();
}

criterion_group!(benches, bench_host_invoke);
criterion_main!(benches);
