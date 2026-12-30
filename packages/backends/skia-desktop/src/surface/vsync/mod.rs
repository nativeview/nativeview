//! Per-window pluggable vsync pacing (`VsyncPacer`) and unified `TickDemand` scheduling for
//! `nativeview-backend-skia-desktop`.
//!
//! - **macOS**: `CADisplayLink` (macOS 14+) / per-display `CVDisplayLink` (< 14) (`macos.rs`).
//! - **Windows**: parkable `Condvar`-gated `DwmFlush` worker thread (`windows.rs`).
//! - **Linux**: `WaylandWinitPacer` (`wl_surface.frame` via `winit`) on Wayland, `TimerVsyncPacer`
//!   on X11/headless (`linux.rs`).
//! - **Custom / tests**: inject any [`VsyncPacer`] (e.g. [`nativeview_engine::ManualVsyncPacer`])
//!   via [`DesktopWindowHost::set_vsync_pacer_factory`] or [`SurfaceWindow::set_vsync_pacer`].

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::mach_uptime_ns;
mod linux;
mod windows;

use std::time::{Duration, Instant};

use nativeview_engine::{
    FrameRateHint, TickDemand, TimerVsyncPacer, VsyncPacer, DEFAULT_REFRESH_RATE_MILLIHERTZ,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::multi_window::{HostWakeEvent, SurfaceWindow};
use crate::window::DesktopWindowHost;
use crate::DesktopApp;

/// Factory creating a custom [`VsyncPacer`] per spawned OS window.
pub type VsyncPacerFactory =
    Box<dyn FnMut(WindowId, EventLoopProxy<HostWakeEvent>) -> Box<dyn VsyncPacer> + Send>;

/// Explicit damage can still reach a covered macOS window. Visibility queries
/// involve AppKit, so avoid them on the normal (unoccluded) path.
#[inline]
pub(crate) fn drawable(occluded: bool, shown: impl FnOnce() -> bool) -> bool {
    !occluded || (cfg!(target_os = "macos") && shown())
}

#[inline]
pub(crate) fn claim_redraw(pending: &mut bool) -> bool {
    !std::mem::replace(pending, true)
}

/// Converts a `winit` monitor refresh rate in millihertz into a per-frame [`Duration`].
#[inline]
#[cfg(test)]
pub(crate) fn frame_interval_from_millihertz(refresh_rate_millihertz: Option<u32>) -> Duration {
    let mhz = refresh_rate_millihertz.unwrap_or(DEFAULT_REFRESH_RATE_MILLIHERTZ);
    Duration::from_micros(u64::from(nativeview_engine::interval_us_from_millihertz(mhz)))
}

/// Per-window vsync pacer combining OS-native implementations and injected custom [`VsyncPacer`]s.
pub(crate) enum WindowVsyncPacer {
    #[cfg(target_os = "macos")]
    MacOs(macos::MacOsDisplayLinkPacer),
    #[cfg_attr(
        not(target_os = "windows"),
        expect(dead_code, reason = "constructed only on Windows DWM targets")
    )]
    WindowsDwm(windows::VblankWorkerPacer),
    #[cfg_attr(
        all(not(test), any(target_os = "macos", target_os = "windows")),
        expect(
            dead_code,
            reason = "constructed only on Wayland/Unix targets and unit tests"
        )
    )]
    Wayland(linux::WaylandWinitPacer),
    Timer(TimerVsyncPacer),
    Custom(Box<dyn VsyncPacer>),
}

impl WindowVsyncPacer {
    /// Constructs the platform-preferred vsync pacer for `window`.
    pub(crate) fn new(
        window: &Window,
        window_id: WindowId,
        proxy: EventLoopProxy<HostWakeEvent>,
    ) -> Self {
        let refresh_mhz = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .unwrap_or(DEFAULT_REFRESH_RATE_MILLIHERTZ);

        #[cfg(target_os = "macos")]
        {
            if let Some(pacer) = macos::MacOsDisplayLinkPacer::new(window, window_id, proxy) {
                return Self::MacOs(pacer);
            }
            Self::Timer(TimerVsyncPacer::new(refresh_mhz))
        }

        #[cfg(target_os = "windows")]
        {
            let fallback_us = Some(nativeview_engine::interval_us_from_millihertz(refresh_mhz));
            if let Some(pacer) = windows::new_dwm(window_id, proxy, fallback_us) {
                return Self::WindowsDwm(pacer);
            }
            Self::Timer(TimerVsyncPacer::new(refresh_mhz))
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = (window_id, proxy);
            if linux::is_wayland_window(window) {
                return Self::Wayland(linux::WaylandWinitPacer::new(refresh_mhz));
            }
            Self::Timer(TimerVsyncPacer::new(refresh_mhz))
        }
    }

