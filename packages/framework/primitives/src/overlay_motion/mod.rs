//! Origin-aware, interruptible, frequency-gated enter/exit motion primitive for floating overlays
//! (`Popover`, `DropdownMenu`, `Tooltip`, `HoverCard`, `ContextMenu`).
//!
//! Composes a single zero-allocation [`OverlayMotionState`] state machine with:
//! - Placement- and RTL-aware `transform-origin` anchored toward the trigger (`overlay_transform_origin`).
//! - Subtle directional offset + scale + opacity fade (`0.96 -> 1.0`, `4 px -> 0 px`).
//! - Optional size- and distance-aware adaptive durations (`AdaptiveDurationSpec::overlay_durations`)
//!   and visit-count motion decay (`VisitDecay` / `VisitDecayContext`).
//! - Full mid-flight interruption & reversal (C0-continuous across reversals, never snapping).
//! - Warm-group & high-frequency burst shortening/skipping so rapid pointer sweeps stay crisp.
//! - Automatic `ReducedMotion` compliance (suppresses scale and spatial offset; instant transitions).
//! - Shared reactive [`OverlayPlacementContext`] so directional arrows inherit resolved placement.

mod adaptive;
#[cfg(test)]
mod adaptive_tests;
#[cfg(test)]
mod edge_case_tests;
mod frame;
mod hook;
#[cfg(test)]
mod tests;

pub use adaptive::{
    AdaptiveDurationSpec, MemoryVisitStore, MotionPreference, OverlayDurations, OverlayGeometry,
    VisitCounterStore, VisitDecay, VisitDecayContext, VisitDecayPolicy, VisitDecaySpec,
    provide_overlay_motion_adaptive, provide_overlay_motion_fixed, provide_visit_decay,
    resolve_overlay_durations, resolve_visit_surface, use_overlay_motion_adaptive, use_visit_decay,
};
pub use frame::{
    AdaptiveDurationMode, OverlayMotionConfig, OverlayMotionFrame, OverlayMotionPhase,
    overlay_entry_offset, overlay_transform_origin, resolve_physical_placement,
};
pub use hook::{
    OverlayMotionHandle, OverlayMotionOptions, OverlayPlacementContext, provide_overlay_placement,
    use_overlay_motion, use_overlay_motion_with, use_overlay_motion_with_morph,
    use_overlay_placement,
};

use adaptive::{burst_scaled_duration, resolve_morph_duration, resolve_resume_morph_duration};

#[derive(Debug, Clone, Copy, PartialEq)]
enum OffsetBlend {
    None,
    /// Interrupted morph fading out toward the exit offset.
    Exiting {
        x: f32,
        y: f32,
    },
    /// Reversing a morph-exit back to open: decays smoothly from `(x, y)` to `(0, 0)` as `rem`
    /// shrinks from `denom` to `0.0` (zero snap on settle).
    Reopening {
        x: f32,
        y: f32,
        denom: f32,
    },
}

/// Zero-allocation, interruptible, frequency-gated overlay enter/exit state machine (with
/// optional warm-group FLIP morph glide).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayMotionState {
    config: OverlayMotionConfig,
    progress: f32,
    target: f32,
    duration_ms: f32,
    resolved_enter_ms: f32,
    resolved_exit_ms: f32,
    last_size: (f32, f32),
    phase: OverlayMotionPhase,
    reduced_motion: bool,
    last_toggle_ms: Option<f64>,
    burst_count: u8,
    morph_from: (f32, f32),
    morph_active: bool,
    offset_blend: OffsetBlend,
    exit_elapsed: bool,
}

