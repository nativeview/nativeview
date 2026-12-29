//! Composable cross-surface portal `Lift` primitive ([`LiftController`]).
//!
//! Elevates a live element into a top-layer / overlay portal during drag, reorder, press, or
//! cross-surface handoff while preserving its exact layout slot geometry and interrupting cleanly
//! back to origin with full velocity preservation (zero heap allocations in steady-state tick).

use nativeview_interop::{snap_rect_to_scale, WindowRect};

use crate::spec::ScreenRect;

use super::spring::{MorphSpringSpec, MorphSpringState};

/// Lifecycle phase of a lifted portal element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiftPhase {
    /// Resting inline inside its layout slot (no portal active).
    Grounded,
    /// Elevating out of its slot into the overlay portal (press / long-press pickup).
    Lifting,
    /// Actively tracking a pointer / drag gesture 1:1 while preserving the layout slot.
    Tracking,
    /// Interruptible spring return back to the preserved origin slot.
    SettlingToOrigin,
    /// Cross-surface screen-coordinate flight toward a target surface rect.
    SettlingToTarget,
    /// Arrived and handed off to the destination surface.
    HandedOff,
}

/// Configuration for [`LiftController`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiftConfig {
    /// Spring governing lift elevation, return-to-origin, and cross-surface flight.
    pub spring: MorphSpringSpec,
    /// Subtle pickup scale multiplier when lifted (`1.04` default).
    pub lifted_scale: f32,
    /// Optional screen work-area bounds clamping lifted flight coordinates.
    pub work_area: Option<ScreenRect>,
    /// Display scale factor used for pixel-boundary snapping (`1.0` default).
    pub scale_factor: f32,
}

impl Default for LiftConfig {
    #[inline]
    fn default() -> Self {
        Self {
            spring: MorphSpringSpec::from_duration_bounce(0.32, 0.12),
            lifted_scale: 1.04,
            work_area: None,
            scale_factor: 1.0,
        }
    }
}

/// Zero-allocation per-frame snapshot emitted by [`LiftController::tick`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiftSnapshot {
    /// Live screen/portal rectangle of the lifted element.
    pub current_rect: ScreenRect,
    /// Preserved layout slot geometry left behind in the origin layout tree.
    pub slot_rect: ScreenRect,
    /// Live corner radius in logical pixels.
    pub corner_radius: f32,
    /// Normalized elevation intensity in `0.0..=1.0` (drives shadow & backdrop vibrancy).
    pub elevation: f32,
    /// `true` while the element is mounted in the top-layer / cross-surface portal.
    pub portal_active: bool,
    /// `true` while the origin container must keep the exact `slot_rect` placeholder reserved.
    pub preserves_layout_slot: bool,
    /// Current phase.
    pub phase: LiftPhase,
    /// `true` when all springs are settled and display-link ticks can go idle.
    pub settled: bool,
}

#[inline]
fn sanitize_rect(r: ScreenRect) -> ScreenRect {
    ScreenRect::new(
        if r.x.is_finite() { r.x } else { 0.0 },
        if r.y.is_finite() { r.y } else { 0.0 },
        if r.width.is_finite() && r.width > 0.0 { r.width } else { 1.0 },
        if r.height.is_finite() && r.height > 0.0 { r.height } else { 1.0 },
    )
}

#[inline]
fn sanitize_non_neg(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { 0.0 }
}

/// Pure, sans-IO, zero-allocation controller for composable portal [`LiftController`].
#[derive(Debug, Clone, Copy)]
pub struct LiftController {
    config: LiftConfig,
    slot_rect: ScreenRect,
    origin_radius: f32,
    phase: LiftPhase,
    cx: MorphSpringState,
    cy: MorphSpringState,
    w: MorphSpringState,
    h: MorphSpringState,
    radius: MorphSpringState,
    elevation: MorphSpringState,
}

impl LiftController {
    /// Creates a grounded controller anchored to `slot_rect` with `origin_radius`.
    #[must_use]
    pub fn new(slot_rect: ScreenRect, origin_radius: f32, config: LiftConfig) -> Self {
        let slot = sanitize_rect(slot_rect);
        let r = sanitize_non_neg(origin_radius);
        Self {
            config,
            slot_rect: slot,
            origin_radius: r,
            phase: LiftPhase::Grounded,
            cx: MorphSpringState::settled(slot.x + slot.width * 0.5),
            cy: MorphSpringState::settled(slot.y + slot.height * 0.5),
            w: MorphSpringState::settled(slot.width),
            h: MorphSpringState::settled(slot.height),
            radius: MorphSpringState::settled(r),
            elevation: MorphSpringState::settled(0.0),
        }
    }

    #[must_use]
    #[inline]
    pub const fn phase(&self) -> LiftPhase {
        self.phase
    }

    #[must_use]
    #[inline]
    pub const fn slot_rect(&self) -> ScreenRect {
        self.slot_rect
    }