    /// Wraps a caller-supplied [`VsyncPacer`] (e.g. [`nativeview_engine::ManualVsyncPacer`]).
    #[inline]
    pub(crate) fn from_custom(pacer: Box<dyn VsyncPacer>) -> Self {
        Self::Custom(pacer)
    }

    /// Refreshes display-specific pacing metadata after window move/resize/scale/system-wake.
    pub(crate) fn sync_display(&mut self, window: &Window) {
        let refresh_mhz = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz());
        match self {
            #[cfg(target_os = "macos")]
            Self::MacOs(p) => p.sync_display(window),
            Self::Wayland(p) => {
                if let Some(mhz) = refresh_mhz {
                    p.set_refresh_rate_millihertz(mhz);
                }
            }
            Self::Timer(p) => {
                if let Some(mhz) = refresh_mhz {
                    p.set_refresh_rate_millihertz(mhz);
                }
            }
            Self::WindowsDwm(p) => {
                if let Some(mhz) = refresh_mhz {
                    p.set_nominal_interval_us(Some(nativeview_engine::interval_us_from_millihertz(
                        mhz,
                    )));
                }
            }
            Self::Custom(_) => {}
        }
    }

    /// Returns `true` when the pacer relies on `window.request_redraw()` (Wayland `wl_surface.frame`)
    /// rather than an external `HostWakeEvent::VsyncTick` or `next_deadline_us`.
    #[inline]
    pub(crate) fn drives_winit_redraw(&self) -> bool {
        matches!(self, Self::Wayland(_))
    }
}

macro_rules! dispatch_pacer {
    ($this:expr, $method:ident ($($arg:expr),*)) => {
        match $this {
            #[cfg(target_os = "macos")]
            Self::MacOs(p) => p.$method($($arg),*),
            Self::WindowsDwm(p) => p.$method($($arg),*),
            Self::Wayland(p) => p.$method($($arg),*),
            Self::Timer(p) => p.$method($($arg),*),
            Self::Custom(p) => p.$method($($arg),*),
        }
    };
}

impl VsyncPacer for WindowVsyncPacer {
    fn set_active(&mut self, active: bool) { dispatch_pacer!(self, set_active(active)) }
    fn is_active(&self) -> bool { dispatch_pacer!(self, is_active()) }
    fn on_tick_received(&self) { dispatch_pacer!(self, on_tick_received()) }
    fn nominal_interval_us(&self) -> Option<u32> { dispatch_pacer!(self, nominal_interval_us()) }
    fn next_deadline_us(&self, last: Option<u64>, now: u64) -> Option<u64> { dispatch_pacer!(self, next_deadline_us(last, now)) }
    fn set_frame_rate_hint(&mut self, hint: FrameRateHint) { dispatch_pacer!(self, set_frame_rate_hint(hint)) }
    fn report_actual_work_duration_ns(&mut self, actual: u64, target: u64) { dispatch_pacer!(self, report_actual_work_duration_ns(actual, target)) }
}

/// Pure scheduling decision for one window during `about_to_wait`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PacingAction {
    /// Sleep at 0% CPU (`ControlFlow::Wait`) until woken by input or a push vsync tick.
    Sleep,
    /// Immediately request a redraw (timer/after-ms deadline expired or Wayland `wl_surface.frame`).
    RequestRedraw,
    /// Sleep until the returned monotonic deadline (`ControlFlow::WaitUntil`).
    WaitUntil(Instant),
}

