//! macOS native per-window vsync pacer: prefers macOS 14+
//! `[NSWindow displayLinkWithTarget:selector:]` (`CADisplayLink`) and falls back to per-display
//! CoreVideo `CVDisplayLink` on macOS < 14.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_engine::{interval_us_from_millihertz, VsyncPacer};
use winit::event_loop::EventLoopProxy;
use winit::platform::macos::MonitorHandleExtMacOS;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

use crate::macos_objc::{
    cls, msg_id0, msg_void0, msg_void_bool, objc_msgSend, register_nsobject_subclass, sel,
    with_autorelease_pool, Id, Sel,
};
use crate::multi_window::HostWakeEvent;

type CVReturn = i32;
type CVDisplayLinkRef = *mut c_void;
type CVDisplayLinkOutputCallback = unsafe extern "C" fn(
    CVDisplayLinkRef, *const c_void, *const c_void, u64, *mut u64, *mut c_void,
) -> CVReturn;

const K_CV_RETURN_SUCCESS: CVReturn = 0;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" { static NSRunLoopCommonModes: Id; }
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVDisplayLinkCreateWithActiveCGDisplays(out: *mut CVDisplayLinkRef) -> CVReturn;
    fn CVDisplayLinkSetCurrentCGDisplay(link: CVDisplayLinkRef, display_id: u32) -> CVReturn;
    fn CVDisplayLinkSetOutputCallback(
        link: CVDisplayLinkRef, cb: CVDisplayLinkOutputCallback, user_info: *mut c_void,
    ) -> CVReturn;
    fn CVDisplayLinkStart(link: CVDisplayLinkRef) -> CVReturn;
    fn CVDisplayLinkStop(link: CVDisplayLinkRef) -> CVReturn;
    fn CVDisplayLinkRelease(link: CVDisplayLinkRef);
}

enum TickSink {
    EventLoop(EventLoopProxy<HostWakeEvent>, WindowId),
    #[cfg(test)]
    Test(Arc<std::sync::atomic::AtomicUsize>, bool),
}

struct DisplayLinkCtx {
    sink: TickSink,
    tick_pending: Arc<AtomicBool>,
}

impl DisplayLinkCtx {
    #[inline]
    fn fire_tick(&self) {
        if self.tick_pending.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return;
        }
        let sent = match &self.sink {
            TickSink::EventLoop(proxy, wid) => proxy.send_event(HostWakeEvent::VsyncTick(*wid)).is_ok(),
            #[cfg(test)]
            TickSink::Test(count, ok) => { if *ok { count.fetch_add(1, Ordering::AcqRel); } *ok }
        };
        if !sent {
            self.tick_pending.store(false, Ordering::Release);
        }
    }
}

static DISPLAY_LINK_TARGETS: Mutex<Vec<(usize, Arc<DisplayLinkCtx>)>> = Mutex::new(Vec::new());
static DISPLAY_LINK_TARGET_CLASS: OnceLock<usize> = OnceLock::new();

extern "C" fn on_ca_display_link(this: Id, _cmd: Sel, _link: Id) {
    let key = this as usize;
    let ctx = DISPLAY_LINK_TARGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, c)| Arc::clone(c));
    if let Some(ctx) = ctx {
        ctx.fire_tick();
    }
}

fn display_link_target_class() -> Id {
    // SAFETY: Registers a unique `NSObject` subclass once per process.
    unsafe {
        register_nsobject_subclass(
            &DISPLAY_LINK_TARGET_CLASS,
            b"NvSkiaShellDisplayLinkTarget\0",
            b"nvOnDisplayLink:\0",
            on_ca_display_link as *const c_void,
        )
    }
}

#[inline]
unsafe fn responds_to_selector(obj: Id, target_sel: Sel) -> bool {
    // SAFETY: `NSObject.respondsToSelector:` takes `SEL` and returns `BOOL`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, Sel) -> i8 =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(b"respondsToSelector:\0"), target_sel) != 0
    }
}

unsafe extern "C" fn cv_display_link_callback(
    _link: CVDisplayLinkRef, _now: *const c_void, _out: *const c_void,
    _flags_in: u64, _flags_out: *mut u64, ctx: *mut c_void,
) -> CVReturn {
    if !ctx.is_null() {
        // SAFETY: Owned by `MacOsDisplayLinkPacer`, which synchronously calls `CVDisplayLinkStop` before drop.
        unsafe { (&*ctx.cast::<DisplayLinkCtx>()).fire_tick() };
    }
    K_CV_RETURN_SUCCESS
}

enum PacerBackend {
    CaDisplayLink {
        display_link: Id,
        target: Id,
    },
    CvDisplayLink {
        link: CVDisplayLinkRef,
        ctx: *mut DisplayLinkCtx,
        current_display_id: Option<u32>,
    },
}