    #[must_use]
    #[inline]
    pub fn velocity(&self) -> (f32, f32) {
        (self.cx.velocity, self.cy.velocity)
    }

    /// Updates the preserved origin layout slot (e.g. if the underlying scroll list shifted while
    /// the element is lifted). While grounded, settles immediately to the new slot; while
    /// returning to origin, retargets seamlessly.
    pub fn update_slot_rect(&mut self, slot_rect: ScreenRect) {
        self.slot_rect = sanitize_rect(slot_rect);
        let cx = self.slot_rect.x + self.slot_rect.width * 0.5;
        let cy = self.slot_rect.y + self.slot_rect.height * 0.5;
        match self.phase {
            LiftPhase::Grounded => {
                self.cx = MorphSpringState::settled(cx);
                self.cy = MorphSpringState::settled(cy);
                self.w = MorphSpringState::settled(self.slot_rect.width);
                self.h = MorphSpringState::settled(self.slot_rect.height);
            }
            LiftPhase::SettlingToOrigin => {
                self.cx.retarget(cx);
                self.cy.retarget(cy);
                self.w.retarget(self.slot_rect.width);
                self.h.retarget(self.slot_rect.height);
            }
            _ => {}
        }
    }

    #[inline]
    fn effective_lifted_scale(&self) -> f32 {
        if self.config.lifted_scale.is_finite() && self.config.lifted_scale > 0.0 {
            self.config.lifted_scale
        } else {
            1.0
        }
    }

    /// Elevates the live element into the overlay portal while preserving `slot_rect`.
    pub fn begin_lift(&mut self) {
        if self.phase == LiftPhase::HandedOff {
            self.cx = MorphSpringState::settled(self.slot_rect.x + self.slot_rect.width * 0.5);
            self.cy = MorphSpringState::settled(self.slot_rect.y + self.slot_rect.height * 0.5);
            self.w = MorphSpringState::settled(self.slot_rect.width);
            self.h = MorphSpringState::settled(self.slot_rect.height);
            self.radius = MorphSpringState::settled(self.origin_radius);
            self.elevation = MorphSpringState::settled(0.0);
        }
        let scale = self.effective_lifted_scale();
        self.phase = LiftPhase::Lifting;
        self.w.retarget(self.slot_rect.width * scale);
        self.h.retarget(self.slot_rect.height * scale);
        self.radius.retarget(self.origin_radius);
        self.elevation.retarget(1.0);
    }

    /// Applies 1:1 pointer translation `(delta_x, delta_y)` and records instantaneous pointer
    /// velocity `(vel_x, vel_y)` in logical pixels/sec for momentum-preserving release or handoff.
    pub fn track_pointer(&mut self, delta_x: f32, delta_y: f32, vel_x: f32, vel_y: f32) {
        if self.phase == LiftPhase::Grounded {
            self.begin_lift();
        }
        self.phase = LiftPhase::Tracking;
        let dx = if delta_x.is_finite() { delta_x } else { 0.0 };
        let dy = if delta_y.is_finite() { delta_y } else { 0.0 };
        let vx = if vel_x.is_finite() { vel_x } else { 0.0 };
        let vy = if vel_y.is_finite() { vel_y } else { 0.0 };
        self.cx.value += dx;
        self.cx.target = self.cx.value;
        self.cx.velocity = vx;
        self.cy.value += dy;
        self.cy.target = self.cy.value;
        self.cy.velocity = vy;
        self.elevation.retarget(1.0);
    }

    /// Catches an in-flight returning or flying element mid-air back into 1:1 tracking with zero
    /// positional snap, clearing stale flight velocity and retargeting lifted geometry cleanly.
    pub fn interrupt_and_grab(&mut self) {
        if matches!(
            self.phase,
            LiftPhase::Lifting | LiftPhase::SettlingToOrigin | LiftPhase::SettlingToTarget
        ) {
            let scale = self.effective_lifted_scale();
            self.phase = LiftPhase::Tracking;
            self.cx.target = self.cx.value;
            self.cx.velocity = 0.0;
            self.cy.target = self.cy.value;
            self.cy.velocity = 0.0;
            self.w.retarget(self.slot_rect.width * scale);
            self.h.retarget(self.slot_rect.height * scale);
            self.radius.retarget(self.origin_radius);
            self.elevation.retarget(1.0);
        }
    }

    /// Launches a cross-surface screen-coordinate flight to `target_rect` / `target_radius`,
    /// preserving current live velocity (or overriding with non-zero release velocity).
    pub fn handoff_to_target(
        &mut self,
        target_rect: ScreenRect,
        target_radius: f32,
        release_vx: Option<f32>,
        release_vy: Option<f32>,
    ) {
        let dst = sanitize_rect(target_rect);
        if let Some(vx) = release_vx.filter(|v| v.is_finite()) {
            self.cx.velocity = vx;
        }
        if let Some(vy) = release_vy.filter(|v| v.is_finite()) {
            self.cy.velocity = vy;
        }
        self.phase = LiftPhase::SettlingToTarget;
        self.cx.retarget(dst.x + dst.width * 0.5);
        self.cy.retarget(dst.y + dst.height * 0.5);
        self.w.retarget(dst.width);
        self.h.retarget(dst.height);
        self.radius.retarget(sanitize_non_neg(target_radius));
        self.elevation.retarget(1.0);
    }

