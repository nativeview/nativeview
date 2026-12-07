//! macOS native per-window vsync pacer: prefers macOS 14+
//! `[NSWindow displayLinkWithTarget:selector:]` (`CADisplayLink`) and falls back to per-display
//! CoreVideo `CVDisplayLink` on macOS < 14.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_engine::{interval_us_from_millihertz, FrameRateHint, VsyncPacer};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::NSView;
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use winit::event_loop::EventLoopProxy;
use winit::platform::macos::MonitorHandleExtMacOS;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

use crate::multi_window::HostWakeEvent;

type CVReturn = i32;
type CVDisplayLinkRef = *mut c_void;
type CVDisplayLinkOutputCallback = unsafe extern "C" fn(
    CVDisplayLinkRef, *const c_void, *const c_void, u64, *mut u64, *mut c_void,
) -> CVReturn;

const K_CV_RETURN_SUCCESS: CVReturn = 0;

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

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "NvSkiaShellDisplayLinkTarget"]
    #[ivars = Arc<DisplayLinkCtx>]
    struct DisplayLinkTarget;

    impl DisplayLinkTarget {
        #[unsafe(method(nvOnDisplayLink:))]
        fn on_display_link(&self, _link: Option<&AnyObject>) {
            self.ivars().fire_tick();
        }
    }
);

impl DisplayLinkTarget {
    fn new(ctx: Arc<DisplayLinkCtx>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ctx);
        // SAFETY: `DisplayLinkTarget` inherits directly from `NSObject` whose `init` is safe.
        unsafe { msg_send![super(this), init] }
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
        display_link: Retained<CADisplayLink>,
        _target: Retained<DisplayLinkTarget>,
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
    last_hint: FrameRateHint,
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
        let ns_view_ptr = appkit.ns_view.as_ptr().cast::<NSView>();
        if ns_view_ptr.is_null() { return None; }
        autoreleasepool(|_| {
            // SAFETY: `ns_view_ptr` is a live AppKit `NSView` on the main thread.
            let ns_view = unsafe { &*ns_view_ptr };
            let ns_window = ns_view.window()?;
            // Guard macOS 14+ `-[NSWindow displayLinkWithTarget:selector:]` at runtime.
            if !ns_window.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
                return None;
            }
            let tick_pending = Arc::new(AtomicBool::new(false));
            let ctx = Arc::new(DisplayLinkCtx {
                sink: TickSink::EventLoop(proxy, window_id),
                tick_pending: Arc::clone(&tick_pending),
            });
            let target = DisplayLinkTarget::new(ctx);
            // SAFETY: Checked `respondsToSelector:` above; `target` implements `nvOnDisplayLink:`.
            let display_link = unsafe {
                ns_window.displayLinkWithTarget_selector(&target, sel!(nvOnDisplayLink:))
            };
            display_link.setPaused(true);

            let main_rl = NSRunLoop::mainRunLoop();
            // SAFETY: `NSRunLoopCommonModes` is a Foundation constant and `display_link` is
            // invalidated in `Drop` before releasing `target`.
            unsafe {
                display_link.addToRunLoop_forMode(&main_rl, NSRunLoopCommonModes);
            }

            Some(Self {
                backend: PacerBackend::CaDisplayLink {
                    display_link,
                    _target: target,
                },
                tick_pending,
                running: false,
                nominal_us,
                last_hint: FrameRateHint::Idle,
            })
        })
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
            last_hint: FrameRateHint::Idle,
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
                display_link.setPaused(!active);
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

    fn set_frame_rate_hint(&mut self, hint: FrameRateHint) {
        if hint == self.last_hint { return; }
        self.last_hint = hint;
        if hint == FrameRateHint::Idle { return; }
        if let PacerBackend::CaDisplayLink { display_link, .. } = &self.backend
            && display_link.respondsToSelector(sel!(setPreferredFrameRateRange:))
        {
            let (minimum, maximum, preferred) = hint.preferred_hz_range();
            display_link.setPreferredFrameRateRange(CAFrameRateRange { minimum, maximum, preferred });
        }
    }
}

impl Drop for MacOsDisplayLinkPacer {
    fn drop(&mut self) {
        match &self.backend {
            PacerBackend::CaDisplayLink { display_link, .. } => {
                autoreleasepool(|_| {
                    // Invalidating detaches `display_link` from `mainRunLoop` and releases its
                    // retain on `_target` before `Retained` drops release both objects.
                    display_link.invalidate();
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

    use super::*;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
    }

    #[test]
    fn macos_display_link_target_dispatch_coalescing_and_cv_lifecycle() {
        autoreleasepool(|_| {
            let tick_pending = Arc::new(AtomicBool::new(false));
            let delivered = Arc::new(AtomicUsize::new(0));
            let ctx = Arc::new(DisplayLinkCtx {
                sink: TickSink::Test(Arc::clone(&delivered), true),
                tick_pending: Arc::clone(&tick_pending),
            });
            let target = DisplayLinkTarget::new(ctx);
            assert!(target.respondsToSelector(sel!(nvOnDisplayLink:)));

            // SAFETY: `DisplayLinkTarget` defines `nvOnDisplayLink:` taking `Option<&AnyObject>`.
            unsafe {
                let _: () = msg_send![&*target, nvOnDisplayLink: Option::<&AnyObject>::None];
                let _: () = msg_send![&*target, nvOnDisplayLink: Option::<&AnyObject>::None];
            }
            assert_eq!(delivered.load(Ordering::Acquire), 1, "duplicate ticks must coalesce");
            assert!(tick_pending.load(Ordering::Acquire));
            tick_pending.store(false, Ordering::Release);
            // SAFETY: `DisplayLinkTarget` defines `nvOnDisplayLink:` taking `Option<&AnyObject>`.
            unsafe {
                let _: () = msg_send![&*target, nvOnDisplayLink: Option::<&AnyObject>::None];
            }
            assert_eq!(delivered.load(Ordering::Acquire), 2);
            drop(target);

            let fail_pending = Arc::new(AtomicBool::new(false));
            DisplayLinkCtx {
                sink: TickSink::Test(Arc::new(AtomicUsize::new(0)), false),
                tick_pending: Arc::clone(&fail_pending),
            }
            .fire_tick();
            assert!(!fail_pending.load(Ordering::Acquire));

            // SAFETY: `NSRunLoopCommonModes` is a Foundation constant `NSRunLoopMode`.
            let common_modes = unsafe { NSRunLoopCommonModes };
            assert_eq!(common_modes.to_string(), "kCFRunLoopCommonModes");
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