// SAFETY: `MacOsDisplayLinkPacer` is constructed, mutated (`set_active` / `sync_display`), and
// dropped exclusively on the AppKit main thread inside `SurfaceWindow` (winit enforces main-thread
// window affinity on macOS). `VsyncPacer: Send` only allows the generic `WindowVsyncPacer` enum
// to satisfy `Send`; callers MUST NOT move or drop a `MacOsDisplayLinkPacer` off the main thread.
unsafe impl Send for MacOsDisplayLinkPacer {}

/// Per-window macOS vsync pacer: prefers macOS 14+ `NSWindow.displayLinkWithTarget:selector:`
/// (`CADisplayLink`), falling back to per-display `CVDisplayLink` on macOS < 14.
pub(crate) struct MacOsDisplayLinkPacer {
    backend: PacerBackend,
    tick_pending: Arc<AtomicBool>,
    running: bool,
    nominal_us: Option<u32>,
}

impl MacOsDisplayLinkPacer {
    pub(crate) fn new(window: &Window, window_id: WindowId, proxy: EventLoopProxy<HostWakeEvent>) -> Option<Self> {
        let nominal_us = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .map(interval_us_from_millihertz);
        Self::try_new_ca(window, window_id, proxy.clone(), nominal_us)
            .or_else(|| Self::try_new_cv(window, window_id, proxy, nominal_us))
    }

    fn try_new_ca(
        window: &Window,
        window_id: WindowId,
        proxy: EventLoopProxy<HostWakeEvent>,
        nominal_us: Option<u32>,
    ) -> Option<Self> {
        let handle = window.window_handle().ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return None };
        let ns_view: Id = appkit.ns_view.as_ptr();
        if ns_view.is_null() { return None; }
        with_autorelease_pool(|| {
            // SAFETY: `ns_view` is a live AppKit `NSView` on the main thread; every selector
            // matches its documented AppKit / Foundation / QuartzCore signature.
            unsafe {
                let ns_window = msg_id0(ns_view, sel(b"window\0"));
                let create_sel = sel(b"displayLinkWithTarget:selector:\0");
                if ns_window.is_null() || !responds_to_selector(ns_window, create_sel) { return None; }
                let target_cls = display_link_target_class();
                if target_cls.is_null() { return None; }
                let target = msg_id0(msg_id0(target_cls, sel(b"alloc\0")), sel(b"init\0"));
                if target.is_null() { return None; }
                let tick_pending = Arc::new(AtomicBool::new(false));
                let ctx = Arc::new(DisplayLinkCtx {
                    sink: TickSink::EventLoop(proxy, window_id),
                    tick_pending: Arc::clone(&tick_pending),
                });
                DISPLAY_LINK_TARGETS.lock().unwrap_or_else(|e| e.into_inner()).push((target as usize, ctx));

                let create_fn: unsafe extern "C" fn(Id, Sel, Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
                let display_link = create_fn(ns_window, create_sel, target, sel(b"nvOnDisplayLink:\0"));
                if display_link.is_null() {
                    Self::remove_target_and_release(target);
                    return None;
                }
                let _ = msg_id0(display_link, sel(b"retain\0"));
                msg_void_bool(display_link, sel(b"setPaused:\0"), true);

                let ns_run_loop = cls(b"NSRunLoop\0");
                let main_rl = if ns_run_loop.is_null() { std::ptr::null_mut() } else { msg_id0(ns_run_loop, sel(b"mainRunLoop\0")) };
                let mode = NSRunLoopCommonModes;
                if main_rl.is_null() || mode.is_null() {
                    msg_void0(display_link, sel(b"invalidate\0"));
                    msg_void0(display_link, sel(b"release\0"));
                    Self::remove_target_and_release(target);
                    return None;
                }
                let add_fn: unsafe extern "C" fn(Id, Sel, Id, Id) = std::mem::transmute(objc_msgSend as *const ());
                add_fn(display_link, sel(b"addToRunLoop:forMode:\0"), main_rl, mode);

                Some(Self {
                    backend: PacerBackend::CaDisplayLink { display_link, target },
                    tick_pending,
                    running: false,
                    nominal_us,
                })
            }
        })
    }

