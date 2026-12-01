//! Per-window vsync-paced animation & scroll-physics loop for `hosts/skia-shell`.
//!
//! On macOS 14+, each window binds a native `CADisplayLink` via
//! `[NSWindow displayLinkWithTarget:selector:]` on `[NSRunLoop mainRunLoop]`
//! (`NSRunLoopCommonModes`), automatically tracking mixed-refresh displays (e.g. 60 Hz external +
//! 120 Hz ProMotion) with 0% idle CPU while paused. On macOS < 14 (or when `CADisplayLink` is
//! unavailable), each window falls back to a per-display CoreVideo `CVDisplayLink`
//! (`CVDisplayLinkSetCurrentCGDisplay`). On non-macOS (or when native display-link creation
//! fails), animating windows fall back to `ControlFlow::WaitUntil(next_frame_deadline)` using
//! their active monitor's refresh rate.

use std::time::{Duration, Instant};

use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::WindowId;

use super::multi_window::SurfaceWindow;
use super::window_host::DesktopWindowHost;
use super::DesktopApp;

/// Fallback display refresh rate when the OS/monitor does not report one (60 Hz = 60,000 mHz).
pub(crate) const DEFAULT_REFRESH_RATE_MILLIHERTZ: u32 = 60_000;

/// Deduplicates `window.request_redraw()` calls per window while visible until `RedrawRequested`
/// resets the flag. Never arms `redraw_pending` while occluded.
#[inline]
pub(crate) fn claim_redraw(redraw_pending: &mut bool, occluded: bool) -> bool {
    if occluded || *redraw_pending {
        false
    } else {
        *redraw_pending = true;
        true
    }
}

/// Converts a `winit` monitor refresh rate in millihertz (e.g. `60_000` for 60 Hz, `120_000` for
/// 120 Hz) into a per-frame [`Duration`], defaulting to 60 Hz when unavailable or invalid.
#[inline]
pub(crate) fn frame_interval_from_millihertz(refresh_rate_millihertz: Option<u32>) -> Duration {
    let mhz = refresh_rate_millihertz
        .filter(|&r| r >= 1_000)
        .unwrap_or(DEFAULT_REFRESH_RATE_MILLIHERTZ);
    Duration::from_nanos(1_000_000_000_000 / u64::from(mhz))
}

