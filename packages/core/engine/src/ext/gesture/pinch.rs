//! Zero-allocation multi-touch pinch / zoom / rotate recognizer ([`PinchTransformRecognizer`]).
//!
//! Tracks up to [`MAX_ACTIVE_POINTERS`] concurrent contacts in fixed stack storage (zero heap
//! allocations), computing focal centroid, cumulative and incremental scale, unwrapped continuous
//! rotation in radians, and focal translation delta. Adding or removing a 3rd+ finger re-anchors
//! the span/centroid/angle baselines smoothly without visual jumps.

use core::f32::consts::{PI, TAU};

use nativeview_tables::tables::TouchAction;

use crate::tracker::{PointerKey, MAX_ACTIVE_POINTERS};

/// Deadzone and span thresholds for [`PinchTransformRecognizer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinchConfig {
    /// Minimum mean radial span (dp) required before computing scale or rotation ratios
    /// (prevents division instability when fingers touch). Defaults to `8.0`.
    pub min_span_dp: f32,
    /// Relative scale change (`|span / start_span - 1.0|`) required to activate a pinch gesture.
    /// Defaults to `0.04` (4%).
    pub scale_slop: f32,
    /// Angular change (radians) around the centroid required to activate rotation.
    /// Defaults to `0.08` rad (~4.6°).
    pub rotation_slop_rad: f32,
    /// Two-finger centroid displacement (dp) required to activate two-finger pan.
    /// Defaults to `8.0`.
    pub pan_slop_dp: f32,
}

impl PinchConfig {
    /// Creates a [`PinchConfig`] with platform-neutral defaults.
    #[inline]
    pub const fn new() -> Self {
        Self {
            min_span_dp: 8.0,
            scale_slop: 0.04,
            rotation_slop_rad: 0.08,
            pan_slop_dp: 8.0,
        }
    }
}

impl Default for PinchConfig {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

/// Lifecycle phase of [`PinchTransformRecognizer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinchPhase {
    /// Fewer than two eligible contacts are down.
    #[default]
    Idle,
    /// Two or more contacts are down, waiting to cross a scale, rotation, or pan slop threshold.
    Armed,
    /// Gesture crossed slop and is actively emitting transform updates.
    Active,
    /// Gesture ended cleanly on pointer lift (transitioning back to `Idle`).
    Ended,
    /// Gesture was cancelled (e.g. pointer cancel or `TouchAction` disallowed).
    Cancelled,
}

/// Snapshot of cumulative and incremental multi-touch transform values (`Copy`, 0 allocs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinchSample {
    /// Current centroid `(x, y)` in logical pixels (dp).
    pub focal_point: [f32; 2],
    /// Centroid displacement `(dx, dy)` since the previous sample (zero on start / finger count change).
    pub translation_delta: [f32; 2],
    /// Cumulative scale factor since gesture activation (`1.0` initially, clamped `>= 1e-4`).
    pub scale: f32,
    /// Incremental scale multiplier since the previous sample (`1.0` on start / finger count change).
    pub scale_delta: f32,
    /// Cumulative unwrapped rotation angle in radians around the centroid (`0.0` initially).
    pub rotation_rad: f32,
    /// Incremental rotation delta in radians since the previous sample.
    pub rotation_delta_rad: f32,
    /// Current mean radial distance from the centroid in logical pixels (dp).
    pub span_dp: f32,
    /// Number of active touch contacts participating in the gesture.
    pub pointer_count: u8,
}

impl Default for PinchSample {
    #[inline]
    fn default() -> Self {
        Self {
            focal_point: [0.0, 0.0],
            translation_delta: [0.0, 0.0],
            scale: 1.0,
            scale_delta: 1.0,
            rotation_rad: 0.0,
            rotation_delta_rad: 0.0,
            span_dp: 0.0,
            pointer_count: 0,
        }
    }
}

/// Output of one [`PinchTransformRecognizer`] transition.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PinchUpdate {
    /// Resulting phase after processing the pointer sample.
    pub phase: PinchPhase,
    /// Latest transform sample (`Default` when `Idle`).
    pub sample: PinchSample,
}

