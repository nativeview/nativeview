//! Safe, DRY Rust application trait (`NvApp`) and `export_nv_app!` macro.
//!
//! Apps implement `NvApp` once with zero `unsafe`. Rust-native hosts (Web WASM, Headless tests,
//! static release builds) invoke `NvApp` directly with zero FFI overhead (monomorphized/inlined),
//! while `export_nv_app!(MyApp)` generates the modular `nv_get_interface(uint32_t)` C ABI for
//! C++ Fabric, iOS/macOS, Android/JNI, Flutter `dart:ffi`, SwiftUI, and Tier-2 `cdylib` hot-swap.

use std::any::Any;
use std::cell::RefCell;

use nativeview_abi::{NvIntrinsicSize, NvSizeConstraints};

pub use contract::NvApp;

thread_local! {
    static LAST_FFI_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Extracts a human-readable string from a `catch_unwind` panic payload, falling back to
/// `fallback` when the payload is neither `&str` nor `String`.
#[cold]
#[inline(never)]
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "extracts &str/String from std::panic::catch_unwind Any payload"
)]
pub fn format_panic_payload_or(payload: &(dyn Any + Send), fallback: &str) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        fallback.to_owned()
    }
}

/// Formats a caught panic payload into a human-readable message.
#[cold]
#[inline(never)]
pub fn format_panic_payload(payload: &(dyn Any + Send)) -> String {
    format_panic_payload_or(payload, "non-string panic payload")
}

/// Runs `f` across an `extern "C"` FFI boundary, clearing `slot` first and recording
/// `"<op>: <panic>"` into `slot` while returning `fallback` if `f` unwinds.
#[inline]
pub fn catch_unwind_into_slot<T>(
    slot: &'static std::thread::LocalKey<RefCell<String>>,
    op: &'static str,
    fallback: T,
    f: impl FnOnce() -> T,
) -> T {
    let _ = slot.try_with(|cell| {
        if let Ok(mut s) = cell.try_borrow_mut() {
            s.clear();
        }
    });
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(val) => val,
        Err(payload) => {
            let detail = format_panic_payload(&*payload);
            let msg = format!("{op}: {detail}");
            let _ = slot.try_with(|cell| {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    *s = msg;
                }
            });
            fallback
        }
    }
}

/// Records a panic captured at an `extern "C"` FFI boundary for the current thread.
#[cold]
#[inline(never)]
#[doc(hidden)]
pub fn record_ffi_panic(fn_name: &'static str, payload: Box<dyn Any + Send>) {
    let detail = format_panic_payload(&*payload);
    let msg = format!("{fn_name}: {detail}");
    LAST_FFI_PANIC.with(|slot| {
        *slot.borrow_mut() = Some(msg);
    });
}

/// Returns a copy of the last panic message captured at an `extern "C"` FFI boundary on the
/// current thread, if any, without clearing it.
pub fn last_ffi_panic() -> Option<String> {
    LAST_FFI_PANIC.with(|slot| slot.borrow().clone())
}

/// Takes and clears the last panic message captured at an `extern "C"` FFI boundary on the
/// current thread, if any.
pub fn take_last_ffi_panic() -> Option<String> {
    LAST_FFI_PANIC.with(|slot| slot.borrow_mut().take())
}

/// Clears any recorded FFI panic on the current thread.
pub fn clear_last_ffi_panic() {
    LAST_FFI_PANIC.with(|slot| {
        let _ = slot.borrow_mut().take();
    });
}

/// Executes `f` inside a zero-cost `catch_unwind` boundary.
///
/// On normal non-panicking execution, this returns `f()` directly without touching thread-local
/// storage. On panic, it prevents unwinding across `extern "C"`, records the formatted message in
/// the current thread's FFI panic slot, and returns `fallback`.
#[inline(always)]
#[doc(hidden)]
pub fn ffi_catch_unwind<T, F>(fn_name: &'static str, fallback: T, f: F) -> T
where
    F: FnOnce() -> T,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(val) => val,
        Err(payload) => {
            record_ffi_panic(fn_name, payload);
            fallback
        }
    }
}