    /// Cancels lift/drag/flight and springs back cleanly to `slot_rect`, preserving live velocity
    /// (unless explicit finite release velocity overrides are supplied).
    pub fn cancel_to_origin(&mut self, release_vx: Option<f32>, release_vy: Option<f32>) {
        if self.phase == LiftPhase::Grounded {
            return;
        }
        if let Some(vx) = release_vx.filter(|v| v.is_finite()) {
            self.cx.velocity = vx;
        }
        if let Some(vy) = release_vy.filter(|v| v.is_finite()) {
            self.cy.velocity = vy;
        }
        self.phase = LiftPhase::SettlingToOrigin;
        self.cx.retarget(self.slot_rect.x + self.slot_rect.width * 0.5);
        self.cy.retarget(self.slot_rect.y + self.slot_rect.height * 0.5);
        self.w.retarget(self.slot_rect.width);
        self.h.retarget(self.slot_rect.height);
        self.radius.retarget(self.origin_radius);
        self.elevation.retarget(0.0);
    }

    /// Advances the lift state by `dt_s` seconds (snapping immediately under `reduced_motion`)
    /// with zero heap allocations.
    #[must_use]
    pub fn tick(&mut self, dt_s: f32, reduced_motion: bool) -> LiftSnapshot {
        let spec = &self.config.spring;
        let settled = match self.phase {
            LiftPhase::Grounded | LiftPhase::HandedOff => true,
            LiftPhase::Tracking => {
                let s_w = self.w.step_or_snap(spec, dt_s, reduced_motion);
                let s_h = self.h.step_or_snap(spec, dt_s, reduced_motion);
                let s_r = self.radius.step_or_snap(spec, dt_s, reduced_motion);
                let s_e = self.elevation.step_or_snap(spec, dt_s, reduced_motion);
                s_w && s_h && s_r && s_e
            }
            LiftPhase::Lifting | LiftPhase::SettlingToOrigin | LiftPhase::SettlingToTarget => {
                let s_x = self.cx.step_or_snap(spec, dt_s, reduced_motion);
                let s_y = self.cy.step_or_snap(spec, dt_s, reduced_motion);
                let s_w = self.w.step_or_snap(spec, dt_s, reduced_motion);
                let s_h = self.h.step_or_snap(spec, dt_s, reduced_motion);
                let s_r = self.radius.step_or_snap(spec, dt_s, reduced_motion);
                let s_e = self.elevation.step_or_snap(spec, dt_s, reduced_motion);
                let all = s_x && s_y && s_w && s_h && s_r && s_e;
                if all {
                    match self.phase {
                        LiftPhase::SettlingToOrigin => self.phase = LiftPhase::Grounded,
                        LiftPhase::SettlingToTarget => self.phase = LiftPhase::HandedOff,
                        _ => {}
                    }
                }
                all
            }
        };
        self.snapshot(settled)
    }

    /// Returns the current [`LiftSnapshot`] without advancing time.
    #[must_use]
    pub fn snapshot(&self, settled: bool) -> LiftSnapshot {
        let rw = self.w.value.max(1.0);
        let rh = self.h.value.max(1.0);
        let mut rect = ScreenRect::new(self.cx.value - rw * 0.5, self.cy.value - rh * 0.5, rw, rh);
        // Clamp in-surface drag/return to `work_area`, but allow cross-surface handoffs
        // (`SettlingToTarget` / `HandedOff`) to cross virtual-desktop monitor boundaries freely.
        if !matches!(self.phase, LiftPhase::SettlingToTarget | LiftPhase::HandedOff)
            && let Some(work) = self.config.work_area
        {
            let work_w = sanitize_rect(work);
            let snapped = snap_rect_to_scale(
                WindowRect::new(rect.x, rect.y, rect.width, rect.height),
                WindowRect::new(work_w.x, work_w.y, work_w.width, work_w.height),
                self.config.scale_factor,
            );
            rect = ScreenRect::new(snapped.x, snapped.y, snapped.width, snapped.height);
        }
        let portal_active = !matches!(self.phase, LiftPhase::Grounded);
        let preserves_layout_slot = matches!(
            self.phase,
            LiftPhase::Lifting
                | LiftPhase::Tracking
                | LiftPhase::SettlingToOrigin
                | LiftPhase::SettlingToTarget
        );
        LiftSnapshot {
            current_rect: rect,
            slot_rect: self.slot_rect,
            corner_radius: self.radius.value.max(0.0),
            elevation: self.elevation.value.clamp(0.0, 1.0),
            portal_active,
            preserves_layout_slot,
            phase: self.phase,
            settled,
        }
    }
}