#[derive(Debug, Clone, Copy, Default)]
struct PinchContact {
    key: PointerKey,
    pos: [f32; 2],
}

/// Fixed-capacity, zero-allocation multi-touch pinch / zoom / rotate recognizer.
#[derive(Debug, Clone, Copy)]
pub struct PinchTransformRecognizer {
    config: PinchConfig,
    contacts: [PinchContact; MAX_ACTIVE_POINTERS],
    len: u8,
    phase: PinchPhase,
    anchor_focal: [f32; 2],
    anchor_span: f32,
    anchor_angle: f32,
    prev_focal: [f32; 2],
    prev_span: f32,
    prev_angle: f32,
    scale: f32,
    rotation_rad: f32,
}

impl Default for PinchTransformRecognizer {
    #[inline]
    fn default() -> Self {
        Self::new(PinchConfig::new())
    }
}

impl PinchTransformRecognizer {
    /// Creates an idle [`PinchTransformRecognizer`] with `config`.
    #[inline]
    pub const fn new(config: PinchConfig) -> Self {
        Self {
            config,
            contacts: [PinchContact {
                key: PointerKey::MOUSE,
                pos: [0.0, 0.0],
            }; MAX_ACTIVE_POINTERS],
            len: 0,
            phase: PinchPhase::Idle,
            anchor_focal: [0.0, 0.0],
            anchor_span: 0.0,
            anchor_angle: 0.0,
            prev_focal: [0.0, 0.0],
            prev_span: 0.0,
            prev_angle: 0.0,
            scale: 1.0,
            rotation_rad: 0.0,
        }
    }

    /// Returns whether `touch_action` permits multi-touch pinch-zoom gestures.
    #[inline]
    pub const fn allows_touch_action(touch_action: TouchAction) -> bool {
        touch_action.contains(TouchAction::PINCH_ZOOM)
    }

    /// Returns the current [`PinchPhase`].
    #[inline]
    pub const fn phase(&self) -> PinchPhase {
        self.phase
    }

    /// Returns the number of currently tracked contacts.
    #[inline]
    pub const fn pointer_count(&self) -> u8 {
        self.len
    }

    /// Returns `true` while a multi-touch pinch/zoom/rotate gesture is active.
    #[inline]
    pub const fn is_active(&self) -> bool {
        matches!(self.phase, PinchPhase::Active)
    }

    /// Clears all contacts and resets recognizer state to [`PinchPhase::Idle`].
    #[inline]
    pub fn reset(&mut self) {
        self.len = 0;
        self.phase = PinchPhase::Idle;
        self.anchor_focal = [0.0, 0.0];
        self.anchor_span = 0.0;
        self.anchor_angle = 0.0;
        self.prev_focal = [0.0, 0.0];
        self.prev_span = 0.0;
        self.prev_angle = 0.0;
        self.scale = 1.0;
        self.rotation_rad = 0.0;
    }

    /// Keeps the tracked contacts but restarts recognition from them: `Armed` (re-anchored,
    /// cumulative scale and rotation reset) with `>= 2` contacts, else `Idle`.
    pub fn rearm(&mut self) {
        if self.len >= 2 {
            self.reanchor(false);
            self.phase = PinchPhase::Armed;
        } else {
            self.phase = PinchPhase::Idle;
            self.scale = 1.0;
            self.rotation_rad = 0.0;
        }
    }

    /// Records a contact down at `pos`. When `touch_action` disallows `PINCH_ZOOM`, cancels any
    /// armed/active gesture and ignores the contact.
    pub fn pointer_down(
        &mut self,
        key: PointerKey,
        pos: [f32; 2],
        touch_action: TouchAction,
    ) -> PinchUpdate {
        if !pos[0].is_finite() || !pos[1].is_finite() {
            return PinchUpdate {
                phase: self.phase,
                sample: self.current_sample([0.0, 0.0], 1.0, 0.0),
            };
        }
        if !Self::allows_touch_action(touch_action) {
            if self.phase != PinchPhase::Idle {
                self.reset();
                return PinchUpdate {
                    phase: PinchPhase::Cancelled,
                    sample: PinchSample::default(),
                };
            }
            return PinchUpdate::default();
        }

        self.upsert_contact(key, pos);
        if self.len < 2 {
            self.phase = PinchPhase::Idle;
            return PinchUpdate::default();
        }

        let was_active = self.phase == PinchPhase::Active;
        self.reanchor(was_active);
        if !was_active {
            self.phase = PinchPhase::Armed;
        }
        PinchUpdate {
            phase: self.phase,
            sample: self.current_sample([0.0, 0.0], 1.0, 0.0),
        }
    }

