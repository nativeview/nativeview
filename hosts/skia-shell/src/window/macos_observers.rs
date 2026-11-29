//! Native macOS system wake (`NSWorkspaceDidWakeNotification`) and kernel memory-pressure
//! (`DISPATCH_SOURCE_TYPE_MEMORYPRESSURE`) observers for `hosts/skia-shell`.
//!
//! Uses `nve_host_services::apple_objc` + `libSystem` GCD directly (zero extra `objc2` crates in
//! `hosts/skia-shell/Cargo.toml`) and unregisters / cancels cleanly on [`Drop`].

use std::sync::Arc;

use nve_backend_skia::gpu::MemoryPressureLevel;

use super::multi_window::HostWakeEvent;

/// Callback sink delivering host wake events from OS observers onto the `winit` event loop.
pub(crate) type SystemObserverSink = Arc<dyn Fn(HostWakeEvent) + Send + Sync>;

/// Apple `<dispatch/source.h>` memory-pressure bitflags.
pub(crate) const DISPATCH_MEMORYPRESSURE_WARN: usize = 0x2;
pub(crate) const DISPATCH_MEMORYPRESSURE_CRITICAL: usize = 0x4;

/// Maps a macOS `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE` bitmask to [`MemoryPressureLevel`].
#[inline]
pub(crate) const fn dispatch_memory_pressure_mask_to_level(
    mask: usize,
) -> Option<MemoryPressureLevel> {
    if (mask & DISPATCH_MEMORYPRESSURE_CRITICAL) != 0 {
        Some(MemoryPressureLevel::Critical)
    } else if (mask & DISPATCH_MEMORYPRESSURE_WARN) != 0 {
        Some(MemoryPressureLevel::Moderate)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, c_void};
    use std::sync::{Arc, Mutex, OnceLock};

    use nve_host_services::apple_objc::{
        cls, msg_id0, nsstring_from_str, objc_msgSend, sel, with_autorelease_pool, Id, Sel,
    };

    use super::{
        dispatch_memory_pressure_mask_to_level, SystemObserverSink,
        DISPATCH_MEMORYPRESSURE_CRITICAL, DISPATCH_MEMORYPRESSURE_WARN,
    };
    use crate::window::multi_window::HostWakeEvent;

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra_bytes: usize) -> Id;
        fn objc_registerClassPair(cls: Id);
        fn class_addMethod(cls: Id, name: Sel, imp: *const c_void, types: *const c_char) -> i8;
    }

    #[link(name = "System")]
    unsafe extern "C" {
        static _dispatch_source_type_memorypressure: c_void;
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
        fn dispatch_source_create(
            source_type: *const c_void,
            handle: usize,
            mask: usize,
            queue: *mut c_void,
        ) -> *mut c_void;
        fn dispatch_set_context(object: *mut c_void, context: *mut c_void);
        fn dispatch_source_set_event_handler_f(
            source: *mut c_void,
            handler: extern "C" fn(*mut c_void),
        );
        fn dispatch_source_set_cancel_handler_f(
            source: *mut c_void,
            handler: extern "C" fn(*mut c_void),
        );
        fn dispatch_source_get_data(source: *mut c_void) -> usize;
        fn dispatch_resume(object: *mut c_void);
        fn dispatch_source_cancel(source: *mut c_void);
        fn dispatch_release(object: *mut c_void);
    }

    static WAKE_SINKS: Mutex<Vec<(usize, SystemObserverSink)>> = Mutex::new(Vec::new());
    static OBSERVER_CLASS: OnceLock<usize> = OnceLock::new();

    struct PressureSourceCtx {
        source: *mut c_void,
        sink: SystemObserverSink,
    }

    extern "C" fn on_workspace_did_wake(this: Id, _cmd: Sel, _note: Id) {
        let key = this as usize;
        let sink = WAKE_SINKS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, s)| Arc::clone(s));
        if let Some(sink) = sink {
            sink(HostWakeEvent::SystemWake);
        }
    }

    extern "C" fn on_memory_pressure_event(raw_ctx: *mut c_void) {
        if raw_ctx.is_null() {
            return;
        }
        // SAFETY: `raw_ctx` points to a live `PressureSourceCtx` kept alive until
        // `on_memory_pressure_cancel` runs after `dispatch_source_cancel`.
        let ctx = unsafe { &*raw_ctx.cast::<PressureSourceCtx>() };
        // SAFETY: `ctx.source` is the active GCD dispatch source firing this handler.
        let mask = unsafe { dispatch_source_get_data(ctx.source) };
        if let Some(level) = dispatch_memory_pressure_mask_to_level(mask) {
            (ctx.sink)(HostWakeEvent::MemoryPressure(level));
        }
    }

    extern "C" fn on_memory_pressure_cancel(raw_ctx: *mut c_void) {
        if raw_ctx.is_null() {
            return;
        }
        // SAFETY: GCD invokes the cancel handler exactly once after all event handlers finish,
        // transferring final ownership of `PressureSourceCtx` back to Rust to drop cleanly.
        unsafe {
            drop(Box::from_raw(raw_ctx.cast::<PressureSourceCtx>()));
        }
    }

    fn observer_class() -> Id {
        let raw = *OBSERVER_CLASS.get_or_init(|| {
            // SAFETY: Allocates and registers a unique `NSObject` subclass once per process.
            unsafe {
                let existing = cls(b"NveSkiaShellSystemObserver\0");
                if !existing.is_null() {
                    return existing as usize;
                }
                let super_cls = cls(b"NSObject\0");
                if super_cls.is_null() {
                    return 0;
                }
                let sub = objc_allocateClassPair(
                    super_cls,
                    c"NveSkiaShellSystemObserver".as_ptr(),
                    0,
                );
                if sub.is_null() {
                    return 0;
                }
                class_addMethod(
                    sub,
                    sel(b"nveOnWorkspaceDidWake:\0"),
                    on_workspace_did_wake as *const c_void,
                    c"v@:@".as_ptr(),
                );
                objc_registerClassPair(sub);
                sub as usize
            }
        });
        raw as Id
    }

    /// Owns macOS sleep/wake (`NSWorkspace`) and kernel memory-pressure (GCD) observers and tears
    /// them down cleanly on [`Drop`].
    pub(crate) struct MacOsSystemObservers {
        workspace_observer: Id,
        pressure_source: *mut c_void,
    }

    impl MacOsSystemObservers {
        pub(crate) fn install(sink: SystemObserverSink) -> Self {
            let workspace_observer = Self::install_workspace_observer(Arc::clone(&sink));
            let pressure_source = Self::install_memory_pressure_source(sink);
            Self {
                workspace_observer,
                pressure_source,
            }
        }

        fn install_workspace_observer(sink: SystemObserverSink) -> Id {
            with_autorelease_pool(|| {
                let obs_cls = observer_class();
                if obs_cls.is_null() {
                    return std::ptr::null_mut();
                }
                // SAFETY: Allocates an `NveSkiaShellSystemObserver` instance and registers it with
                // `[[NSWorkspace sharedWorkspace] notificationCenter]`.
                unsafe {
                    let alloc = msg_id0(obs_cls, sel(b"alloc\0"));
                    let observer = msg_id0(alloc, sel(b"init\0"));
                    if observer.is_null() {
                        return std::ptr::null_mut();
                    }
                    let ns_ws = cls(b"NSWorkspace\0");
                    let shared_ws = if ns_ws.is_null() {
                        std::ptr::null_mut()
                    } else {
                        msg_id0(ns_ws, sel(b"sharedWorkspace\0"))
                    };
                    let center = if shared_ws.is_null() {
                        std::ptr::null_mut()
                    } else {
                        msg_id0(shared_ws, sel(b"notificationCenter\0"))
                    };
                    if center.is_null() {
                        let release_fn: unsafe extern "C" fn(Id, Sel) =
                            std::mem::transmute(objc_msgSend as *const ());
                        release_fn(observer, sel(b"release\0"));
                        return std::ptr::null_mut();
                    }
                    WAKE_SINKS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((observer as usize, sink));
                    let add_obs: unsafe extern "C" fn(Id, Sel, Id, Sel, Id, Id) =
                        std::mem::transmute(objc_msgSend as *const ());
                    let wake_sel = sel(b"nveOnWorkspaceDidWake:\0");
                    let add_sel = sel(b"addObserver:selector:name:object:\0");
                    for name in [
                        "NSWorkspaceDidWakeNotification",
                        "NSWorkspaceScreensDidWakeNotification",
                    ] {
                        let ns_name = nsstring_from_str(name);
                        if !ns_name.is_null() {
                            add_obs(center, add_sel, observer, wake_sel, ns_name, std::ptr::null_mut());
                        }
                    }
                    observer
                }
            })
        }

        fn install_memory_pressure_source(sink: SystemObserverSink) -> *mut c_void {
            // SAFETY: Creates a GCD memory-pressure dispatch source on the default global queue;
            // context ownership transfers to `on_memory_pressure_cancel`.
            unsafe {
                let queue = dispatch_get_global_queue(0, 0);
                if queue.is_null() {
                    return std::ptr::null_mut();
                }
                let mask = DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL;
                let source = dispatch_source_create(
                    &_dispatch_source_type_memorypressure,
                    0,
                    mask,
                    queue,
                );
                if source.is_null() {
                    return std::ptr::null_mut();
                }
                let ctx = Box::into_raw(Box::new(PressureSourceCtx { source, sink })).cast();
                dispatch_set_context(source, ctx);
                dispatch_source_set_event_handler_f(source, on_memory_pressure_event);
                dispatch_source_set_cancel_handler_f(source, on_memory_pressure_cancel);
                dispatch_resume(source);
                source
            }
        }
    }

    impl Drop for MacOsSystemObservers {
        fn drop(&mut self) {
            if !self.workspace_observer.is_null() {
                let key = self.workspace_observer as usize;
                WAKE_SINKS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .retain(|(k, _)| *k != key);
                with_autorelease_pool(|| {
                    // SAFETY: Unregisters and releases the observer created in `install_workspace_observer`.
                    unsafe {
                        let ns_ws = cls(b"NSWorkspace\0");
                        if !ns_ws.is_null() {
                            let shared_ws = msg_id0(ns_ws, sel(b"sharedWorkspace\0"));
                            if !shared_ws.is_null() {
                                let center = msg_id0(shared_ws, sel(b"notificationCenter\0"));
                                if !center.is_null() {
                                    let rm_fn: unsafe extern "C" fn(Id, Sel, Id) =
                                        std::mem::transmute(objc_msgSend as *const ());
                                    rm_fn(center, sel(b"removeObserver:\0"), self.workspace_observer);
                                }
                            }
                        }
                        let release_fn: unsafe extern "C" fn(Id, Sel) =
                            std::mem::transmute(objc_msgSend as *const ());
                        release_fn(self.workspace_observer, sel(b"release\0"));
                    }
                });
                self.workspace_observer = std::ptr::null_mut();
            }
            if !self.pressure_source.is_null() {
                // SAFETY: Cancelling schedules `on_memory_pressure_cancel` to drop `PressureSourceCtx`;
                // `dispatch_release` drops our reference while GCD retains it through cancellation.
                unsafe {
                    dispatch_source_cancel(self.pressure_source);
                    dispatch_release(self.pressure_source);
                }
                self.pressure_source = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::SystemObserverSink;

    pub(crate) struct MacOsSystemObservers;

    impl MacOsSystemObservers {
        pub(crate) fn install(_sink: SystemObserverSink) -> Self {
            Self
        }
    }
}

pub(crate) use imp::MacOsSystemObservers;
