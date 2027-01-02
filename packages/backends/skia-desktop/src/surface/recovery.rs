//! Bounded GPU context-loss recovery state machine, safe teardown-before-rebuild orchestration,
//! `Softbuffer` CPU degradation, and `ControlFlow::WaitUntil` backoff scheduling.

use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_backend_skia::gpu::{
    GpuBackendKind, GpuContextLossReason, GpuFramePresenter, MemoryPressureLevel,
};
use nativeview_engine::VsyncPacer;
use nativeview_resources::MemoryPressureHub;

use crate::multi_window::{
    attach_hardware_presenter, create_cpu_presenter, create_presenter, SurfaceWindow,
    WindowPresenter,
};
use crate::session::OffscreenMode;
use crate::window::DesktopWindowHost;
use crate::DesktopApp;

/// Maximum hardware GPU recovery attempts allowed within [`RECOVERY_WINDOW`] before degrading to CPU.
pub const RECOVERY_MAX_ATTEMPTS: u8 = 3;
/// Sliding window duration for [`RECOVERY_MAX_ATTEMPTS`] circuit-breaking.
pub const RECOVERY_WINDOW: Duration = Duration::from_secs(10);
/// Monotonic per-attempt backoff schedule (`0 ms -> 100 ms -> 500 ms`).
pub const RECOVERY_BACKOFFS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_millis(100),
    Duration::from_millis(500),
];

/// Action taken when a direct-paint plugin signals asynchronous invalidation for a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginInvalidationAction {
    /// Window can present now and has direct-paint ops: request a surgical redraw immediately.
    RequestRedraw,
    /// Window is non-hibernated with direct-paint ops but cannot present yet: defer until presentable.
    DeferRedraw,
    /// Window is hibernated or has no direct-paint ops: no redraw required.
    Ignore,
}

#[inline]
pub(crate) const fn plugin_invalidation_action(
    can_present: bool,
    hibernated: bool,
    has_direct_paint_ops: bool,
) -> PluginInvalidationAction {
    if !has_direct_paint_ops || hibernated {
        PluginInvalidationAction::Ignore
    } else if can_present {
        PluginInvalidationAction::RequestRedraw
    } else {
        PluginInvalidationAction::DeferRedraw
    }
}

/// Action returned by [`PresenterRecoveryState`] when handling GPU context loss or rebuild failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryDecision {
    /// Tear down the lost swapchain and recreate a hardware swapchain immediately.
    RebuildNow,
    /// Leave presenter `Vacant` and retry hardware rebuild at the returned monotonic deadline.
    ScheduleRetry(Instant),
    /// Circuit breaker tripped (3 failures within 10 s): degrade cleanly to CPU `Softbuffer`.
    DegradeToCpu,
}

/// Per-window bounded GPU context-loss recovery state machine using monotonic [`Instant`]s.
#[derive(Debug, Clone)]
pub struct PresenterRecoveryState {
    /// Preferred hardware or CPU rendering backend configured for this window.
    pub preferred_backend: GpuBackendKind,
    /// Whether VSync presentation is enabled when rebuilding hardware swapchains.
    pub vsync: bool,
    /// Recovery attempts recorded inside the current [`RECOVERY_WINDOW`].
    pub attempts_in_window: u8,
    /// Start timestamp of the current circuit-breaker sliding window.
    pub window_start: Option<Instant>,
    /// Next scheduled hardware rebuild retry timestamp, if waiting on backoff.
    pub retry_after: Option<Instant>,
    /// Whether the circuit breaker tripped and degraded this window to CPU presentation.
    pub degraded_to_cpu: bool,
    /// Whether this window is currently suspended (pausing rebuild retries).
    pub suspended: bool,
    /// Most recently observed [`GpuContextLossReason`], if any.
    pub last_loss_reason: Option<GpuContextLossReason>,
    /// Cumulative number of successful hardware swapchain recoveries.
    pub total_recoveries: u64,
}

impl PresenterRecoveryState {
    /// Initializes a clean recovery state machine for `preferred_backend` and `vsync`.
    pub fn new(preferred_backend: GpuBackendKind, vsync: bool) -> Self {
        Self {
            preferred_backend,
            vsync,
            attempts_in_window: 0,
            window_start: None,
            retry_after: None,
            degraded_to_cpu: false,
            suspended: false,
            last_loss_reason: None,
            total_recoveries: 0,
        }
    }