/// Default intrinsic size calculation shared by [`NvApp::measure`] and framework adapters.
#[inline]
pub fn default_measure_constraints(constraints: NvSizeConstraints) -> NvIntrinsicSize {
    let w = if constraints.max_w.is_finite() {
        constraints.max_w.max(constraints.min_w)
    } else {
        constraints.min_w
    };
    let h = if constraints.max_h.is_finite() {
        constraints.max_h.max(constraints.min_h)
    } else {
        constraints.min_h
    };
    NvIntrinsicSize {
        width: w,
        height: h,
    }
}

/// Generates the modular `nv_get_interface` C ABI (and optional custom symbol alias) from any
/// safe `NvApp` implementation with zero boilerplate `unsafe` in app code.
#[macro_export]
macro_rules! export_nv_app {
    ($app_ty:ty) => {
        $crate::export_nv_app!($app_ty, symbol = nv_get_interface);
    };
    ($app_ty:ty, symbol = $symbol:ident) => {
        #[allow(unsafe_code)]
        const _: () = {
            use ::std::ffi::c_void;
            use $crate::abi::{
                DispatchResult, FrameId, HostServiceId, InterfaceId, NvAppHandle, NvBufferSlice,
                NvBytesSink, NvComponentApi, NvDevApi, NvDirectHostApi, NvFrameApi, NvDirectHostEnv,
                NvEventBatch, NvGestureDisposition, NvHostApi, NvHostCallbacks, NvInspectApi, NvIntrinsicSize,
                NvLayoutApi, NvMapEntry, NvPointerApi, NvPointerCaptureRequest, NvPropsRef,
                NvSizeConstraints, NvSurfaceApi, NvSurfaceWakeFn, SurfaceId, ValidatedEvents,
                NV_IFACE_COMPONENT, NV_IFACE_DEV, NV_IFACE_DIRECT_HOST, NV_IFACE_HOST,
                NV_IFACE_FRAME, NV_IFACE_INSPECT, NV_IFACE_LAYOUT, NV_IFACE_POINTER, NV_IFACE_SURFACE,
                NV_IFACE_TICK_HOOKS, NvTickHookRegistrar, NvTickHooksApi,
            };
            use $crate::app::exported::ExportedApp;
            use $crate::NvApp;

            unsafe extern "C" fn __nv_create(surface_id: SurfaceId) -> NvAppHandle {
                $crate::app::ffi_catch_unwind(
                    "NvSurfaceApi::create",
                    ::std::ptr::null_mut(),
                    || {
                        let canonical = SurfaceId::from_raw_or_null(surface_id.raw());
                        let boxed = Box::new(ExportedApp::<$app_ty>::create(canonical));
                        Box::into_raw(boxed) as NvAppHandle
                    },
                )
            }

            unsafe extern "C" fn __nv_destroy(handle: NvAppHandle) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NvSurfaceApi::destroy", (), || {
                    // SAFETY: `handle` was allocated by `__nv_create` via `Box::into_raw` and is destroyed at most once.
                    unsafe { drop(Box::from_raw(handle as *mut ExportedApp<$app_ty>)) };
                });
            }

            unsafe extern "C" fn __nv_poll_work(handle: NvAppHandle) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvSurfaceApi::poll_work", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `ExportedApp<$app_ty>` created by `__nv_create`.
                    let exported = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) };
                    u32::from(exported.poll_work())
                })
            }

            unsafe extern "C" fn __nv_set_wake_callback(
                handle: NvAppHandle,
                cb: Option<NvSurfaceWakeFn>,
                ctx: *mut c_void,
            ) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NvSurfaceApi::set_wake_callback", (), || {
                    // SAFETY: Non-null `handle` is an exclusive live `ExportedApp<$app_ty>` created by `__nv_create`.
                    let exported = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) };
                    exported.set_wake_callback(cb, ctx);
                });
            }

            unsafe extern "C" fn __nv_render(
                handle: NvAppHandle,
                frame_id: FrameId,
            ) -> NvBufferSlice {
                if handle.is_null() {
                    return NvBufferSlice::EMPTY;
                }
                $crate::app::ffi_catch_unwind(
                    "NvSurfaceApi::render",
                    NvBufferSlice::EMPTY,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                        let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                        NvBufferSlice::from_slice(app.render(frame_id))
                    },
                )
            }

            unsafe extern "C" fn __nv_dispatch_events(
                handle: NvAppHandle,
                batch: NvEventBatch,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvSurfaceApi::dispatch_events", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: Host guarantees `batch` points to readable `NvEvent` and byte arena slices for this call.
                    let Ok(events) = (unsafe { ValidatedEvents::try_from_raw(batch) }) else {
                        return 0;
                    };
                    let dirty = app.dispatch_events(events);
                    DispatchResult::from_parts(
                        dirty,
                        app.take_close_request(),
                        app.take_key_outcome(),
                    )
                    .with_default_prevented(app.take_default_prevented())
                    .bits()
                })
            }

            unsafe extern "C" fn __nv_measure(
                handle: NvAppHandle,
                constraints: NvSizeConstraints,
            ) -> NvIntrinsicSize {
                if handle.is_null() {
                    return NvIntrinsicSize {
                        width: 0.0,
                        height: 0.0,
                    };
                }
                $crate::app::ffi_catch_unwind(
                    "NvLayoutApi::measure",
                    NvIntrinsicSize {
                        width: 0.0,
                        height: 0.0,
                    },
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                        let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                        app.measure(constraints)
                    },
                )
            }

            unsafe extern "C" fn __nv_hit_test(
                handle: NvAppHandle,
                x: f32,
                y: f32,
                pointer_phase: u8,
            ) -> u8 {
                if handle.is_null() {
                    return NvGestureDisposition::PassThrough as u8;
                }
                $crate::app::ffi_catch_unwind(
                    "NvLayoutApi::hit_test",
                    NvGestureDisposition::PassThrough as u8,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                        let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                        app.hit_test(x, y, pointer_phase) as u8
                    },
                )
            }

            unsafe extern "C" fn __nv_set_props(
                handle: NvAppHandle,
                entries: *const NvMapEntry,
                count: u32,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvComponentApi::set_props", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: Host guarantees `entries..entries+count` is readable for this call.
                    let props = unsafe { NvPropsRef::from_raw_parts(entries, count) };
                    u32::from(app.set_props(props))
                })
            }

            unsafe extern "C" fn __nv_drain_emitted_events(
                handle: NvAppHandle,
            ) -> NvEventBatch {
                if handle.is_null() {
                    return NvEventBatch::EMPTY;
                }
                $crate::app::ffi_catch_unwind(
                    "NvComponentApi::drain_emitted_events",
                    NvEventBatch::EMPTY,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                        let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                        app.drain_emitted_events().as_raw_batch()
                    },
                )
            }

            unsafe extern "C" fn __nv_apply_hot_patch(
                handle: NvAppHandle,
                patch: NvBufferSlice,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvDevApi::apply_hot_patch", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: Host guarantees `patch` is readable for the duration of this call.
                    let raw = unsafe { patch.as_slice() };
                    let Ok(msg) = $crate::HotPatchMsg::from_bytes(raw)
                    else {
                        return 0;
                    };
                    u32::from(app.apply_hot_patch(&msg))
                })
            }

            unsafe extern "C" fn __nv_snapshot_state(handle: NvAppHandle) -> NvBufferSlice {
                if handle.is_null() {
                    return NvBufferSlice::EMPTY;
                }
                $crate::app::ffi_catch_unwind(
                    "NvDevApi::snapshot_state",
                    NvBufferSlice::EMPTY,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                        let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                        NvBufferSlice::from_slice(app.snapshot_state())
                    },
                )
            }

            unsafe extern "C" fn __nv_restore_state(
                handle: NvAppHandle,
                state: NvBufferSlice,
            ) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NvDevApi::restore_state", (), || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: Host guarantees `state` is readable for the duration of this call.
                    let bytes = unsafe { state.as_slice() };
                    app.restore_state(bytes);
                });
            }


            unsafe extern "C" fn __nv_bind_host(
                handle: NvAppHandle,
                callbacks: *const NvHostCallbacks,
            ) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NvHostApi::bind_host", (), || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    let bound = if callbacks.is_null() {
                        None
                    } else {
                        // SAFETY: Non-null `callbacks` points to a valid `NvHostCallbacks` struct.
                        Some(unsafe { *callbacks })
                    };
                    app.bind_host(bound);
                });
            }

            unsafe extern "C" fn __nv_dispatch_host_events(
                handle: NvAppHandle,
                batch: NvBufferSlice,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvHostApi::dispatch_host_events", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: Host guarantees `batch` is readable for the duration of this call.
                    let bytes = unsafe { batch.as_slice() };
                    u32::from(app.dispatch_host_events(bytes))
                })
            }

            unsafe extern "C" fn __nv_bind_direct_host(
                handle: NvAppHandle,
                env: *const NvDirectHostEnv,
            ) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NvDirectHostApi::bind_direct_host", (), || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: `from_raw_checked` validates non-null, alignment, `abi_version`, and
                    // `struct_size >= size_of::<NvDirectHostEnv>()` before reading the full struct.
                    let bound = unsafe { NvDirectHostEnv::from_raw_checked(env) };
                    app.bind_direct_host(bound);
                });
            }

            unsafe extern "C" fn __nv_dispatch_direct_completion(
                handle: NvAppHandle,
                local_req_id: u64,
                status: i32,
                ptr: *const u8,
                len: usize,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind(
                    "NvDirectHostApi::dispatch_direct_completion",
                    0,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                        let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                        // SAFETY: Host guarantees `(ptr, len)` is readable for this synchronous call.
                        let Some(bytes) = (unsafe { $crate::abi::sink_bytes(ptr, len) }) else {
                            return u32::from(app.dispatch_direct_completion(
                                local_req_id,
                                $crate::abi::NvModStatus::Codec.as_i32(),
                                &[],
                            ));
                        };
                        u32::from(app.dispatch_direct_completion(local_req_id, status, bytes))
                    },
                )
            }

            unsafe extern "C" fn __nv_dispatch_direct_event(
                handle: NvAppHandle,
                service_id: HostServiceId,
                event_id: u32,
                flags: u32,
                ptr: *const u8,
                len: usize,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvDirectHostApi::dispatch_direct_event", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: Host guarantees `(ptr, len)` is readable for this synchronous call.
                    let Some(bytes) = (unsafe { $crate::abi::sink_bytes(ptr, len) }) else {
                        return 0;
                    };
                    u32::from(app.dispatch_direct_event(service_id, event_id, flags, bytes))
                })
            }

            unsafe extern "C" fn __nv_drain_capture_requests(
                handle: NvAppHandle,
                out: *mut NvPointerCaptureRequest,
                cap: u32,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvPointerApi::drain_capture_requests", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: The caller guarantees `out` is NULL or writable for `cap` records.
                    unsafe { $crate::app::pointer::write_capture_requests(app, out, cap) }
                })
            }

            static __NV_POINTER_API: NvPointerApi = NvPointerApi {
                drain_capture_requests: __nv_drain_capture_requests,
            };

            unsafe extern "C" fn __nv_tick(handle: NvAppHandle, now_ms: u64) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvFrameApi::tick", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    u32::from(app.tick(now_ms))
                })
            }

            unsafe extern "C" fn __nv_tick_demand(
                handle: NvAppHandle,
                now_ms: u64,
                out_next_ms: *mut u32,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NvFrameApi::demand", 0, || {
                    // SAFETY: Non-null `handle` is a live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &*(handle as *const ExportedApp<$app_ty>) }.app();
                    // SAFETY: The caller guarantees `out_next_ms` is NULL or writable.
                    unsafe { $crate::app::frame::write_tick_demand(app, now_ms, out_next_ms) }
                })
            }

            static __NV_FRAME_API: NvFrameApi = NvFrameApi {
                tick: __nv_tick,
                demand: __nv_tick_demand,
            };

            unsafe extern "C" fn __nv_install_tick_hooks(
                handle: NvAppHandle,
                registrar: *const NvTickHookRegistrar,
            ) {
                if handle.is_null() || registrar.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NvTickHooksApi::install", (), || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nv_create`.
                    let app = unsafe { &mut *(handle as *mut ExportedApp<$app_ty>) }.app_mut();
                    // SAFETY: The runtime passes a valid registrar for the duration of this call.
                    let mut hooks = unsafe { $crate::app::tick_hooks::TickHookRegistrar::from_raw(&*registrar) };
                    app.install_tick_hooks(&mut hooks);
                });
            }

            static __NV_TICK_HOOKS_API: NvTickHooksApi = NvTickHooksApi {
                install: __nv_install_tick_hooks,
            };

            unsafe extern "C" fn __nv_inspect(
                handle: NvAppHandle, query: NvBufferSlice, sink: NvBytesSink, ctx: *mut c_void,
            ) {
                if handle.is_null() {
                    return;
                }
                let reply = $crate::app::ffi_catch_unwind("NvInspectApi::inspect", Vec::new(), || {
                    // SAFETY: Non-null `handle` is a live `$app_ty` created by `__nv_create`, which
                    // no call into the module changes during this one.
                    let app = unsafe { &*(handle as *const ExportedApp<$app_ty>) }.app();
                    // SAFETY: Host guarantees `query` is readable for the duration of this call.
                    app.inspect(unsafe { query.as_slice() })
                });
                // SAFETY: The host passes a `sink` and `ctx` that are valid for this call.
                unsafe { $crate::abi::invoke_bytes_sink(Some(sink), ctx, &reply) };
            }

            static __NV_INSPECT_API: NvInspectApi = NvInspectApi { inspect: __nv_inspect };

            static __NV_SURFACE_API: NvSurfaceApi = NvSurfaceApi {
                create: __nv_create,
                destroy: __nv_destroy,
                render: __nv_render,
                dispatch_events: __nv_dispatch_events,
                poll_work: Some(__nv_poll_work),
                set_wake_callback: Some(__nv_set_wake_callback),
            };

            static __NV_LAYOUT_API: NvLayoutApi = NvLayoutApi { measure: __nv_measure, hit_test: __nv_hit_test };
            static __NV_COMPONENT_API: NvComponentApi = NvComponentApi { set_props: __nv_set_props, drain_emitted_events: __nv_drain_emitted_events };
            static __NV_DEV_API: NvDevApi = NvDevApi { apply_hot_patch: __nv_apply_hot_patch, snapshot_state: __nv_snapshot_state, restore_state: __nv_restore_state };
            static __NV_HOST_API: NvHostApi = NvHostApi { bind_host: __nv_bind_host, dispatch_host_events: __nv_dispatch_host_events };

            static __NV_DIRECT_HOST_API: NvDirectHostApi = NvDirectHostApi {
                bind_direct_host: __nv_bind_direct_host,
                dispatch_direct_completion: __nv_dispatch_direct_completion,
                dispatch_direct_event: __nv_dispatch_direct_event,
            };

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $symbol(interface_id: InterfaceId) -> *const c_void {
                match interface_id {
                    NV_IFACE_SURFACE => &__NV_SURFACE_API as *const NvSurfaceApi as *const c_void,
                    NV_IFACE_LAYOUT => &__NV_LAYOUT_API as *const NvLayoutApi as *const c_void,
                    NV_IFACE_COMPONENT => &__NV_COMPONENT_API as *const NvComponentApi as *const c_void,
                    NV_IFACE_DEV => &__NV_DEV_API as *const NvDevApi as *const c_void,
                    NV_IFACE_HOST => &__NV_HOST_API as *const NvHostApi as *const c_void,
                    NV_IFACE_DIRECT_HOST => &__NV_DIRECT_HOST_API as *const NvDirectHostApi as *const c_void,
                    NV_IFACE_POINTER => &__NV_POINTER_API as *const NvPointerApi as *const c_void,
                    NV_IFACE_FRAME => &__NV_FRAME_API as *const NvFrameApi as *const c_void,
                    NV_IFACE_TICK_HOOKS => &__NV_TICK_HOOKS_API as *const NvTickHooksApi as *const c_void,
                    NV_IFACE_INSPECT => &__NV_INSPECT_API as *const NvInspectApi as *const c_void,
                    _ => ::std::ptr::null(),
                }
            }
        };
    };
}

pub mod c_abi;
pub use c_abi::hook as c_abi_hook;
mod contract;
pub mod exported;
pub mod frame;
pub mod module;
pub mod pointer;
pub(crate) mod raw_tick_hook;
pub mod tick_hooks;
pub mod wasm_export;

#[cfg(test)]
mod tests;
