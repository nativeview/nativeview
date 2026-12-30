//! Native macOS system wake (`NSWorkspaceDidWakeNotification`) and kernel memory-pressure
//! (`DISPATCH_SOURCE_TYPE_MEMORYPRESSURE`) observers for `hosts/skia-shell`.
//!
//! Uses typed `objc2` / `objc2-app-kit` + `libSystem` GCD directly and unregisters / cancels
//! cleanly on [`Drop`].

use std::sync::Arc;

#[cfg(any(target_os = "macos", test))]
use nativeview_backend_skia::gpu::MemoryPressureLevel;

use crate::multi_window::HostWakeEvent;

/// Callback sink delivering host wake events from OS observers onto the `winit` event loop.
pub(crate) type SystemObserverSink = Arc<dyn Fn(HostWakeEvent) + Send + Sync>;

/// Apple `<dispatch/source.h>` memory-pressure bitflags.
#[cfg(any(target_os = "macos", test))]
pub(crate) const DISPATCH_MEMORYPRESSURE_WARN: usize = 0x2;
#[cfg(any(target_os = "macos", test))]
pub(crate) const DISPATCH_MEMORYPRESSURE_CRITICAL: usize = 0x4;

/// Maps a macOS `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE` bitmask to [`MemoryPressureLevel`].
#[cfg(any(target_os = "macos", test))]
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
    use std::ffi::c_void;
    use std::sync::Arc;

    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::AnyObject;
    use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
    use objc2_app_kit::{
        NSWindowDidDeminiaturizeNotification, NSWindowDidMiniaturizeNotification, NSWorkspace,
        NSWorkspaceActiveSpaceDidChangeNotification, NSWorkspaceDidWakeNotification,
        NSWorkspaceScreensDidWakeNotification,
    };
    use objc2_foundation::{ns_string, NSNotificationCenter, NSObject};

    use super::{
        dispatch_memory_pressure_mask_to_level, SystemObserverSink,
        DISPATCH_MEMORYPRESSURE_CRITICAL, DISPATCH_MEMORYPRESSURE_WARN,
    };
    use crate::multi_window::HostWakeEvent;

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

    struct PressureSourceCtx {
        source: *mut c_void,
        sink: SystemObserverSink,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "NvSkiaShellSystemObserver"]
        #[ivars = SystemObserverSink]
        struct SystemWakeObserver;

        impl SystemWakeObserver {
            #[unsafe(method(nvOnWorkspaceDidWake:))]
            fn on_workspace_did_wake(&self, _note: Option<&AnyObject>) {
                (self.ivars())(HostWakeEvent::SystemWake);
            }

            #[unsafe(method(nvOnPresentationChanged:))]
            fn on_presentation_changed(&self, _note: Option<&AnyObject>) {
                (self.ivars())(HostWakeEvent::WindowVisibilityChanged);
            }
        }
    );

    impl SystemWakeObserver {
        fn new(sink: SystemObserverSink) -> Retained<Self> {
            let this = Self::alloc().set_ivars(sink);
            // SAFETY: `SystemWakeObserver` inherits directly from `NSObject` whose `init` is safe.
            unsafe { msg_send![super(this), init] }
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

    /// Owns macOS sleep/wake (`NSWorkspace`) and kernel memory-pressure (GCD) observers and tears
    /// them down cleanly on [`Drop`].
    pub(crate) struct MacOsSystemObservers {
        workspace_observer: Option<Retained<SystemWakeObserver>>,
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

        fn install_workspace_observer(sink: SystemObserverSink) -> Option<Retained<SystemWakeObserver>> {
            autoreleasepool(|_| {
                let observer = SystemWakeObserver::new(sink);
                let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
                let app_center = NSNotificationCenter::defaultCenter();
                // SAFETY: All notification names are AppKit constants, `observer` implements
                // `nvOnWorkspaceDidWake:` and `nvOnPresentationChanged:`, and `Drop` unregisters
                // `observer` from both centers before dropping it.
                unsafe {
                    for name in [
                        NSWorkspaceDidWakeNotification,
                        NSWorkspaceScreensDidWakeNotification,
                    ] {
                        ws_center.addObserver_selector_name_object(
                            &observer,
                            sel!(nvOnWorkspaceDidWake:),
                            Some(name),
                            None,
                        );
                    }
                    ws_center.addObserver_selector_name_object(
                        &observer,
                        sel!(nvOnPresentationChanged:),
                        Some(NSWorkspaceActiveSpaceDidChangeNotification),
                        None,
                    );
                    for name in [
                        NSWindowDidDeminiaturizeNotification,
                        NSWindowDidMiniaturizeNotification,
                        ns_string!("NSApplicationDidUnhideNotification"),
                        ns_string!("NSApplicationDidHideNotification"),
                    ] {
                        app_center.addObserver_selector_name_object(
                            &observer,
                            sel!(nvOnPresentationChanged:),
                            Some(name),
                            None,
                        );
                    }
                }
                Some(observer)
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
            if let Some(observer) = self.workspace_observer.take() {
                autoreleasepool(|_| {
                    let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
                    let app_center = NSNotificationCenter::defaultCenter();
                    // SAFETY: Unregisters `observer` from both centers before its `Retained` drops.
                    unsafe {
                        ws_center.removeObserver(&observer);
                        app_center.removeObserver(&observer);
                    }
                });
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
