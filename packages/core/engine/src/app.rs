//! Safe, DRY Rust application trait (`NveApp`) and `export_nve_app!` macro.
//!
//! Apps implement `NveApp` once with zero `unsafe`. Rust-native hosts (Web WASM, Headless tests,
//! static release builds) invoke `NveApp` directly with zero FFI overhead (monomorphized/inlined),
//! while `export_nve_app!(MyApp)` generates the modular `nve_get_interface(uint32_t)` C ABI for
//! C++ Fabric, iOS/macOS, Android/JNI, Flutter `dart:ffi`, SwiftUI, and Tier-2 `cdylib` hot-swap.

use std::any::Any;
use std::cell::RefCell;

use nve_abi::{
    FrameId, HostServiceId, NveDirectHostEnv, NveGestureDisposition, NveHostCallbacks,
    NveIntrinsicSize, NvePropsRef, NveSizeConstraints, SurfaceId, ValidatedEvents,
};

thread_local! {
    static LAST_FFI_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Formats a caught panic payload into a human-readable message.
#[cold]
#[inline(never)]
#[expect(
    clippy::disallowed_methods,
    reason = "FFI catch_unwind panic payload boundary requires std::any::Any downcast"
)]
pub fn format_panic_payload(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_owned()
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

/// Default intrinsic size calculation shared by [`NveApp::measure`] and framework adapters.
#[inline]
pub fn default_measure_constraints(constraints: NveSizeConstraints) -> NveIntrinsicSize {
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
    NveIntrinsicSize {
        width: w,
        height: h,
    }
}

pub trait NveApp: Sized + 'static {
    fn create(surface_id: SurfaceId) -> Self;

    /// Renders pending mutations into a binary `nve_abi::CommandBuffer` slice valid until the next call.
    fn render(&mut self, frame_id: FrameId) -> &[u8];

    /// Processes an ingress-validated event batch (`ValidatedEvents`); returns `true` if re-render is needed.
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool;

    /// Takes the close request of the last [`Self::dispatch_events`]: an `Escape` / `GoBack` key
    /// down no listener consumed, which the runtime routes to the topmost escapable overlay
    /// ([INV:close-request-single-path]).
    fn take_close_request(&mut self) -> bool {
        false
    }

    /// Polls the app's async tasks (timers, fetches) against `waker`, which a task woken later
    /// fires to request a frame. Returns `true` when work became ready and a render must follow.
    fn poll_work(&mut self, _waker: &core::task::Waker) -> bool {
        false
    }

    /// Intrinsic size measurement for embedded hosts (RN Yoga, Flutter RenderBox, SwiftUI, Compose).
    fn measure(&mut self, constraints: NveSizeConstraints) -> NveIntrinsicSize {
        default_measure_constraints(constraints)
    }

    /// Synchronous hit-test / gesture disposition query across framework boundaries.
    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NveGestureDisposition {
        NveGestureDisposition::PassThrough
    }

    /// Applies host-supplied direct typed props (`NvePropsRef`); returns `true` if re-render is needed.
    fn set_props(&mut self, _props: NvePropsRef<'_>) -> bool {
        false
    }

    /// Drains component-emitted outbound events as an ingress-validated zero-copy batch.
    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        ValidatedEvents::EMPTY
    }

    /// Applies a Tier-1 hot-reload patch, decoded from the `NVE_HOT_PATCH` bytes the host passed to
    /// `NveDevApi::apply_hot_patch`.
    fn apply_hot_patch(&mut self, _patch: &crate::HotPatchMsg) -> bool {
        false
    }

    /// Serializes state for preservation across a Tier-2 `cdylib` hot-swap.
    fn snapshot_state(&mut self) -> &[u8] {
        &[]
    }

    /// Restores previously snapshotted state after a Tier-2 `cdylib` hot-swap.
    fn restore_state(&mut self, _state: &[u8]) {}

    /// Binds host-provided binary capability callbacks (`NVE_IFACE_HOST = 5`).
    /// Passing `None` unbinds any previously attached host callbacks.
    fn bind_host(&mut self, _callbacks: Option<NveHostCallbacks>) {}

    /// Dispatches a host-event payload buffer across `NVE_IFACE_HOST = 5`.
    /// Returns `true` if the surface should re-render.
    fn dispatch_host_events(&mut self, _batch: &[u8]) -> bool {
        false
    }

    /// Binds or unbinds the non-reloaded `NVE_IFACE_DIRECT_HOST = 6` direct host environment.
    fn bind_direct_host(&mut self, _env: Option<NveDirectHostEnv>) {}

    /// Dispatches one completed direct-FFI async reply on the owner thread.
    fn dispatch_direct_completion(
        &mut self,
        _local_req_id: u64,
        _status: i32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    /// Dispatches one direct-FFI push event on the owner thread.
    fn dispatch_direct_event(
        &mut self,
        _service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        _payload: &[u8],
    ) -> bool {
        false
    }
}