    /// Updates the position of `key` and returns the resulting [`PinchUpdate`].
    pub fn pointer_move(&mut self, key: PointerKey, pos: [f32; 2]) -> PinchUpdate {
        if !pos[0].is_finite() || !pos[1].is_finite() {
            return PinchUpdate {
                phase: self.phase,
                sample: self.current_sample([0.0, 0.0], 1.0, 0.0),
            };
        }
        let Some(idx) = self.index_of(key) else {
            return PinchUpdate {
                phase: self.phase,
                sample: self.current_sample([0.0, 0.0], 1.0, 0.0),
            };
        };
        self.contacts[idx].pos = pos;
        if self.len < 2 {
            return PinchUpdate::default();
        }

        let (focal, span, angle) = self.geometry();
        let min_span = self.config.min_span_dp.max(1e-3);

        if self.phase == PinchPhase::Armed {
            let scale_dev = if self.anchor_span >= min_span && span >= min_span {
                (span / self.anchor_span - 1.0).abs()
            } else {
                0.0
            };
            let rot_dev = if self.anchor_span >= min_span && span >= min_span {
                wrap_angle_delta(angle - self.anchor_angle).abs()
            } else {
                0.0
            };
            let pan_dx = focal[0] - self.anchor_focal[0];
            let pan_dy = focal[1] - self.anchor_focal[1];
            let pan_dev = (pan_dx * pan_dx + pan_dy * pan_dy).sqrt();

            if scale_dev < self.config.scale_slop.max(0.0)
                && rot_dev < self.config.rotation_slop_rad.max(0.0)
                && pan_dev < self.config.pan_slop_dp.max(0.0)
            {
                return PinchUpdate {
                    phase: PinchPhase::Armed,
                    sample: self.current_sample([0.0, 0.0], 1.0, 0.0),
                };
            }
            self.phase = PinchPhase::Active;
            self.prev_focal = self.anchor_focal;
            self.prev_span = self.anchor_span;
            self.prev_angle = self.anchor_angle;
        }

        let translation_delta = [focal[0] - self.prev_focal[0], focal[1] - self.prev_focal[1]];
        let scale_delta = if self.prev_span >= min_span && span >= min_span {
            (span / self.prev_span).max(1e-4)
        } else {
            1.0
        };
        let rotation_delta_rad = if self.prev_span >= min_span && span >= min_span {
            wrap_angle_delta(angle - self.prev_angle)
        } else {
            0.0
        };

        self.scale = (self.scale * scale_delta).max(1e-4);
        self.rotation_rad += rotation_delta_rad;
        self.prev_focal = focal;
        self.prev_span = span;
        self.prev_angle = angle;

        PinchUpdate {
            phase: PinchPhase::Active,
            sample: self.current_sample(translation_delta, scale_delta, rotation_delta_rad),
        }
    }

    /// Removes `key` on pointer lift; re-anchors smoothly when `>= 2` contacts remain, or ends the
    /// gesture when dropping below 2 contacts.
    pub fn pointer_up(&mut self, key: PointerKey) -> PinchUpdate {
        self.remove_contact_end(key, false)
    }

    /// Cancels `key` on pointer cancel; cancels an active gesture when dropping below 2 contacts.
    pub fn pointer_cancel(&mut self, key: PointerKey) -> PinchUpdate {
        self.remove_contact_end(key, true)
    }