/// Evaluates unified [`TickDemand`] pacing for one window, driving `pacer.set_active(...)` and
/// returning the event-loop [`PacingAction`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_window_pacing(
    demand: TickDemand,
    paused: bool,
    redraw_pending: bool,
    pacer: &mut WindowVsyncPacer,
    last_frame_us: Option<u64>,
    now: Instant,
    now_us: u64,
    after_ms_deadline: &mut Option<Instant>,
) -> PacingAction {
    let norm = demand.normalize();
    pacer.set_frame_rate_hint(FrameRateHint::for_demand(norm, paused));
    if paused {
        pacer.set_active(false);
        return PacingAction::Sleep;
    }
    match norm {
        TickDemand::Idle => {
            *after_ms_deadline = None;
            pacer.set_active(false);
            PacingAction::Sleep
        }
        TickDemand::NextFrame => {
            *after_ms_deadline = None;
            pacer.set_active(true);
            if redraw_pending {
                return PacingAction::Sleep;
            }
            if let Some(deadline_us) = pacer.next_deadline_us(last_frame_us, now_us) {
                if deadline_us <= now_us {
                    PacingAction::RequestRedraw
                } else {
                    match now.checked_add(Duration::from_micros(deadline_us - now_us)) {
                        Some(ts) => PacingAction::WaitUntil(ts),
                        None => PacingAction::RequestRedraw,
                    }
                }
            } else if pacer.drives_winit_redraw() {
                PacingAction::RequestRedraw
            } else {
                PacingAction::Sleep
            }
        }
        TickDemand::AfterMs(ms) => {
            pacer.set_active(false);
            if redraw_pending {
                return PacingAction::Sleep;
            }
            let deadline = *after_ms_deadline.get_or_insert_with(|| {
                now.checked_add(Duration::from_millis(u64::from(ms.max(1))))
                    .unwrap_or(now)
            });
            if deadline <= now {
                *after_ms_deadline = None;
                PacingAction::RequestRedraw
            } else {
                PacingAction::WaitUntil(deadline)
            }
        }
    }
}

impl<A: DesktopApp> SurfaceWindow<A> {
    /// Updates this window's active [`TickDemand`] and anchors any [`TickDemand::AfterMs`]
    /// deadline against `now`.
    pub(crate) fn set_tick_demand(&mut self, demand: TickDemand, now: Instant) {
        let norm = demand.normalize();
        self.tick_demand = norm;
        self.next_tick_deadline = match norm {
            TickDemand::AfterMs(ms) => now.checked_add(Duration::from_millis(u64::from(ms.max(1)))),
            TickDemand::Idle | TickDemand::NextFrame => None,
        };
    }

    /// Replaces this window's active [`VsyncPacer`] (pausing the previous pacer first).
    pub fn set_vsync_pacer(&mut self, pacer: Box<dyn VsyncPacer>) {
        self.vsync_pacer.set_active(false);
        self.vsync_pacer = WindowVsyncPacer::from_custom(pacer);
        self.sync_vsync_pacer();
    }