    fn reset_window_if_expired(&mut self, now: Instant) {
        if self
            .window_start
            .is_none_or(|start| now.saturating_duration_since(start) > RECOVERY_WINDOW)
        {
            self.window_start = Some(now);
            self.attempts_in_window = 0;
        }
    }

    /// Marks this window suspended and cancels any pending backoff timer until `resumed`.
    pub fn mark_suspended(&mut self) {
        self.suspended = true;
        self.retry_after = None;
    }

    /// Records a GPU context loss at `now` and returns the bounded recovery decision.
    pub fn on_context_lost(
        &mut self,
        reason: GpuContextLossReason,
        now: Instant,
    ) -> RecoveryDecision {
        self.last_loss_reason = Some(reason);
        if !self.preferred_backend.is_hardware() {
            self.degraded_to_cpu = true;
            self.retry_after = None;
            return RecoveryDecision::DegradeToCpu;
        }
        self.reset_window_if_expired(now);
        if self.attempts_in_window >= RECOVERY_MAX_ATTEMPTS {
            self.degraded_to_cpu = true;
            self.retry_after = None;
            return RecoveryDecision::DegradeToCpu;
        }
        let idx = self.attempts_in_window as usize;
        self.attempts_in_window = self.attempts_in_window.saturating_add(1);
        let delay = RECOVERY_BACKOFFS[idx.min(RECOVERY_BACKOFFS.len() - 1)];
        if delay.is_zero() {
            self.retry_after = None;
            RecoveryDecision::RebuildNow
        } else {
            let deadline = now + delay;
            self.retry_after = Some(deadline);
            RecoveryDecision::ScheduleRetry(deadline)
        }
    }

    /// Records a failed hardware swapchain recreation attempt at `now`.
    pub fn on_rebuild_failed(&mut self, now: Instant) -> RecoveryDecision {
        if !self.preferred_backend.is_hardware() {
            self.degraded_to_cpu = true;
            self.retry_after = None;
            return RecoveryDecision::DegradeToCpu;
        }
        self.reset_window_if_expired(now);
        if self.attempts_in_window == 0 {
            // Count the initial rebuild attempt that just failed (e.g. post-suspend resume or
            // after sliding-window expiry) so backoff starts at `RECOVERY_BACKOFFS[1]` (100 ms).
            self.attempts_in_window = 1;
        }
        if self.attempts_in_window >= RECOVERY_MAX_ATTEMPTS {
            self.degraded_to_cpu = true;
            self.retry_after = None;
            return RecoveryDecision::DegradeToCpu;
        }
        let idx = self.attempts_in_window as usize;
        self.attempts_in_window = self.attempts_in_window.saturating_add(1);
        let delay = RECOVERY_BACKOFFS[idx.min(RECOVERY_BACKOFFS.len() - 1)];
        let deadline = now + delay;
        self.retry_after = Some(deadline);
        RecoveryDecision::ScheduleRetry(deadline)
    }

    /// Records a successful hardware swapchain recreation. Keeps `attempts_in_window` intact inside
    /// the current 10-second sliding window so flapping drivers still trip the circuit breaker.
    pub fn on_rebuild_succeeded(&mut self) {
        self.retry_after = None;
        self.degraded_to_cpu = false;
        self.suspended = false;
        self.total_recoveries = self.total_recoveries.saturating_add(1);
    }

    /// Re-arms a single hardware probe on OS sleep/wake when previously degraded to CPU.
    /// Sets `attempts_in_window = RECOVERY_MAX_ATTEMPTS` so a failing wake probe degrades back to
    /// Softbuffer immediately on `on_rebuild_failed` (0 ms blank screen).
    pub fn on_system_wake(&mut self, now: Instant) -> bool {
        if self.degraded_to_cpu && self.preferred_backend.is_hardware() {
            self.degraded_to_cpu = false;
            self.window_start = Some(now);
            self.attempts_in_window = RECOVERY_MAX_ATTEMPTS;
            self.retry_after = None;
            true
        } else {
            false
        }
    }

    /// Returns the next scheduled backoff retry deadline, if any (suppressed while suspended).
    #[inline]
    pub fn next_retry_at(&self) -> Option<Instant> {
        (!self.suspended).then_some(self.retry_after).flatten()
    }