impl OverlayMotionState {
    /// Creates a new state settled at `initially_open`.
    #[inline]
    pub const fn new(initially_open: bool, config: OverlayMotionConfig) -> Self {
        let p = if initially_open { 1.0 } else { 0.0 };
        Self {
            config,
            progress: p,
            target: p,
            duration_ms: 0.0,
            resolved_enter_ms: config.enter_ms,
            resolved_exit_ms: config.exit_ms,
            last_size: (0.0, 0.0),
            phase: if initially_open {
                OverlayMotionPhase::Open
            } else {
                OverlayMotionPhase::Closed
            },
            reduced_motion: false,
            last_toggle_ms: None,
            burst_count: 0,
            morph_from: (0.0, 0.0),
            morph_active: false,
            offset_blend: OffsetBlend::None,
            exit_elapsed: false,
        }
    }

    /// Updates motion configuration for subsequent transitions.
    #[inline]
    pub fn set_config(&mut self, config: OverlayMotionConfig) {
        self.config = config;
    }

    /// Returns the active [`OverlayMotionConfig`].
    #[inline]
    pub const fn config(&self) -> OverlayMotionConfig {
        self.config
    }

    /// Active transition duration in milliseconds after burst scaling (`0.0` when snapped).
    #[inline]
    pub const fn duration_ms(&self) -> f32 {
        self.duration_ms
    }

    /// Most recently resolved pre-burst `(enter_ms, exit_ms)` pair in milliseconds.
    #[inline]
    pub const fn resolved_durations(&self) -> (f32, f32) {
        (self.resolved_enter_ms, self.resolved_exit_ms)
    }