/// Generates the modular `nve_get_interface` C ABI (and optional custom symbol alias) from any
/// safe `NveApp` implementation with zero boilerplate `unsafe` in app code.
#[macro_export]
macro_rules! export_nve_app {
    ($app_ty:ty) => {
        $crate::export_nve_app!($app_ty, symbol = nve_get_interface);
    };
    ($app_ty:ty, symbol = $symbol:ident) => {
        #[allow(unsafe_code)]
        const _: () = {
            use ::std::ffi::c_void;
            use $crate::abi::{
                DispatchResult, FrameId, HostServiceId, InterfaceId, NveAppHandle, NveBufferSlice,
                NveComponentApi,
                NveDevApi, NveDirectHostApi, NveDirectHostEnv, NveEventBatch,
                NveGestureDisposition, NveHostApi, NveHostCallbacks, NveIntrinsicSize,
                NveLayoutApi, NveMapEntry, NvePropsRef, NveSizeConstraints, NveSurfaceApi,
                SurfaceId, ValidatedEvents, NVE_IFACE_COMPONENT, NVE_IFACE_DEV,
                NVE_IFACE_DIRECT_HOST, NVE_IFACE_HOST, NVE_IFACE_LAYOUT, NVE_IFACE_SURFACE,
            };
            use $crate::NveApp;

            unsafe extern "C" fn __nve_create(surface_id: SurfaceId) -> NveAppHandle {
                $crate::app::ffi_catch_unwind(
                    "NveSurfaceApi::create",
                    ::std::ptr::null_mut(),
                    || {
                        let canonical = SurfaceId::from_raw_or_null(surface_id.raw());
                        let boxed = Box::new(<$app_ty as NveApp>::create(canonical));
                        Box::into_raw(boxed) as NveAppHandle
                    },
                )
            }

            unsafe extern "C" fn __nve_destroy(handle: NveAppHandle) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NveSurfaceApi::destroy", (), || {
                    // SAFETY: `handle` was allocated by `__nve_create` via `Box::into_raw` and is destroyed at most once.
                    unsafe { drop(Box::from_raw(handle as *mut $app_ty)) };
                });
            }

            unsafe extern "C" fn __nve_render(
                handle: NveAppHandle,
                frame_id: FrameId,
            ) -> NveBufferSlice {
                if handle.is_null() {
                    return NveBufferSlice::EMPTY;
                }
                $crate::app::ffi_catch_unwind(
                    "NveSurfaceApi::render",
                    NveBufferSlice::EMPTY,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                        let app = unsafe { &mut *(handle as *mut $app_ty) };
                        NveBufferSlice::from_slice(app.render(frame_id))
                    },
                )
            }

            unsafe extern "C" fn __nve_dispatch_events(
                handle: NveAppHandle,
                batch: NveEventBatch,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NveSurfaceApi::dispatch_events", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                    let app = unsafe { &mut *(handle as *mut $app_ty) };
                    // SAFETY: Host guarantees `batch` points to readable `NveEvent` and byte arena slices for this call.
                    let Ok(events) = (unsafe { ValidatedEvents::try_from_raw(batch) }) else {
                        return 0;
                    };
                    let dirty = app.dispatch_events(events);
                    DispatchResult::new(dirty, app.take_close_request()).bits()
                })
            }

            unsafe extern "C" fn __nve_measure(
                handle: NveAppHandle,
                constraints: NveSizeConstraints,
            ) -> NveIntrinsicSize {
                if handle.is_null() {
                    return NveIntrinsicSize {
                        width: 0.0,
                        height: 0.0,
                    };
                }
                $crate::app::ffi_catch_unwind(
                    "NveLayoutApi::measure",
                    NveIntrinsicSize {
                        width: 0.0,
                        height: 0.0,
                    },
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                        let app = unsafe { &mut *(handle as *mut $app_ty) };
                        app.measure(constraints)
                    },
                )
            }

            unsafe extern "C" fn __nve_hit_test(
                handle: NveAppHandle,
                x: f32,
                y: f32,
                pointer_phase: u8,
            ) -> u8 {
                if handle.is_null() {
                    return NveGestureDisposition::PassThrough as u8;
                }
                $crate::app::ffi_catch_unwind(
                    "NveLayoutApi::hit_test",
                    NveGestureDisposition::PassThrough as u8,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                        let app = unsafe { &mut *(handle as *mut $app_ty) };
                        app.hit_test(x, y, pointer_phase) as u8
                    },
                )
            }

            unsafe extern "C" fn __nve_set_props(
                handle: NveAppHandle,
                entries: *const NveMapEntry,
                count: u32,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NveComponentApi::set_props", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                    let app = unsafe { &mut *(handle as *mut $app_ty) };
                    // SAFETY: Host guarantees `entries..entries+count` is readable for this call.
                    let props = unsafe { NvePropsRef::from_raw_parts(entries, count) };
                    u32::from(app.set_props(props))
                })
            }

            unsafe extern "C" fn __nve_drain_emitted_events(
                handle: NveAppHandle,
            ) -> NveEventBatch {
                if handle.is_null() {
                    return NveEventBatch::EMPTY;
                }
                $crate::app::ffi_catch_unwind(
                    "NveComponentApi::drain_emitted_events",
                    NveEventBatch::EMPTY,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                        let app = unsafe { &mut *(handle as *mut $app_ty) };
                        app.drain_emitted_events().as_raw_batch()
                    },
                )
            }

            unsafe extern "C" fn __nve_apply_hot_patch(
                handle: NveAppHandle,
                patch: NveBufferSlice,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NveDevApi::apply_hot_patch", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                    let app = unsafe { &mut *(handle as *mut $app_ty) };
                    // SAFETY: Host guarantees `patch` is readable for the duration of this call.
                    let raw = unsafe { patch.as_slice() };
                    let Ok(msg) = $crate::HotPatchMsg::from_bytes(raw)
                    else {
                        return 0;
                    };
                    u32::from(app.apply_hot_patch(&msg))
                })
            }

            unsafe extern "C" fn __nve_snapshot_state(handle: NveAppHandle) -> NveBufferSlice {
                if handle.is_null() {
                    return NveBufferSlice::EMPTY;
                }
                $crate::app::ffi_catch_unwind(
                    "NveDevApi::snapshot_state",
                    NveBufferSlice::EMPTY,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                        let app = unsafe { &mut *(handle as *mut $app_ty) };
                        NveBufferSlice::from_slice(app.snapshot_state())
                    },
                )
            }

            unsafe extern "C" fn __nve_restore_state(
                handle: NveAppHandle,
                state: NveBufferSlice,
            ) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NveDevApi::restore_state", (), || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                    let app = unsafe { &mut *(handle as *mut $app_ty) };
                    // SAFETY: Host guarantees `state` is readable for the duration of this call.
                    let bytes = unsafe { state.as_slice() };
                    app.restore_state(bytes);
                });
            }

            unsafe extern "C" fn __nve_bind_host(
                handle: NveAppHandle,
                callbacks: *const NveHostCallbacks,
            ) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NveHostApi::bind_host", (), || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                    let app = unsafe { &mut *(handle as *mut $app_ty) };
                    let bound = if callbacks.is_null() {
                        None
                    } else {
                        // SAFETY: Non-null `callbacks` points to a valid `NveHostCallbacks` struct.
                        Some(unsafe { *callbacks })
                    };
                    app.bind_host(bound);
                });
            }

            unsafe extern "C" fn __nve_dispatch_host_events(
                handle: NveAppHandle,
                batch: NveBufferSlice,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NveHostApi::dispatch_host_events", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                    let app = unsafe { &mut *(handle as *mut $app_ty) };
                    // SAFETY: Host guarantees `batch` is readable for the duration of this call.
                    let bytes = unsafe { batch.as_slice() };
                    u32::from(app.dispatch_host_events(bytes))
                })
            }

            unsafe extern "C" fn __nve_bind_direct_host(
                handle: NveAppHandle,
                env: *const NveDirectHostEnv,
            ) {
                if handle.is_null() {
                    return;
                }
                $crate::app::ffi_catch_unwind("NveDirectHostApi::bind_direct_host", (), || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                    let app = unsafe { &mut *(handle as *mut $app_ty) };
                    // SAFETY: `from_raw_checked` validates non-null, alignment, `abi_version`, and
                    // `struct_size >= size_of::<NveDirectHostEnv>()` before reading the full struct.
                    let bound = unsafe { NveDirectHostEnv::from_raw_checked(env) };
                    app.bind_direct_host(bound);
                });
            }

            unsafe extern "C" fn __nve_dispatch_direct_completion(
                handle: NveAppHandle,
                local_req_id: u64,
                status: i32,
                ptr: *const u8,
                len: usize,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind(
                    "NveDirectHostApi::dispatch_direct_completion",
                    0,
                    || {
                        // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                        let app = unsafe { &mut *(handle as *mut $app_ty) };
                        // SAFETY: Host guarantees `(ptr, len)` is readable for this synchronous call.
                        let Some(bytes) = (unsafe { $crate::abi::sink_bytes(ptr, len) }) else {
                            return u32::from(app.dispatch_direct_completion(
                                local_req_id,
                                $crate::abi::NveModStatus::Codec.as_i32(),
                                &[],
                            ));
                        };
                        u32::from(app.dispatch_direct_completion(local_req_id, status, bytes))
                    },
                )
            }

            unsafe extern "C" fn __nve_dispatch_direct_event(
                handle: NveAppHandle,
                service_id: HostServiceId,
                event_id: u32,
                flags: u32,
                ptr: *const u8,
                len: usize,
            ) -> u32 {
                if handle.is_null() {
                    return 0;
                }
                $crate::app::ffi_catch_unwind("NveDirectHostApi::dispatch_direct_event", 0, || {
                    // SAFETY: Non-null `handle` is an exclusive live `$app_ty` created by `__nve_create`.
                    let app = unsafe { &mut *(handle as *mut $app_ty) };
                    // SAFETY: Host guarantees `(ptr, len)` is readable for this synchronous call.
                    let Some(bytes) = (unsafe { $crate::abi::sink_bytes(ptr, len) }) else {
                        return 0;
                    };
                    u32::from(app.dispatch_direct_event(service_id, event_id, flags, bytes))
                })
            }

            static __NVE_SURFACE_API: NveSurfaceApi = NveSurfaceApi {
                create: __nve_create,
                destroy: __nve_destroy,
                render: __nve_render,
                dispatch_events: __nve_dispatch_events,
            };

            static __NVE_LAYOUT_API: NveLayoutApi = NveLayoutApi {
                measure: __nve_measure,
                hit_test: __nve_hit_test,
            };

            static __NVE_COMPONENT_API: NveComponentApi = NveComponentApi {
                set_props: __nve_set_props,
                drain_emitted_events: __nve_drain_emitted_events,
            };

            static __NVE_DEV_API: NveDevApi = NveDevApi {
                apply_hot_patch: __nve_apply_hot_patch,
                snapshot_state: __nve_snapshot_state,
                restore_state: __nve_restore_state,
            };

            static __NVE_HOST_API: NveHostApi = NveHostApi {
                bind_host: __nve_bind_host,
                dispatch_host_events: __nve_dispatch_host_events,
            };

            static __NVE_DIRECT_HOST_API: NveDirectHostApi = NveDirectHostApi {
                bind_direct_host: __nve_bind_direct_host,
                dispatch_direct_completion: __nve_dispatch_direct_completion,
                dispatch_direct_event: __nve_dispatch_direct_event,
            };

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $symbol(interface_id: InterfaceId) -> *const c_void {
                match interface_id {
                    NVE_IFACE_SURFACE => &__NVE_SURFACE_API as *const NveSurfaceApi as *const c_void,
                    NVE_IFACE_LAYOUT => &__NVE_LAYOUT_API as *const NveLayoutApi as *const c_void,
                    NVE_IFACE_COMPONENT => {
                        &__NVE_COMPONENT_API as *const NveComponentApi as *const c_void
                    }
                    NVE_IFACE_DEV => &__NVE_DEV_API as *const NveDevApi as *const c_void,
                    NVE_IFACE_HOST => &__NVE_HOST_API as *const NveHostApi as *const c_void,
                    NVE_IFACE_DIRECT_HOST => {
                        &__NVE_DIRECT_HOST_API as *const NveDirectHostApi as *const c_void
                    }
                    _ => ::std::ptr::null(),
                }
            }
        };
    };
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