    /// Consumes and returns `true` when a scheduled retry deadline is due at `now`.
    pub fn take_due_retry(&mut self, now: Instant) -> bool {
        if !self.suspended && self.retry_after.is_some_and(|at| now >= at) {
            self.retry_after = None;
            true
        } else {
            false
        }
    }
}

impl<A: DesktopApp> SurfaceWindow<A> {
    /// Handles a detected hardware GPU context loss: strictly evicts GPU caches and drops the
    /// old swapchain (`WindowPresenter::Vacant`) BEFORE attempting rebuild or CPU degradation.
    pub(crate) fn handle_context_loss(&mut self, reason: GpuContextLossReason, now: Instant) {
        if let WindowPresenter::Hardware(ref mut sw) = self.presenter {
            sw.evict_and_abandon_for_loss(reason);
        }
        self.session.backend().on_gpu_context_lost();
        // Drop the dead swapchain NOW (detaching Metal `CAMetalLayer` / Vulkan / DXGI surfaces)
        // before creating any replacement hardware device or Softbuffer surface.
        self.presenter = WindowPresenter::Vacant;

        match self.recovery.on_context_lost(reason, now) {
            RecoveryDecision::RebuildNow => self.try_rebuild_hardware_presenter(now),
            RecoveryDecision::ScheduleRetry(_) => {
                self.sync_title();
            }
            RecoveryDecision::DegradeToCpu => {
                self.degrade_to_softbuffer(Arc::from(format!(
                    "GPU context lost ({reason}); degraded to CPU"
                )));
            }
        }
    }

    /// Attempts to recreate the hardware GPU swapchain for this window, scheduling backoff or
    /// degrading to CPU `Softbuffer` on failure.
    pub(crate) fn try_rebuild_hardware_presenter(&mut self, now: Instant) {
        if let WindowPresenter::Hardware(ref mut sw) = self.presenter {
            sw.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
        }
        self.session.backend().on_gpu_context_lost();
        self.presenter = WindowPresenter::Vacant;

        match attach_hardware_presenter(
            &self.window,
            self.recovery.preferred_backend,
            self.recovery.vsync,
        ) {
            Ok(hw) => {
                self.presenter = WindowPresenter::Hardware(hw);
                self.session.set_offscreen_mode(OffscreenMode::HardwareWindow);
                self.recovery.on_rebuild_succeeded();
                self.sync_title();
                self.request_redraw();
            }
            Err(err) => {
                eprintln!("[nativeview-backend-skia-desktop] GPU swapchain recovery attempt failed: {err}");
                match self.recovery.on_rebuild_failed(now) {
                    RecoveryDecision::ScheduleRetry(_) => self.sync_title(),
                    RecoveryDecision::DegradeToCpu => {
                        self.degrade_to_softbuffer(Arc::from(format!("GPU recovery failed: {err}")));
                    }
                    RecoveryDecision::RebuildNow => {}
                }
            }
        }
    }

    /// Falls back cleanly to `WindowPresenter::Softbuffer` + `OffscreenMode::CpuOnly` (creating
    /// `GpuSurface::new_cpu` instead of touching the broken hardware GPU).
    pub(crate) fn degrade_to_softbuffer(&mut self, reason: Arc<str>) {
        if let WindowPresenter::Hardware(ref mut sw) = self.presenter {
            sw.evict_and_abandon_for_loss(
                self.recovery
                    .last_loss_reason
                    .unwrap_or(GpuContextLossReason::DeviceLost),
            );
        }
        self.session.backend().on_gpu_context_lost();
        self.presenter = WindowPresenter::Vacant;
        match create_cpu_presenter(&self.window, Some(reason)) {
            Ok(cpu) => {
                self.presenter = cpu;
                self.session.set_offscreen_mode(OffscreenMode::CpuOnly);
                self.sync_title();
                self.request_redraw();
            }
            Err(err) => {
                eprintln!("[nativeview-backend-skia-desktop] CPU presenter fallback failed: {err}");
            }
        }
    }