    /// Updates reduced-motion preference; settles any in-flight motion immediately when enabled
    /// and restores baseline resolved durations when disabled.
    #[inline]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        let was_reduced = self.reduced_motion;
        self.reduced_motion = reduced;
        if reduced {
            self.resolved_enter_ms = 0.0;
            self.resolved_exit_ms = 0.0;
            if matches!(
                self.phase,
                OverlayMotionPhase::Entering | OverlayMotionPhase::Exiting
            ) {
                let settled = if self.target >= 0.5 {
                    OverlayMotionPhase::Open
                } else {
                    OverlayMotionPhase::Closed
                };
                self.snap_to(self.target, settled, 0.0);
            } else {
                self.duration_ms = 0.0;
            }
        } else if was_reduced {
            let geom = OverlayGeometry::from_size(self.last_size.0, self.last_size.1);
            let (enter_ms, exit_ms) =
                resolve_overlay_durations(&self.config, geom, None, None, false);
            self.resolved_enter_ms = enter_ms;
            self.resolved_exit_ms = exit_ms;
        }
    }

    /// Returns `true` when reduced motion is active.
    #[inline]
    pub const fn is_reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Current lifecycle phase.
    #[inline]
    pub const fn phase(&self) -> OverlayMotionPhase {
        self.phase
    }

    /// Current linear progress in `0.0..=1.0`.
    #[inline]
    pub const fn progress(&self) -> f32 {
        self.progress
    }

    /// Current rapid-toggle burst counter (for diagnostics & frequency-gating tests).
    #[inline]
    pub const fn burst_count(&self) -> u8 {
        self.burst_count
    }

    /// `true` while open, entering, or exiting (overlay should stay mounted in the tree).
    #[inline]
    pub const fn is_mounted(&self) -> bool {
        !matches!(self.phase, OverlayMotionPhase::Closed)
    }

    /// Retargets open/close state at `now_ms`.
    ///
    /// Mid-flight reversals invert the easing curves so opacity, scale, and translation remain
    /// C0-continuous across reversals (`Entering <-> Exiting`). Fresh warm-group handoffs
    /// (`instant == true` from `Closed`), reduced motion, non-animated hosts, and sustained
    /// rapid-toggle bursts (`burst_count >= 4`) skip motion cleanly.
    pub fn set_open(&mut self, open: bool, instant: bool, animate: bool, now_ms: f64) -> bool {
        self.set_open_with_morph(open, instant, None, animate, now_ms)
    }

    /// Like [`Self::set_open`], with an optional warm-group `morph_delta` `(dx, dy)` for smooth
    /// shared-geometry glide when handing off between sibling triggers (`instant == true`).
    pub fn set_open_with_morph(
        &mut self,
        open: bool,
        instant: bool,
        morph_delta: Option<(f32, f32)>,
        animate: bool,
        now_ms: f64,
    ) -> bool {
        self.set_open_with_timing(
            open,
            instant,
            morph_delta,
            OverlayGeometry::ZERO,
            None,
            None,
            animate,
            now_ms,
        )
    }

    /// Retargets open/close state with full adaptive geometry, optional [`VisitDecay`], and
    /// optional ambient [`AdaptiveDurationSpec`] override (per-config `config.adaptive` takes
    /// precedence over `adaptive_override`). Strictly zero-allocation.
    #[allow(clippy::too_many_arguments)]
    pub fn set_open_with_timing(
        &mut self,
        open: bool,
        instant: bool,
        morph_delta: Option<(f32, f32)>,
        geometry: OverlayGeometry,
        visit: Option<VisitDecay>,
        adaptive_override: Option<AdaptiveDurationSpec>,
        animate: bool,
        now_ms: f64,
    ) -> bool {
        let effective_geometry = if geometry.has_size() {
            self.last_size = (geometry.width, geometry.height);
            geometry
        } else if self.last_size.0 > 0.0 && self.last_size.1 > 0.0 {
            OverlayGeometry {
                width: self.last_size.0,
                height: self.last_size.1,
                travel: geometry.travel,
            }
        } else {
            geometry
        };
        let effective_config = match self.config.adaptive {
            AdaptiveDurationMode::Spec(_) | AdaptiveDurationMode::Fixed => self.config,
            AdaptiveDurationMode::Inherit => match adaptive_override {
                Some(spec) => self.config.with_adaptive(spec),
                None => self.config,
            },
        };
        let next_target = if open { 1.0 } else { 0.0 };
        let (in_place_enter_ms, exit_ms) = resolve_overlay_durations(
            &effective_config,
            effective_geometry,
            None,
            visit,
            self.reduced_motion,
        );
        if (self.target - next_target).abs() < 1e-4
            && ((open && self.phase == OverlayMotionPhase::Open)
                || (!open && self.phase == OverlayMotionPhase::Closed))
        {
            self.resolved_enter_ms = in_place_enter_ms;
            self.resolved_exit_ms = exit_ms;
            return false;
        }

        // Same-direction in-flight call (e.g. reactive `motion_config` or trait update while
        // already `Entering` / `Exiting`): snap only on hard skip conditions; otherwise preserve
        // `burst_count`, `progress`, `morph_active`, `offset_blend`, and `exit_elapsed`.
        if (self.target - next_target).abs() < 1e-4
            && ((open && self.phase == OverlayMotionPhase::Entering)
                || (!open && self.phase == OverlayMotionPhase::Exiting))
        {
            let enter_ms = if open && self.morph_active {
                resolve_overlay_durations(
                    &effective_config,
                    effective_geometry,
                    Some(self.morph_from),
                    visit,
                    self.reduced_motion,
                )
                .0
            } else {
                in_place_enter_ms
            };
            self.resolved_enter_ms = enter_ms;
            self.resolved_exit_ms = exit_ms;
            let target_base_ms = if open { enter_ms } else { exit_ms };
            if !animate || self.reduced_motion || target_base_ms <= 0.0 {
                let phase = if open {
                    OverlayMotionPhase::Open
                } else {
                    OverlayMotionPhase::Closed
                };
                self.snap_to(next_target, phase, 0.0);
                return false;
            }
            return true;
        }

        let within_burst = self.last_toggle_ms.is_some_and(|prev| {
            let dt = now_ms - prev;
            dt.is_finite() && dt >= 0.0 && dt <= effective_config.rapid_window_ms
        });
        self.burst_count = if within_burst {
            self.burst_count.saturating_add(1)
        } else {
            0
        };
        if now_ms.is_finite() {
            self.last_toggle_ms = Some(now_ms);
        }
        self.target = next_target;

        // Preserve C0 visual continuity when reversing mid-flight BEFORE applying fresh-open
        // `instant = true` snap (so warm re-entry during an in-flight exit reverses smoothly).
        let p = self.progress.clamp(0.0, 1.0);
        let interrupted_morph_offset = if self.morph_active {
            let inv = 1.0 - p;
            let rem = inv * inv * inv;
            Some((self.morph_from.0 * rem, self.morph_from.1 * rem))
        } else {
            None
        };
        let in_flight_reversal = (open && self.phase == OverlayMotionPhase::Exiting)
            || (!open && self.phase == OverlayMotionPhase::Entering);

        // Only apply `morph_delta` to `resolved_enter_ms` when actually executing a fresh morph
        // glide (`>= 1 px` finite vector from settled `Closed`); `resolved_exit_ms` is always
        // strictly in-place.
        let fresh_morph = if open && !in_flight_reversal && instant {
            morph_delta
                .or(interrupted_morph_offset)
                .filter(|&(dx, dy)| dx.is_finite() && dy.is_finite() && (dx.abs() + dy.abs()) >= 1.0)
        } else {
            None
        };
        if let Some((dx, dy)) = fresh_morph {
            let morph_enter_ms = resolve_overlay_durations(
                &effective_config,
                effective_geometry,
                Some((dx, dy)),
                visit,
                self.reduced_motion,
            )
            .0;
            self.resolved_enter_ms = morph_enter_ms;
            self.resolved_exit_ms = exit_ms;
            if !animate || self.reduced_motion || self.burst_count >= 4 || morph_enter_ms <= 0.0 {
                self.snap_to(1.0, OverlayMotionPhase::Open, 0.0);
                return false;
            }
            let morph_ms = resolve_morph_duration(
                &effective_config,
                effective_geometry,
                (dx, dy),
                visit,
                self.reduced_motion,
                self.burst_count,
            );
            if morph_ms <= 0.0 {
                self.snap_to(1.0, OverlayMotionPhase::Open, 0.0);
                return false;
            }
            self.morph_active = true;
            self.morph_from = (dx, dy);
            self.offset_blend = OffsetBlend::None;
            self.exit_elapsed = false;
            self.progress = 0.0;
            self.duration_ms = morph_ms.max(1.0);
            self.phase = OverlayMotionPhase::Entering;
            return true;
        }

        self.resolved_enter_ms = in_place_enter_ms;
        self.resolved_exit_ms = exit_ms;
        let target_base_ms = if open { in_place_enter_ms } else { exit_ms };

        // Hard skip conditions (reduced motion, non-animated host, visit 0 ms cutoff, or burst >= 4).
        if !animate || self.reduced_motion || self.burst_count >= 4 || target_base_ms <= 0.0 {
            let phase = if open {
                OverlayMotionPhase::Open
            } else {
                OverlayMotionPhase::Closed
            };
            self.snap_to(next_target, phase, 0.0);
            return false;
        }

        if open && instant && !in_flight_reversal && interrupted_morph_offset.is_none() {
            self.snap_to(1.0, OverlayMotionPhase::Open, 0.0);
            return false;
        }

        if let Some((cur_tx, cur_ty)) = interrupted_morph_offset {
            self.morph_active = false;
            self.morph_from = (0.0, 0.0);
            self.offset_blend = if !open {
                OffsetBlend::Exiting {
                    x: cur_tx,
                    y: cur_ty,
                }
            } else {
                OffsetBlend::None
            };
            self.progress = 1.0;
        } else if !open && self.phase == OverlayMotionPhase::Entering {
            let inv = 1.0 - p;
            let eased_enter = (1.0 - inv * inv * inv).clamp(0.0, 1.0);
            self.progress = eased_enter.sqrt();
            self.offset_blend = match self.offset_blend {
                OffsetBlend::Reopening { x, y, denom } if eased_enter > 1e-3 => {
                    let frac = ((1.0 - eased_enter) / denom).clamp(0.0, 1.0);
                    OffsetBlend::Exiting {
                        x: (x * frac) / eased_enter,
                        y: (y * frac) / eased_enter,
                    }
                }
                _ => OffsetBlend::None,
            };
        } else if open && self.phase == OverlayMotionPhase::Exiting {
            let eased_exit = (p * p).clamp(0.0, 1.0);
            if let OffsetBlend::Exiting { x: ox0, y: oy0 } = self.offset_blend {
                if !self.exit_elapsed && p >= 1.0 - 1e-6 {
                    // Exact zero exit elapsed at `(opacity=1, scale=1, offset=(ox0, oy0))`:
                    // glide smoothly `(ox0, oy0) -> (0, 0)` with zero visual snap.
                    if matches!(effective_config.adaptive, AdaptiveDurationMode::Spec(_)) {
                        self.resolved_enter_ms = resolve_overlay_durations(
                            &effective_config,
                            effective_geometry,
                            Some((ox0, oy0)),
                            visit,
                            self.reduced_motion,
                        )
                        .0;
                    }
                    let resume_ms = resolve_resume_morph_duration(
                        &effective_config,
                        effective_geometry,
                        (ox0, oy0),
                        visit,
                        self.reduced_motion,
                        self.burst_count,
                    );
                    if resume_ms <= 0.0 {
                        self.snap_to(1.0, OverlayMotionPhase::Open, 0.0);
                        return false;
                    }
                    self.morph_active = true;
                    self.morph_from = (ox0, oy0);
                    self.offset_blend = OffsetBlend::None;
                    self.progress = 0.0;
                    self.duration_ms = resume_ms.max(1.0);
                    self.phase = OverlayMotionPhase::Entering;
                    return true;
                }
                self.offset_blend = OffsetBlend::Reopening {
                    x: ox0 * eased_exit,
                    y: oy0 * eased_exit,
                    denom: (1.0 - eased_exit).max(1e-6),
                };
            }
            self.progress = 1.0 - (1.0 - eased_exit).cbrt();
        } else {
            self.offset_blend = OffsetBlend::None;
        }
        self.exit_elapsed = false;

        self.duration_ms = burst_scaled_duration(target_base_ms.max(1.0), self.burst_count);
        self.phase = if open {
            OverlayMotionPhase::Entering
        } else {
            OverlayMotionPhase::Exiting
        };
        true
    }

    #[inline]
    fn snap_to(&mut self, progress: f32, phase: OverlayMotionPhase, duration_ms: f32) {
        self.morph_active = false;
        self.morph_from = (0.0, 0.0);
        self.offset_blend = OffsetBlend::None;
        self.exit_elapsed = false;
        self.progress = progress;
        self.duration_ms = duration_ms;
        self.phase = phase;
    }

    /// Advances active motion by `dt_ms` milliseconds; returns `true` if more ticks are needed.
    pub fn step(&mut self, dt_ms: f32) -> bool {
        if !matches!(
            self.phase,
            OverlayMotionPhase::Entering | OverlayMotionPhase::Exiting
        ) {
            return false;
        }
        if self.reduced_motion || !dt_ms.is_finite() || dt_ms <= 0.0 {
            return matches!(
                self.phase,
                OverlayMotionPhase::Entering | OverlayMotionPhase::Exiting
            );
        }
        let step_frac = (dt_ms / self.duration_ms.max(1.0)).clamp(0.0, 1.0);
        if self.target >= 0.5 {
            self.progress = (self.progress + step_frac).min(1.0);
            if self.progress >= 0.999 {
                self.progress = 1.0;
                self.morph_active = false;
                self.morph_from = (0.0, 0.0);
                self.offset_blend = OffsetBlend::None;
                self.phase = OverlayMotionPhase::Open;
                return false;
            }
            true
        } else {
            self.exit_elapsed = true;
            self.progress = (self.progress - step_frac).max(0.0);
            if self.progress <= 0.001 {
                self.progress = 0.0;
                self.morph_active = false;
                self.morph_from = (0.0, 0.0);
                self.offset_blend = OffsetBlend::None;
                self.exit_elapsed = false;
                self.phase = OverlayMotionPhase::Closed;
                return false;
            }
            true
        }
    }
}