    fn remove_target_and_release(target: Id) {
        let key = target as usize;
        DISPLAY_LINK_TARGETS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(k, _)| *k != key);
        // SAFETY: `target` was owned by us via `alloc`/`init`.
        unsafe { msg_void0(target, sel(b"release\0")) };
    }

    fn try_new_cv(
        window: &Window,
        window_id: WindowId,
        proxy: EventLoopProxy<HostWakeEvent>,
        nominal_us: Option<u32>,
    ) -> Option<Self> {
        let mut link: CVDisplayLinkRef = std::ptr::null_mut();
        // SAFETY: Allocates a `CVDisplayLink` for active displays; `link` is checked non-null.
        if unsafe { CVDisplayLinkCreateWithActiveCGDisplays(&mut link) } != K_CV_RETURN_SUCCESS || link.is_null() {
            return None;
        }
        let current_display_id = window.current_monitor().and_then(|m| {
            let did = m.native_id();
            // SAFETY: `link` is valid and `did` is a `CGDirectDisplayID`.
            (unsafe { CVDisplayLinkSetCurrentCGDisplay(link, did) } == K_CV_RETURN_SUCCESS).then_some(did)
        });
        let tick_pending = Arc::new(AtomicBool::new(false));
        let ctx = Box::into_raw(Box::new(DisplayLinkCtx {
            sink: TickSink::EventLoop(proxy, window_id),
            tick_pending: Arc::clone(&tick_pending),
        }));
        // SAFETY: `link` is valid and `ctx` stays alive until `CVDisplayLinkStop` + `Release` in `Drop`.
        if unsafe { CVDisplayLinkSetOutputCallback(link, cv_display_link_callback, ctx.cast()) } != K_CV_RETURN_SUCCESS {
            // SAFETY: Callback was never started; release the link and reclaim `ctx`.
            unsafe { CVDisplayLinkRelease(link); drop(Box::from_raw(ctx)); }
            return None;
        }
        Some(Self {
            backend: PacerBackend::CvDisplayLink { link, ctx, current_display_id },
            tick_pending,
            running: false,
            nominal_us,
        })
    }

    fn recreate_cv_link(did: u32, ctx: *mut DisplayLinkCtx) -> Option<CVDisplayLinkRef> {
        let mut fresh: CVDisplayLinkRef = std::ptr::null_mut();
        // SAFETY: Allocates a fresh `CVDisplayLink` covering hot-plugged displays and binds `ctx`.
        unsafe {
            if CVDisplayLinkCreateWithActiveCGDisplays(&mut fresh) != K_CV_RETURN_SUCCESS || fresh.is_null() {
                return None;
            }
            if CVDisplayLinkSetCurrentCGDisplay(fresh, did) != K_CV_RETURN_SUCCESS
                || CVDisplayLinkSetOutputCallback(fresh, cv_display_link_callback, ctx.cast()) != K_CV_RETURN_SUCCESS
            {
                CVDisplayLinkRelease(fresh);
                return None;
            }
        }
        Some(fresh)
    }

    pub(crate) fn sync_display(&mut self, window: &Window) {
        if let Some(mhz) = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()) {
            self.nominal_us = Some(interval_us_from_millihertz(mhz));
        }
        let PacerBackend::CvDisplayLink { link, ctx, current_display_id } = &mut self.backend else { return };
        let Some(monitor) = window.current_monitor() else { return };
        let did = monitor.native_id();
        if *current_display_id == Some(did) { return; }
        let was_running = self.running;
        if was_running {
            // SAFETY: Stop before retargeting `CGDirectDisplayID` per CoreVideo contract.
            unsafe { let _ = CVDisplayLinkStop(*link); }
            self.running = false;
        }
        // SAFETY: `*link` is stopped and valid.
        let ready = if unsafe { CVDisplayLinkSetCurrentCGDisplay(*link, did) } == K_CV_RETURN_SUCCESS {
            true
        } else if let Some(fresh) = Self::recreate_cv_link(did, *ctx) {
            // SAFETY: Old `*link` is already stopped; replace it with `fresh`.
            unsafe { CVDisplayLinkRelease(*link) };
            *link = fresh;
            true
        } else {
            false
        };
        *current_display_id = Some(did);
        if ready && was_running {
            self.tick_pending.store(false, Ordering::Release);
            // SAFETY: `*link` is valid and stopped.
            self.running = unsafe { CVDisplayLinkStart(*link) } == K_CV_RETURN_SUCCESS;
        }
    }
}

impl VsyncPacer for MacOsDisplayLinkPacer {
    fn set_active(&mut self, active: bool) {
        if active == self.running {
            return;
        }
        match &self.backend {
            PacerBackend::CaDisplayLink { display_link, .. } => {
                self.tick_pending.store(false, Ordering::Release);
                // SAFETY: `display_link` is retained and attached to `mainRunLoop`.
                unsafe { msg_void_bool(*display_link, sel(b"setPaused:\0"), !active) };
                self.running = active;
            }
            PacerBackend::CvDisplayLink { link, .. } => {
                if active {
                    self.tick_pending.store(false, Ordering::Release);
                    // SAFETY: `link` is valid and stopped.
                    self.running = unsafe { CVDisplayLinkStart(*link) } == K_CV_RETURN_SUCCESS;
                } else {
                    // SAFETY: `link` is valid; `CVDisplayLinkStop` waits synchronously for
                    // any in-flight callback to exit.
                    unsafe { let _ = CVDisplayLinkStop(*link); }
                    self.running = false;
                    self.tick_pending.store(false, Ordering::Release);
                }
            }
        }
    }