    /// Stops vsync pacing, trims GPU/renderer/session caches, and drops any
    /// `WindowPresenter::Hardware` swapchain to `Vacant` (preserving `[INV:gpu-context-loss-drop-order]`).
    pub(crate) fn vacate_hardware_presenter(&mut self) {
        self.vsync_pacer.set_active(false);
        self.redraw_pending = false;
        match &mut self.presenter {
            WindowPresenter::Hardware(hw) => {
                hw.trim_gpu_memory(MemoryPressureLevel::Background);
                self.presenter = WindowPresenter::Vacant;
            }
            #[cfg(target_os = "macos")]
            WindowPresenter::IoSurface { renderer, .. } => {
                renderer.trim_memory(MemoryPressureLevel::Background);
            }
            WindowPresenter::Softbuffer { renderer, .. } => {
                renderer.trim_memory(MemoryPressureLevel::Background);
            }
            WindowPresenter::Vacant => {}
        }
        self.session.trim_memory(MemoryPressureLevel::Background);
    }

    /// Hibernates this window to idle residency: hides the OS window and vacates its GPU swapchain
    /// while preserving `DesktopSession` UI state.
    pub(crate) fn hibernate(&mut self) {
        self.hibernated = true;
        self.window.set_visible(false);
        self.vacate_hardware_presenter();
    }

