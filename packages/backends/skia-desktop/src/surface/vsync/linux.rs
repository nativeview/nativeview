//! Linux Wayland vsync pacer leveraging `winit`'s native `wl_surface.frame` coalescing via
//! `window.request_redraw()` without fighting `winit`'s `wl_display` event queue.
//!
//! X11 and headless sessions fall back to [`nativeview_engine::TimerVsyncPacer`] updated from the
//! active monitor's `refresh_rate_millihertz`.

use nativeview_engine::{
    interval_us_from_millihertz, sanitize_refresh_rate_millihertz, VsyncPacer,
};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use winit::window::Window;

/// Returns `true` when `window` is backed by a Wayland surface (`RawWindowHandle::Wayland`).
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[inline]
pub(crate) fn is_wayland_window(window: &Window) -> bool {
    window
        .window_handle()
        .ok()
        .is_some_and(|h| matches!(h.as_raw(), RawWindowHandle::Wayland(_)))
}

/// Wayland [`VsyncPacer`] delegating frame callbacks to `winit`'s native `wl_surface.frame`
/// redraw coalescing (`window.request_redraw()`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct WaylandWinitPacer {
    millihertz: u32,
    active: bool,
}

impl WaylandWinitPacer {
    #[inline]
    #[cfg(any(test, not(any(target_os = "macos", target_os = "windows"))))]
    pub(crate) const fn new(millihertz: u32) -> Self {
        Self {
            millihertz: sanitize_refresh_rate_millihertz(millihertz),
            active: false,
        }
    }

    #[inline]
    pub(crate) fn set_refresh_rate_millihertz(&mut self, millihertz: u32) {
        self.millihertz = sanitize_refresh_rate_millihertz(millihertz);
    }
}

impl VsyncPacer for WaylandWinitPacer {
    #[inline]
    fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    #[inline]
    fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    fn nominal_interval_us(&self) -> Option<u32> {
        Some(interval_us_from_millihertz(self.millihertz))
    }

    #[inline]
    fn next_deadline_us(&self, _last_frame_us: Option<u64>, _now_us: u64) -> Option<u64> {
        // Push-driven via `winit` Wayland `wl_surface.frame` on `window.request_redraw()`.
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_winit_pacer_tracks_active_and_refresh_rate() {
        let mut pacer = WaylandWinitPacer::new(144_000);
        assert!(!pacer.is_active());
        assert_eq!(pacer.nominal_interval_us(), Some(6_944));
        assert_eq!(pacer.next_deadline_us(None, 0), None);

        pacer.set_active(true);
        assert!(pacer.is_active());
        assert_eq!(pacer.next_deadline_us(Some(1_000), 2_000), None);

        pacer.set_refresh_rate_millihertz(0);
        assert_eq!(pacer.nominal_interval_us(), Some(16_666));
        pacer.set_active(false);
        assert!(!pacer.is_active());
    }
}