    /// Syncs this window's vsync pacer with its visibility, suspension, and [`TickDemand`] state
    /// so idle, `AfterMs`, or occluded windows consume 0% vsync CPU.
    pub(crate) fn sync_vsync_pacer(&mut self) {
        let paused = self.occluded || self.hibernated || self.recovery.suspended;
        let active = !paused && self.tick_demand == TickDemand::NextFrame;
        if active && !self.vsync_pacer.is_active() {
            self.vsync_pacer.sync_display(&self.window);
        }
        self.vsync_pacer
            .set_frame_rate_hint(FrameRateHint::for_demand(self.tick_demand, paused));
        self.vsync_pacer.set_active(active);
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Installs a custom [`VsyncPacerFactory`] used to build each newly spawned OS window's pacer.
    pub fn set_vsync_pacer_factory(&mut self, factory: VsyncPacerFactory) {
        self.vsync_pacer_factory = Some(factory);
    }

    /// Replaces an already-open window's [`VsyncPacer`] (returns `false` if `window_id` is absent).
    pub fn set_window_vsync_pacer(
        &mut self,
        window_id: WindowId,
        pacer: Box<dyn VsyncPacer>,
    ) -> bool {
        let Some(sw) = self.windows.get_mut(&window_id) else {
            return false;
        };
        sw.set_vsync_pacer(pacer);
        true
    }

    /// Handles a per-window `HostWakeEvent::VsyncTick(window_id)` from that window's pacer.
    pub(crate) fn handle_vsync_tick(&mut self, window_id: WindowId) {
        let Some(sw) = self.windows.get_mut(&window_id) else {
            return;
        };
        sw.vsync_pacer.on_tick_received();
        if !sw.occluded
            && !sw.hibernated
            && !sw.recovery.suspended
            && sw.tick_demand == TickDemand::NextFrame
        {
            sw.request_redraw();
        } else {
            sw.vsync_pacer.set_active(false);
        }
    }

    /// Updates `ControlFlow` for GPU recovery retries, `NextFrame` pacers (native push, Wayland,
    /// or timer `WaitUntil`), and `AfterMs(ms)` timed hook deadlines across all open windows.
    pub(crate) fn drive_frame_pacing(
        &mut self,
        event_loop: &ActiveEventLoop,
        recovery_deadline: Option<Instant>,
    ) {
        let mut wake_deadline: Option<Instant> = None;
        let now = Instant::now();
        for sw in self.windows.values_mut() {
            let paused = sw.occluded || sw.hibernated || sw.recovery.suspended;
            if !paused && sw.tick_demand == TickDemand::NextFrame && !sw.vsync_pacer.is_active() {
                sw.vsync_pacer.sync_display(&sw.window);
            }
            let now_us = now.saturating_duration_since(sw.clock_origin).as_micros() as u64;
            let last_frame_us = sw
                .last_frame_time
                .map(|t| t.saturating_duration_since(sw.clock_origin).as_micros() as u64);
            match plan_window_pacing(
                sw.tick_demand,
                paused,
                sw.redraw_pending,
                &mut sw.vsync_pacer,
                last_frame_us,
                now,
                now_us,
                &mut sw.next_tick_deadline,
            ) {
                PacingAction::Sleep => {}
                PacingAction::RequestRedraw => sw.request_redraw(),
                PacingAction::WaitUntil(deadline) => {
                    wake_deadline = Some(wake_deadline.map_or(deadline, |cur| cur.min(deadline)));
                }
            }
        }
        let combined = match (recovery_deadline, wake_deadline) {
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
    use nativeview_engine::ManualVsyncPacer;

    use super::*;

    #[test]
    fn frame_interval_computes_60hz_120hz_and_invalid_fallback() {
        let hz60 = Duration::from_micros(16_666);
        assert_eq!(frame_interval_from_millihertz(None), hz60);
        assert_eq!(frame_interval_from_millihertz(Some(0)), hz60);
        assert_eq!(frame_interval_from_millihertz(Some(500)), hz60);
        assert_eq!(frame_interval_from_millihertz(Some(120_000)), Duration::from_micros(8_333));
        assert_eq!(frame_interval_from_millihertz(Some(144_000)), Duration::from_micros(6_944));
    }

    #[test]
    fn explicit_damage_coalesces_while_covered_without_waking_vsync() {
        let (manual, handle) = ManualVsyncPacer::new();
        let mut pacer = WindowVsyncPacer::from_custom(Box::new(manual));
        let mut pending = false;
        let mut request = |covered, shown| drawable(covered, || shown) && claim_redraw(&mut pending);
        assert!(!request(true, false)); // minimized
        assert_eq!(request(true, true), cfg!(target_os = "macos"));
        assert!(!request(true, true));
        assert_eq!(request(false, true), !cfg!(target_os = "macos"));
        assert!(!request(false, true));
        pending = false; // RedrawRequested
        assert!(claim_redraw(&mut pending));
        for demand in [TickDemand::Idle, TickDemand::NextFrame, TickDemand::AfterMs(1)] {
            let action = plan_window_pacing(demand, true, pending, &mut pacer, None, Instant::now(), 0, &mut None);
            assert_eq!(action, PacingAction::Sleep);
            assert!(!handle.is_active());
        }
    }

    #[test]
    fn plan_window_pacing_handles_idle_next_frame_after_ms_and_manual_pacer() {
        let (manual, handle) = ManualVsyncPacer::new();
        let mut pacer = WindowVsyncPacer::from_custom(Box::new(manual));
        let origin = Instant::now();
        let mut after_deadline = None;

        // Idle -> inactive, sleep at 0% CPU.
        assert_eq!(
            plan_window_pacing(TickDemand::Idle, false, false, &mut pacer, None, origin, 0, &mut after_deadline),
            PacingAction::Sleep
        );
        assert!(!handle.is_active());
        assert_eq!(handle.frame_rate_hint(), FrameRateHint::Idle);

        // NextFrame with push-driven ManualVsyncPacer -> active + High ProMotion hint.
        assert_eq!(
            plan_window_pacing(TickDemand::NextFrame, false, false, &mut pacer, None, origin, 0, &mut after_deadline),
            PacingAction::Sleep
        );
        assert!(handle.is_active());
        assert_eq!(handle.frame_rate_hint(), FrameRateHint::High);
        assert_eq!(handle.active_transitions(), 1);
        assert!(handle.trigger_tick());
        pacer.on_tick_received();
        pacer.report_actual_work_duration_ns(3_100_000, 8_333_000);
        assert_eq!(handle.ticks_received(), 1);
        assert_eq!(handle.last_work_duration_ns(), Some((3_100_000, 8_333_000)));

        // AfterMs(500) -> pacer disarmed, Default hint, WaitUntil anchored at origin + 500ms.
        let action = plan_window_pacing(
            TickDemand::AfterMs(500),
            false,
            false,
            &mut pacer,
            None,
            origin,
            0,
            &mut after_deadline,
        );
        assert!(!handle.is_active());
        assert_eq!(handle.frame_rate_hint(), FrameRateHint::Default);
        assert_eq!(action, PacingAction::WaitUntil(origin + Duration::from_millis(500)));

        // Re-evaluating mid-wait preserves original deadline (does NOT postpone).
        let t_mid = origin + Duration::from_millis(200);
        let action_mid = plan_window_pacing(
            TickDemand::AfterMs(500),
            false,
            false,
            &mut pacer,
            None,
            t_mid,
            200_000,
            &mut after_deadline,
        );
        assert_eq!(action_mid, PacingAction::WaitUntil(origin + Duration::from_millis(500)));

        // Once deadline passes -> RequestRedraw and clear deadline.
        let t_due = origin + Duration::from_millis(500);
        let action_due = plan_window_pacing(
            TickDemand::AfterMs(500),
            false,
            false,
            &mut pacer,
            None,
            t_due,
            500_000,
            &mut after_deadline,
        );
        assert_eq!(action_due, PacingAction::RequestRedraw);
        assert!(after_deadline.is_none());

        // Occluded/suspended always pauses pacer, resets hint to Idle, and sleeps.
        assert_eq!(
            plan_window_pacing(TickDemand::NextFrame, true, false, &mut pacer, None, t_due, 500_000, &mut after_deadline),
            PacingAction::Sleep
        );
        assert!(!handle.is_active());
        assert_eq!(handle.frame_rate_hint(), FrameRateHint::Idle);
    }

    #[test]
    fn plan_window_pacing_drives_timer_and_wayland_pacers() {
        let origin = Instant::now();
        let mut after_deadline = None;

        // Timer pacer returns WaitUntil before interval, RequestRedraw once due.
        let mut timer = WindowVsyncPacer::Timer(TimerVsyncPacer::new(120_000));
        let act = plan_window_pacing(
            TickDemand::NextFrame,
            false,
            false,
            &mut timer,
            Some(10_000),
            origin + Duration::from_micros(12_000),
            12_000,
            &mut after_deadline,
        );
        assert!(timer.is_active());
        assert_eq!(act, PacingAction::WaitUntil(origin + Duration::from_micros(18_333)));

        let act_due = plan_window_pacing(
            TickDemand::NextFrame,
            false,
            false,
            &mut timer,
            Some(10_000),
            origin + Duration::from_micros(20_000),
            20_000,
            &mut after_deadline,
        );
        assert_eq!(act_due, PacingAction::RequestRedraw);

        // Wayland pacer requests redraw via winit `wl_surface.frame` when !redraw_pending.
        let mut wl = WindowVsyncPacer::Wayland(linux::WaylandWinitPacer::new(60_000));
        assert_eq!(
            plan_window_pacing(TickDemand::NextFrame, false, false, &mut wl, None, origin, 0, &mut after_deadline),
            PacingAction::RequestRedraw
        );
        assert_eq!(
            plan_window_pacing(TickDemand::NextFrame, false, true, &mut wl, None, origin, 0, &mut after_deadline),
            PacingAction::Sleep
        );
        assert_eq!(
            plan_window_pacing(TickDemand::Idle, false, false, &mut wl, None, origin, 0, &mut after_deadline),
            PacingAction::Sleep
        );
        assert!(!wl.is_active());
    }
}