    /// Wakes a hibernated window: lazily recreates its presenter when `Vacant` (respecting
    /// `degraded_to_cpu` and falling back to CPU so a woken window never remains `Vacant`),
    /// shows & focuses the OS window, and schedules an immediate redraw.
    pub(crate) fn wake_from_hibernation(&mut self) {
        self.hibernated = false;
        self.redraw_pending = false;
        if matches!(self.presenter, WindowPresenter::Vacant) {
            let rebuilt = if self.recovery.degraded_to_cpu {
                create_cpu_presenter(&self.window, Some("degraded to CPU before hibernation".into()))
            } else {
                create_presenter(
                    &self.window,
                    self.recovery.preferred_backend,
                    self.recovery.vsync,
                )
            };
            match rebuilt {
                Ok(presenter) => {
                    self.session.set_offscreen_mode(
                        if matches!(presenter, WindowPresenter::Hardware(_)) {
                            OffscreenMode::HardwareWindow
                        } else {
                            OffscreenMode::CpuOnly
                        },
                    );
                    self.presenter = presenter;
                }
                Err(err) => {
                    eprintln!("[nativeview-backend-skia-desktop] failed to rebuild presenter on wake: {err}");
                    self.degrade_to_softbuffer(Arc::from(format!("wake presenter fallback: {err}")));
                }
            }
        }
        self.window.set_visible(true);
        self.window.focus_window();
        self.request_redraw();
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Drops hardware GPU swapchains cleanly on `ApplicationHandler::suspended` (and pauses any
    /// in-flight `Vacant` recovery backoff timers) while keeping `DesktopSession` UI state,
    /// `CompositorScene`, and CPU caches intact.
    pub(crate) fn handle_suspended(&mut self) {
        let _ = MemoryPressureHub::global().notify(MemoryPressureLevel::Background);
        if let Some(primary) = self.primary_session.as_mut() {
            primary.trim_memory(MemoryPressureLevel::Background);
        }
        for hs in self.headless_surfaces.values_mut() {
            hs.trim_memory(MemoryPressureLevel::Background);
        }
        for sw in self.windows.values_mut() {
            sw.recovery.mark_suspended();
            sw.vacate_hardware_presenter();
        }
    }

    /// Clears suspend state for all windows and rebuilds suspended `WindowPresenter::Vacant`
    /// hardware swapchains on `ApplicationHandler::resumed`.
    pub(crate) fn handle_resumed_vacant(&mut self) {
        let now = Instant::now();
        for sw in self.windows.values_mut() {
            sw.redraw_pending = false;
            let was_suspended = std::mem::replace(&mut sw.recovery.suspended, false);
            if sw.hibernated {
                continue;
            }
            if was_suspended && matches!(sw.presenter, WindowPresenter::Vacant) {
                sw.try_rebuild_hardware_presenter(now);
            } else if was_suspended {
                sw.flush_deferred_redraw();
            }
        }
    }

    /// Re-evaluates presentation eligibility after macOS deminiaturize, unhide, or Space-switch
    /// notifications where `WindowEvent::Occluded` did not transition, scheduling a single redraw
    /// for any window with deferred damage that is now presentable and flushing pending ACKs for
    /// windows that became non-presentable.
    pub(crate) fn handle_window_visibility_changed(&mut self) {
        let mut ack_windows = Vec::new();
        for (&wid, sw) in &mut self.windows {
            let outcome = crate::vsync::on_visibility_changed(
                sw.can_present(),
                &mut sw.redraw_pending,
                &mut sw.deferred_redraw,
            );
            if outcome.request_redraw {
                sw.window.request_redraw();
            }
            if outcome.ack_pending_frame {
                sw.session.app_mut().ack_presented_frame();
                ack_windows.push(wid);
            }
        }
        for wid in ack_windows {
            self.complete_reload_ack_for_window(wid);
        }
    }

    /// Handles OS wake notifications: re-probes hardware once for degraded windows, recovers any
    /// already-abandoned hardware swapchains, and schedules a clean redraw for live windows.
    pub(crate) fn handle_system_wake(&mut self) {
        let now = Instant::now();
        for sw in self.windows.values_mut() {
            if sw.hibernated {
                continue;
            }
            sw.redraw_pending = false;
            sw.vsync_pacer.sync_display(&sw.window);
            if sw.recovery.on_system_wake(now) {
                sw.try_rebuild_hardware_presenter(now);
            } else if let WindowPresenter::Hardware(ref mut hw) = sw.presenter {
                if hw.is_context_lost() {
                    sw.handle_context_loss(GpuContextLossReason::SystemWake, now);
                } else {
                    sw.request_redraw();
                }
            } else {
                sw.request_redraw();
            }
        }
    }

    /// Broadcasts OS memory pressure once to [`MemoryPressureHub::global`], then trims per-window
    /// `!Send` GPU/renderer presenters and private session caches in strict drop order.
    pub(crate) fn handle_memory_pressure(&mut self, level: MemoryPressureLevel) {
        let _ = MemoryPressureHub::global().notify(level);
        if let Some(primary) = self.primary_session.as_mut() {
            primary.trim_memory(level);
        }
        for hs in self.headless_surfaces.values_mut() {
            hs.trim_memory(level);
        }
        for sw in self.windows.values_mut() {
            match &mut sw.presenter {
                WindowPresenter::Hardware(hw) => hw.trim_gpu_memory(level),
                #[cfg(target_os = "macos")]
                WindowPresenter::IoSurface { renderer, .. } => renderer.trim_memory(level),
                WindowPresenter::Softbuffer { renderer, .. } => renderer.trim_memory(level),
                WindowPresenter::Vacant => {}
            }
            sw.session.trim_memory(level);
        }
    }

    /// Consumes a coalesced async plugin invalidation wake and requests surgical redraws
    /// (0 layout work, 0 paint-op re-emission).
    pub(crate) fn handle_plugin_invalidated(&mut self) {
        if let Some(primary) = self.primary_session.as_ref() {
            primary.backend().clear_plugin_wake_pending();
        }
        for hs in self.headless_surfaces.values() {
            hs.backend().clear_plugin_wake_pending();
        }
        for sw in self.windows.values_mut() {
            sw.session.backend().clear_plugin_wake_pending();
            match plugin_invalidation_action(
                sw.can_present(),
                sw.hibernated,
                sw.session.has_direct_paint_ops(),
            ) {
                PluginInvalidationAction::RequestRedraw => sw.request_redraw(),
                PluginInvalidationAction::DeferRedraw => sw.mark_deferred_redraw(),
                PluginInvalidationAction::Ignore => {}
            }
        }
    }

    /// Consumes a coalesced external-texture frame wake and redraws only windows displaying one.
    pub(crate) fn handle_external_frame(&mut self) {
        self.host_services.clear_external_frame_wake();
        for sw in self.windows.values_mut() {
            if !sw.occluded && !sw.hibernated && sw.session.has_external_texture_ops() {
                sw.request_redraw();
            }
        }
    }

    /// Executes any due GPU recovery retries and returns the earliest pending retry deadline.
    pub(crate) fn drive_recovery_retries(&mut self) -> Option<Instant> {
        let now = Instant::now();
        for sw in self.windows.values_mut() {
            if !sw.recovery.suspended
                && !sw.hibernated
                && matches!(sw.presenter, WindowPresenter::Vacant)
                && sw.recovery.take_due_retry(now)
            {
                sw.try_rebuild_hardware_presenter(now);
            }
        }
        self.windows
            .values()
            .filter(|sw| !sw.recovery.suspended && !sw.hibernated)
            .filter_map(|sw| sw.recovery.next_retry_at())
            .min()
    }
}