    #[inline]
    fn is_active(&self) -> bool {
        self.running
    }

    #[inline]
    fn on_tick_received(&self) {
        self.tick_pending.store(false, Ordering::Release);
    }

    #[inline]
    fn nominal_interval_us(&self) -> Option<u32> {
        self.nominal_us
    }
}

impl Drop for MacOsDisplayLinkPacer {
    fn drop(&mut self) {
        match &self.backend {
            PacerBackend::CaDisplayLink { display_link, target } => {
                with_autorelease_pool(|| {
                    // SAFETY: Invalidating detaches `display_link` from `mainRunLoop` and
                    // releases its retain on `target` before we release both objects.
                    unsafe {
                        msg_void0(*display_link, sel(b"invalidate\0"));
                        msg_void0(*display_link, sel(b"release\0"));
                    }
                    Self::remove_target_and_release(*target);
                });
            }
            PacerBackend::CvDisplayLink { link, ctx, .. } => {
                // SAFETY: Unconditionally stop before releasing and reclaiming `ctx`.
                unsafe {
                    let _ = CVDisplayLinkStop(*link);
                    CVDisplayLinkRelease(*link);
                    drop(Box::from_raw(*ctx));
                }
            }
        }
        self.running = false;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use crate::macos_objc::nsstring_to_string;

    use super::*;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
    }

    #[test]
    fn macos_display_link_target_dispatch_coalescing_and_cv_lifecycle() {
        let before_len = DISPLAY_LINK_TARGETS.lock().unwrap_or_else(|e| e.into_inner()).len();
        with_autorelease_pool(|| {
            let target_cls = display_link_target_class();
            assert!(!target_cls.is_null(), "NvSkiaShellDisplayLinkTarget must register");
            assert_eq!(target_cls, display_link_target_class());

            // SAFETY: Allocates a target, dispatches `nvOnDisplayLink:`, and releases it.
            unsafe {
                let target = msg_id0(msg_id0(target_cls, sel(b"alloc\0")), sel(b"init\0"));
                assert!(!target.is_null());
                let tick_sel = sel(b"nvOnDisplayLink:\0");
                assert!(responds_to_selector(target, tick_sel));

                let tick_pending = Arc::new(AtomicBool::new(false));
                let delivered = Arc::new(AtomicUsize::new(0));
                let ctx = Arc::new(DisplayLinkCtx {
                    sink: TickSink::Test(Arc::clone(&delivered), true),
                    tick_pending: Arc::clone(&tick_pending),
                });
                DISPLAY_LINK_TARGETS.lock().unwrap_or_else(|e| e.into_inner()).push((target as usize, ctx));

                let send_tick: unsafe extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
                send_tick(target, tick_sel, std::ptr::null_mut());
                send_tick(target, tick_sel, std::ptr::null_mut());
                assert_eq!(delivered.load(Ordering::Acquire), 1, "duplicate ticks must coalesce");
                assert!(tick_pending.load(Ordering::Acquire));
                tick_pending.store(false, Ordering::Release);
                send_tick(target, tick_sel, std::ptr::null_mut());
                assert_eq!(delivered.load(Ordering::Acquire), 2);

                MacOsDisplayLinkPacer::remove_target_and_release(target);
                assert_eq!(DISPLAY_LINK_TARGETS.lock().unwrap_or_else(|e| e.into_inner()).len(), before_len);

                let fail_pending = Arc::new(AtomicBool::new(false));
                DisplayLinkCtx {
                    sink: TickSink::Test(Arc::new(AtomicUsize::new(0)), false),
                    tick_pending: Arc::clone(&fail_pending),
                }.fire_tick();
                assert!(!fail_pending.load(Ordering::Acquire));

                assert!(!NSRunLoopCommonModes.is_null());
                assert_eq!(nsstring_to_string(NSRunLoopCommonModes).as_deref(), Some("kCFRunLoopCommonModes"));
            }
        });

        let mut link: CVDisplayLinkRef = std::ptr::null_mut();
        // SAFETY: Valid CoreVideo / CoreGraphics display link lifecycle.
        unsafe {
            assert_eq!(CVDisplayLinkCreateWithActiveCGDisplays(&mut link), K_CV_RETURN_SUCCESS);
            assert!(!link.is_null());
            let _ = CVDisplayLinkSetCurrentCGDisplay(link, CGMainDisplayID());
            let _ = CVDisplayLinkStart(link);
            let _ = CVDisplayLinkStop(link);
            CVDisplayLinkRelease(link);
        }
    }
}