/// Computes the next frame deadline for `ControlFlow::WaitUntil` pacing given the previous
/// presentation instant (`last_frame`), current monotonic time (`now`), and monitor `interval`.
#[inline]
pub(crate) fn next_frame_deadline(
    last_frame: Option<Instant>,
    now: Instant,
    interval: Duration,
) -> Instant {
    match last_frame {
        Some(prev) => {
            let target = prev + interval;
            if target > now { target } else { now }
        }
        None => now + interval,
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, c_void};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    use nve_host_services::apple_objc::{
        cls, msg_id0, objc_msgSend, sel, with_autorelease_pool, Id, Sel,
    };
    use winit::event_loop::EventLoopProxy;
    use winit::platform::macos::MonitorHandleExtMacOS;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::{Window, WindowId};

    use crate::window::multi_window::HostWakeEvent;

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
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra_bytes: usize) -> Id;
        fn objc_registerClassPair(cls: Id);
        fn class_addMethod(cls: Id, name: Sel, imp: *const c_void, types: *const c_char) -> i8;
    }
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
        let raw = *DISPLAY_LINK_TARGET_CLASS.get_or_init(|| {
            // SAFETY: Allocates and registers a unique `NSObject` subclass once per process.
            unsafe {
                let existing = cls(b"NveSkiaShellDisplayLinkTarget\0");
                if !existing.is_null() { return existing as usize; }
                let super_cls = cls(b"NSObject\0");
                if super_cls.is_null() { return 0; }
                let sub = objc_allocateClassPair(super_cls, c"NveSkiaShellDisplayLinkTarget".as_ptr(), 0);
                if sub.is_null() { return 0; }
                class_addMethod(sub, sel(b"nveOnDisplayLink:\0"), on_ca_display_link as *const c_void, c"v@:@".as_ptr());
                objc_registerClassPair(sub);
                sub as usize
            }
        });
        raw as Id
    }

    #[inline]
    unsafe fn msg_void0(obj: Id, s: Sel) {
        // SAFETY: Caller guarantees `obj` and `s` match a `void` 0-arg Objective-C selector.
        unsafe {
            let f: unsafe extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as *const ());
            f(obj, s);
        }
    }

    #[inline]
    unsafe fn set_ca_paused(display_link: Id, paused: bool) {
        // SAFETY: `CADisplayLink.setPaused:` takes a single ObjC `BOOL` (`i8`).
        unsafe {
            let f: unsafe extern "C" fn(Id, Sel, i8) =
                std::mem::transmute(objc_msgSend as *const ());
            f(display_link, sel(b"setPaused:\0"), i8::from(paused));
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
            // SAFETY: Owned by `WindowVsyncPacer`, which synchronously calls `CVDisplayLinkStop` before drop.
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

    /// Per-window macOS vsync pacer: prefers macOS 14+ `NSWindow.displayLinkWithTarget:selector:`
    /// (`CADisplayLink`), falling back to per-display `CVDisplayLink` on macOS < 14.
    pub(crate) struct WindowVsyncPacer {
        backend: PacerBackend,
        tick_pending: Arc<AtomicBool>,
        running: bool,
    }

    impl WindowVsyncPacer {
        pub(crate) fn new(window: &Window, window_id: WindowId, proxy: EventLoopProxy<HostWakeEvent>) -> Option<Self> {
            Self::try_new_ca(window, window_id, proxy.clone()).or_else(|| Self::try_new_cv(window, window_id, proxy))
        }

        fn try_new_ca(window: &Window, window_id: WindowId, proxy: EventLoopProxy<HostWakeEvent>) -> Option<Self> {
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
                    let display_link = create_fn(ns_window, create_sel, target, sel(b"nveOnDisplayLink:\0"));
                    if display_link.is_null() {
                        Self::remove_target_and_release(target);
                        return None;
                    }
                    let _ = msg_id0(display_link, sel(b"retain\0"));
                    set_ca_paused(display_link, true);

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

                    Some(Self { backend: PacerBackend::CaDisplayLink { display_link, target }, tick_pending, running: false })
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

        fn try_new_cv(window: &Window, window_id: WindowId, proxy: EventLoopProxy<HostWakeEvent>) -> Option<Self> {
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
            Some(Self { backend: PacerBackend::CvDisplayLink { link, ctx, current_display_id }, tick_pending, running: false })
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

        pub(crate) fn set_active(&mut self, active: bool) {
            if active == self.running {
                return;
            }
            match &self.backend {
                PacerBackend::CaDisplayLink { display_link, .. } => {
                    self.tick_pending.store(false, Ordering::Release);
                    // SAFETY: `display_link` is retained and attached to `mainRunLoop`.
                    unsafe { set_ca_paused(*display_link, !active) };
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
        pub(crate) fn is_active(&self) -> bool {
            self.running
        }

        #[inline]
        pub(crate) fn on_tick_received(&self) {
            self.tick_pending.store(false, Ordering::Release);
        }
    }

    impl Drop for WindowVsyncPacer {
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
    mod macos_tests {
        use std::sync::atomic::AtomicUsize;

        use nve_host_services::apple_objc::nsstring_to_string;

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
                assert!(!target_cls.is_null(), "NveSkiaShellDisplayLinkTarget must register");
                assert_eq!(target_cls, display_link_target_class());

                // SAFETY: Allocates a target, dispatches `nveOnDisplayLink:`, and releases it.
                unsafe {
                    let target = msg_id0(msg_id0(target_cls, sel(b"alloc\0")), sel(b"init\0"));
                    assert!(!target.is_null());
                    let tick_sel = sel(b"nveOnDisplayLink:\0");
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

                    WindowVsyncPacer::remove_target_and_release(target);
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
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use winit::event_loop::EventLoopProxy;
    use winit::window::{Window, WindowId};
    use crate::window::multi_window::HostWakeEvent;

    pub(crate) struct WindowVsyncPacer;
    impl WindowVsyncPacer {
        pub(crate) fn new(_w: &Window, _id: WindowId, _p: EventLoopProxy<HostWakeEvent>) -> Option<Self> { None }
        pub(crate) fn sync_display(&mut self, _window: &Window) {}
        pub(crate) fn set_active(&mut self, _active: bool) {}
        #[inline] pub(crate) fn is_active(&self) -> bool { false }
        #[inline] pub(crate) fn on_tick_received(&self) {}
    }
}

pub(crate) use imp::WindowVsyncPacer;

impl<A: DesktopApp> SurfaceWindow<A> {
    /// Syncs this window's native vsync pacer with its visibility, suspension, and animation
    /// state so idle or occluded windows consume 0% CPU.
    pub(crate) fn sync_vsync_pacer(&mut self) {
        let active = !self.occluded && !self.recovery.suspended && self.animating;
        if let Some(pacer) = self.vsync_pacer.as_mut() {
            if active && !pacer.is_active() {
                pacer.sync_display(&self.window);
            }
            pacer.set_active(active);
        }
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Handles a per-window `HostWakeEvent::VsyncTick(window_id)` from that window's display link.
    pub(crate) fn handle_vsync_tick(&mut self, window_id: WindowId) {
        let Some(sw) = self.windows.get_mut(&window_id) else {
            return;
        };
        if let Some(pacer) = sw.vsync_pacer.as_ref() {
            pacer.on_tick_received();
        }
        if !sw.occluded && !sw.recovery.suspended && sw.animating {
            sw.request_redraw();
        } else if let Some(pacer) = sw.vsync_pacer.as_mut() {
            pacer.set_active(false);
        }
    }

    /// Updates `ControlFlow` for GPU recovery retries and fallback animation pacing on windows
    /// that are not actively paced by a native [`WindowVsyncPacer`].
    pub(crate) fn drive_frame_pacing(
        &mut self,
        event_loop: &ActiveEventLoop,
        recovery_deadline: Option<Instant>,
    ) {
        let mut anim_deadline: Option<Instant> = None;
        let mut now: Option<Instant> = None;
        for sw in self.windows.values_mut() {
            sw.sync_vsync_pacer();
            if sw.occluded || sw.recovery.suspended || !sw.animating || sw.redraw_pending {
                continue;
            }
            if sw.vsync_pacer.as_ref().is_some_and(WindowVsyncPacer::is_active) {
                continue;
            }
            let now = *now.get_or_insert_with(Instant::now);
            let refresh_mhz = sw
                .window
                .current_monitor()
                .and_then(|m| m.refresh_rate_millihertz());
            let interval = frame_interval_from_millihertz(refresh_mhz);
            let deadline = next_frame_deadline(sw.last_frame_time, now, interval);
            if deadline <= now {
                sw.request_redraw();
            } else {
                anim_deadline = Some(anim_deadline.map_or(deadline, |cur| cur.min(deadline)));
            }
        }
        let combined = match (recovery_deadline, anim_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(d), None) | (None, Some(d)) => Some(d),
            (None, None) => None,
        };
        match combined {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_interval_computes_60hz_120hz_and_invalid_fallback() {
        let hz60 = Duration::from_nanos(1_000_000_000_000 / 60_000);
        assert_eq!(frame_interval_from_millihertz(None), hz60);
        assert_eq!(frame_interval_from_millihertz(Some(0)), hz60);
        assert_eq!(frame_interval_from_millihertz(Some(500)), hz60);
        assert_eq!(frame_interval_from_millihertz(Some(120_000)), Duration::from_nanos(1_000_000_000_000 / 120_000));
        assert_eq!(frame_interval_from_millihertz(Some(144_000)), Duration::from_nanos(1_000_000_000_000 / 144_000));
    }

    #[test]
    fn next_frame_deadline_paces_and_clamps_overdue_frames() {
        let t0 = Instant::now();
        let interval = Duration::from_millis(16);

        assert_eq!(next_frame_deadline(None, t0, interval), t0 + interval);
        let t_mid = t0 + Duration::from_millis(5);
        assert_eq!(next_frame_deadline(Some(t0), t_mid, interval), t0 + interval);
        let t_late = t0 + Duration::from_millis(25);
        assert_eq!(next_frame_deadline(Some(t0), t_late, interval), t_late);
    }

    #[test]
    fn redraw_pending_deduplicates_and_resets_across_occlusion() {
        let mut pending = false;
        assert!(!claim_redraw(&mut pending, true));
        assert!(!pending);
        assert!(claim_redraw(&mut pending, false));
        assert!(pending);
        assert!(!claim_redraw(&mut pending, false));
        pending = false;
        assert!(claim_redraw(&mut pending, false));
    }
}
