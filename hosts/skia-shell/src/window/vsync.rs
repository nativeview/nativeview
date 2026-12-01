//! Vsync-paced animation & scroll-physics loop for `hosts/skia-shell`.
//!
//! On macOS, uses a lightweight CoreVideo `CVDisplayLink` (zero extra crates) that runs only while
//! at least one window is animating (`0%` idle CPU) and wakes the `winit` event loop with
//! [`HostWakeEvent::VsyncTick`]. On non-macOS (or when `CVDisplayLink` creation fails), falls back
//! to `ControlFlow::WaitUntil(next_frame_deadline)` using the active monitor's refresh rate.

use std::time::{Duration, Instant};

use winit::event_loop::{ActiveEventLoop, ControlFlow};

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
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use winit::event_loop::EventLoopProxy;

    use crate::window::multi_window::HostWakeEvent;

    type CVReturn = i32;
    type CVDisplayLinkRef = *mut c_void;
    type CVDisplayLinkOutputCallback = unsafe extern "C" fn(
        display_link: CVDisplayLinkRef,
        in_now: *const c_void,
        in_output_time: *const c_void,
        flags_in: u64,
        flags_out: *mut u64,
        display_link_context: *mut c_void,
    ) -> CVReturn;

    const K_CV_RETURN_SUCCESS: CVReturn = 0;

    #[link(name = "CoreVideo", kind = "framework")]
    unsafe extern "C" {
        fn CVDisplayLinkCreateWithActiveCGDisplays(display_link_out: *mut CVDisplayLinkRef)
            -> CVReturn;
        fn CVDisplayLinkSetOutputCallback(
            display_link: CVDisplayLinkRef,
            callback: CVDisplayLinkOutputCallback,
            user_info: *mut c_void,
        ) -> CVReturn;
        fn CVDisplayLinkStart(display_link: CVDisplayLinkRef) -> CVReturn;
        fn CVDisplayLinkStop(display_link: CVDisplayLinkRef) -> CVReturn;
        fn CVDisplayLinkRelease(display_link: CVDisplayLinkRef);
    }

    struct DisplayLinkCtx {
        proxy: EventLoopProxy<HostWakeEvent>,
        tick_pending: Arc<AtomicBool>,
    }

    unsafe extern "C" fn display_link_callback(
        _display_link: CVDisplayLinkRef,
        _in_now: *const c_void,
        _in_output_time: *const c_void,
        _flags_in: u64,
        _flags_out: *mut u64,
        display_link_context: *mut c_void,
    ) -> CVReturn {
        if display_link_context.is_null() {
            return K_CV_RETURN_SUCCESS;
        }
        // SAFETY: `display_link_context` points to a heap-allocated `DisplayLinkCtx` owned by
        // `VsyncPacer`, which synchronously calls `CVDisplayLinkStop` before freeing it in `Drop`.
        let ctx = unsafe { &*display_link_context.cast::<DisplayLinkCtx>() };
        if ctx
            .tick_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            && ctx.proxy.send_event(HostWakeEvent::VsyncTick).is_err()
        {
            ctx.tick_pending.store(false, Ordering::Release);
        }
        K_CV_RETURN_SUCCESS
    }

    /// Lightweight macOS `CVDisplayLink` pacer. Starts only while animating and stops immediately
    /// when idle so quiescent windows consume 0% CPU.
    pub(crate) struct VsyncPacer {
        link: CVDisplayLinkRef,
        ctx: *mut DisplayLinkCtx,
        tick_pending: Arc<AtomicBool>,
        running: bool,
    }

    impl VsyncPacer {
        pub(crate) fn new(proxy: EventLoopProxy<HostWakeEvent>) -> Option<Self> {
            let mut link: CVDisplayLinkRef = std::ptr::null_mut();
            // SAFETY: Allocates a `CVDisplayLink` for active displays; `link` is checked non-null.
            let status = unsafe { CVDisplayLinkCreateWithActiveCGDisplays(&mut link) };
            if status != K_CV_RETURN_SUCCESS || link.is_null() {
                return None;
            }
            let tick_pending = Arc::new(AtomicBool::new(false));
            let ctx = Box::into_raw(Box::new(DisplayLinkCtx {
                proxy,
                tick_pending: Arc::clone(&tick_pending),
            }));
            // SAFETY: `link` is valid and `ctx` remains alive until after `CVDisplayLinkStop` +
            // `CVDisplayLinkRelease` in `Drop`.
            let cb_status =
                unsafe { CVDisplayLinkSetOutputCallback(link, display_link_callback, ctx.cast()) };
            if cb_status != K_CV_RETURN_SUCCESS {
                // SAFETY: Callback was never started; release the link and reclaim `ctx`.
                unsafe {
                    CVDisplayLinkRelease(link);
                    drop(Box::from_raw(ctx));
                }
                return None;
            }
            Some(Self {
                link,
                ctx,
                tick_pending,
                running: false,
            })
        }

        pub(crate) fn set_active(&mut self, active: bool) {
            if active == self.running {
                return;
            }
            if active {
                self.tick_pending.store(false, Ordering::Release);
                // SAFETY: `self.link` is valid and stopped.
                let status = unsafe { CVDisplayLinkStart(self.link) };
                self.running = status == K_CV_RETURN_SUCCESS;
            } else {
                // SAFETY: `self.link` is valid and running; `CVDisplayLinkStop` waits synchronously
                // for any in-flight callback to exit.
                unsafe {
                    let _ = CVDisplayLinkStop(self.link);
                }
                self.running = false;
                self.tick_pending.store(false, Ordering::Release);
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

    impl Drop for VsyncPacer {
        fn drop(&mut self) {
            // SAFETY: Unconditionally stop the display link (idempotent if already stopped) so no
            // callback can execute after `CVDisplayLinkRelease` and `Box::from_raw(self.ctx)`.
            unsafe {
                let _ = CVDisplayLinkStop(self.link);
                CVDisplayLinkRelease(self.link);
                drop(Box::from_raw(self.ctx));
            }
            self.running = false;
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use winit::event_loop::EventLoopProxy;

    use crate::window::multi_window::HostWakeEvent;

    pub(crate) struct VsyncPacer;

    impl VsyncPacer {
        pub(crate) fn new(_proxy: EventLoopProxy<HostWakeEvent>) -> Option<Self> {
            None
        }

        pub(crate) fn set_active(&mut self, _active: bool) {}

        #[inline]
        pub(crate) fn is_active(&self) -> bool {
            false
        }

        #[inline]
        pub(crate) fn on_tick_received(&self) {}
    }
}

pub(crate) use imp::VsyncPacer;

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Starts the native `CVDisplayLink` pacer when any non-occluded window is animating, and
    /// stops it immediately once all windows settle so idle CPU usage stays at 0%.
    pub(crate) fn sync_vsync_pacer(&mut self) {
        let any_animating = self.windows.values().any(|w| !w.occluded && w.animating);
        if let Some(pacer) = self.vsync_pacer.as_mut() {
            pacer.set_active(any_animating);
        }
    }

    /// Handles a `HostWakeEvent::VsyncTick` from the macOS `CVDisplayLink` callback.
    pub(crate) fn handle_vsync_tick(&mut self) {
        if let Some(pacer) = self.vsync_pacer.as_ref() {
            pacer.on_tick_received();
        }
        let mut any_animating = false;
        for sw in self.windows.values_mut() {
            if !sw.occluded && sw.animating {
                any_animating = true;
                sw.request_redraw();
            }
        }
        if !any_animating
            && let Some(pacer) = self.vsync_pacer.as_mut()
        {
            pacer.set_active(false);
        }
    }

    /// Updates `ControlFlow` for both GPU recovery retries and non-display-link animation pacing.
    pub(crate) fn drive_frame_pacing(
        &mut self,
        event_loop: &ActiveEventLoop,
        recovery_deadline: Option<Instant>,
    ) {
        self.sync_vsync_pacer();
        let pacer_running = self.vsync_pacer.as_ref().is_some_and(VsyncPacer::is_active);
        let mut anim_deadline: Option<Instant> = None;
        if !pacer_running {
            let now = Instant::now();
            for sw in self.windows.values_mut() {
                if sw.occluded || !sw.animating || sw.redraw_pending {
                    continue;
                }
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
        assert_eq!(
            frame_interval_from_millihertz(None),
            Duration::from_nanos(1_000_000_000_000 / 60_000)
        );
        assert_eq!(
            frame_interval_from_millihertz(Some(0)),
            Duration::from_nanos(1_000_000_000_000 / 60_000)
        );
        assert_eq!(
            frame_interval_from_millihertz(Some(500)),
            Duration::from_nanos(1_000_000_000_000 / 60_000)
        );
        assert_eq!(
            frame_interval_from_millihertz(Some(120_000)),
            Duration::from_nanos(1_000_000_000_000 / 120_000)
        );
        assert_eq!(
            frame_interval_from_millihertz(Some(144_000)),
            Duration::from_nanos(1_000_000_000_000 / 144_000)
        );
    }

    #[test]
    fn next_frame_deadline_paces_and_clamps_overdue_frames() {
        let t0 = Instant::now();
        let interval = Duration::from_millis(16);

        // First frame without a prior present waits one interval from `now`.
        assert_eq!(next_frame_deadline(None, t0, interval), t0 + interval);

        // Within interval: schedules exactly `prev + interval`.
        let t_mid = t0 + Duration::from_millis(5);
        assert_eq!(next_frame_deadline(Some(t0), t_mid, interval), t0 + interval);

        // Overdue frame: clamps to `now` so the event loop wakes immediately without stalling.
        let t_late = t0 + Duration::from_millis(25);
        assert_eq!(next_frame_deadline(Some(t0), t_late, interval), t_late);
    }

    #[test]
    fn redraw_pending_deduplicates_and_resets_across_occlusion() {
        let mut pending = false;
        // Occluded window must not arm `redraw_pending`.
        assert!(!claim_redraw(&mut pending, true));
        assert!(!pending);

        // Visible window claims once and deduplicates subsequent requests.
        assert!(claim_redraw(&mut pending, false));
        assert!(pending);
        assert!(!claim_redraw(&mut pending, false));

        // Occlusion/suspend clears `redraw_pending`; un-occluding can immediately claim again.
        pending = false;
        assert!(claim_redraw(&mut pending, false));
    }
}