    fn remove_contact_end(&mut self, key: PointerKey, cancelled: bool) -> PinchUpdate {
        let Some(idx) = self.index_of(key) else {
            return PinchUpdate {
                phase: self.phase,
                sample: self.current_sample([0.0, 0.0], 1.0, 0.0),
            };
        };
        let last = (self.len as usize) - 1;
        if idx < last {
            self.contacts.copy_within(idx + 1..=last, idx);
        }
        self.len = last as u8;

        if self.len >= 2 {
            let was_active = self.phase == PinchPhase::Active;
            self.reanchor(was_active);
            return PinchUpdate {
                phase: self.phase,
                sample: self.current_sample([0.0, 0.0], 1.0, 0.0),
            };
        }

        let final_sample = self.current_sample([0.0, 0.0], 1.0, 0.0);
        let was_active = self.phase == PinchPhase::Active;
        self.phase = PinchPhase::Idle;
        self.scale = 1.0;
        self.rotation_rad = 0.0;

        if was_active {
            PinchUpdate {
                phase: if cancelled {
                    PinchPhase::Cancelled
                } else {
                    PinchPhase::Ended
                },
                sample: final_sample,
            }
        } else {
            PinchUpdate::default()
        }
    }

    fn index_of(&self, key: PointerKey) -> Option<usize> {
        (0..self.len as usize).find(|&i| self.contacts[i].key == key)
    }

    fn upsert_contact(&mut self, key: PointerKey, pos: [f32; 2]) {
        if let Some(i) = self.index_of(key) {
            self.contacts[i].pos = pos;
            return;
        }
        let n = self.len as usize;
        if n < MAX_ACTIVE_POINTERS {
            self.contacts[n] = PinchContact { key, pos };
            self.len = (n + 1) as u8;
        }
    }

    fn reanchor(&mut self, preserve_cumulative: bool) {
        let (focal, span, angle) = self.geometry();
        self.anchor_focal = focal;
        self.anchor_span = span;
        self.anchor_angle = angle;
        self.prev_focal = focal;
        self.prev_span = span;
        self.prev_angle = angle;
        if !preserve_cumulative {
            self.scale = 1.0;
            self.rotation_rad = 0.0;
        }
    }

    /// Computes `(centroid, mean_radial_span, primary_pair_angle_rad)` over the active contacts.
    fn geometry(&self) -> ([f32; 2], f32, f32) {
        let n = self.len as usize;
        debug_assert!(n >= 2);
        let inv_n = 1.0 / (n as f32);
        let mut sx = 0.0f32;
        let mut sy = 0.0f32;
        for c in &self.contacts[..n] {
            sx += c.pos[0];
            sy += c.pos[1];
        }
        let focal = [sx * inv_n, sy * inv_n];

        let mut span_sum = 0.0f32;
        for c in &self.contacts[..n] {
            let dx = c.pos[0] - focal[0];
            let dy = c.pos[1] - focal[1];
            span_sum += (dx * dx + dy * dy).sqrt();
        }
        let span = 2.0 * span_sum * inv_n;

        let dx01 = self.contacts[1].pos[0] - self.contacts[0].pos[0];
        let dy01 = self.contacts[1].pos[1] - self.contacts[0].pos[1];
        let angle = dy01.atan2(dx01);
        (focal, span, angle)
    }

    fn current_sample(
        &self,
        translation_delta: [f32; 2],
        scale_delta: f32,
        rotation_delta_rad: f32,
    ) -> PinchSample {
        if self.len < 2 {
            return PinchSample {
                pointer_count: self.len,
                ..PinchSample::default()
            };
        }
        let (focal, span, _) = self.geometry();
        PinchSample {
            focal_point: focal,
            translation_delta,
            scale: self.scale,
            scale_delta,
            rotation_rad: self.rotation_rad,
            rotation_delta_rad,
            span_dp: span,
            pointer_count: self.len,
        }
    }
}

/// Normalizes an angular delta into `(-PI, PI]` so continuous rotations never jump by `2*PI`.
#[inline]
fn wrap_angle_delta(mut delta: f32) -> f32 {
    while delta > PI {
        delta -= TAU;
    }
    while delta <= -PI {
        delta += TAU;
    }
    delta
}
