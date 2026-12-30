//! Zero-allocation reactive controller ([`MarqueeController`]) for measured dual-track
//! continuous horizontal marquee strips with resize-safe modulo wrapping, RTL/reverse polarity,
//! independent hover/focus/manual pause states, and `prefers-reduced-motion` safety.

use nativeview_reactive::{LocalSignal, untrack};

/// Default marquee travel speed in logical pixels per second.
pub const DEFAULT_MARQUEE_SPEED_PX_PER_SEC: f32 = 48.0;

/// Reactive `Copy` controller driving horizontal marquee scroll phase, live measured track width,
/// and independent hover/focus/manual pause states with zero steady-state heap allocations.
#[derive(Clone, Copy)]
pub struct MarqueeController {
    offset_px: LocalSignal<f32>,
    hover_paused: LocalSignal<bool>,
    focus_paused: LocalSignal<bool>,
    manual_paused: LocalSignal<bool>,
    measured_width_px: LocalSignal<f32>,
    speed_px_per_sec: f32,
}

impl MarqueeController {
    /// Creates a new marquee controller with positive speed in logical pixels per second
    /// (falling back to [`DEFAULT_MARQUEE_SPEED_PX_PER_SEC`] when non-finite or `<= 0.0`).
    #[must_use]
    pub fn new(speed_px_per_sec: f32) -> Self {
        Self {
            offset_px: LocalSignal::new(0.0),
            hover_paused: LocalSignal::new(false),
            focus_paused: LocalSignal::new(false),
            manual_paused: LocalSignal::new(false),
            measured_width_px: LocalSignal::new(0.0),
            speed_px_per_sec: if speed_px_per_sec.is_finite() && speed_px_per_sec > 0.0 {
                speed_px_per_sec
            } else {
                DEFAULT_MARQUEE_SPEED_PX_PER_SEC
            },
        }
    }

    /// Configured travel speed in logical pixels per second.
    #[inline]
    #[must_use]
    pub const fn speed_px_per_sec(&self) -> f32 {
        self.speed_px_per_sec
    }

    /// Updates the measured single-track stride (`content + seam gap`) in logical pixels.
    ///
    /// Wraps any existing offset modulo the new width so dynamic content or viewport resizes
    /// never cause a sudden seam jump, and sanitizes any non-finite stored offset back to `0.0`.
    pub fn set_measured_width(&self, width_px: f32) {
        if !width_px.is_finite() || width_px <= 1.0 {
            return;
        }
        let prev = self
            .measured_width_px
            .try_with_untracked(|w| *w)
            .unwrap_or(0.0);
        if prev.is_finite() && (prev - width_px).abs() <= 0.25 {
            return;
        }
        let _ = self.measured_width_px.try_set(width_px);
        if let Ok(cur) = self.offset_px.try_with_untracked(|v| *v) {
            if !cur.is_finite() {
                let _ = self.offset_px.try_set(0.0);
            } else if cur >= width_px || cur < 0.0 {
                let _ = self.offset_px.try_set(cur.rem_euclid(width_px));
            }
        }
    }

    /// Returns the last measured track stride in logical pixels (`0.0` before first layout or if
    /// disposed).
    #[inline]
    #[must_use]
    pub fn measured_width_px(&self) -> f32 {
        let v = self.measured_width_px.try_with(|v| *v).unwrap_or(0.0);
        if v.is_finite() && v > 0.0 { v } else { 0.0 }
    }

    /// Advances the horizontal track offset by `dt_s` seconds unless paused, unmeasured, or
    /// reduced-motion.
    ///
    /// Resets `offset_px` back to `0.0` whenever `reduced_motion` is active. Uses untracked reads
    /// so caller-driven effects subscribing to an external tick signal do not subscribe to
    /// `offset_px` / pause signals / `measured_width_px` and re-trigger on write.
    pub fn advance(&self, dt_s: f32, reduced_motion: bool) {
        if reduced_motion {
            if self
                .offset_px
                .try_with_untracked(|v| *v != 0.0 || !v.is_finite())
                .unwrap_or(false)
            {
                let _ = self.offset_px.try_set(0.0);
            }
            return;
        }
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        let paused = self.hover_paused.try_with_untracked(|p| *p).unwrap_or(true)
            || self.focus_paused.try_with_untracked(|p| *p).unwrap_or(true)
            || self
                .manual_paused
                .try_with_untracked(|p| *p)
                .unwrap_or(true);
        if paused {
            return;
        }
        let span = self
            .measured_width_px
            .try_with_untracked(|w| *w)
            .unwrap_or(0.0);
        if !span.is_finite() || span <= 1.0 {
            return;
        }
        let Ok(cur) = self.offset_px.try_with_untracked(|v| *v) else {
            return;
        };
        let safe_cur = if cur.is_finite() { cur } else { 0.0 };
        let raw = safe_cur + self.speed_px_per_sec * dt_s;
        let next = if raw.is_finite() {
            raw.rem_euclid(span)
        } else {
            0.0
        };
        let _ = self.offset_px.try_set(next);
    }

    /// Computes the pixel-seamless `translateX` for the dual-track strip across LTR/RTL and
    /// forward/reverse directions, returning `0.0` under `reduced_motion` (and parking reverse
    /// mode at `0.0` until the primary track has measured so the strip never snaps on first
    /// layout).
    #[must_use]
    pub fn translate_x(&self, is_rtl: bool, reverse: bool, reduced_motion: bool) -> f32 {
        if reduced_motion {
            return 0.0;
        }
        let span = self.measured_width_px();
        let raw = self.offset_px();
        let offset = if span > 1.0 {
            raw.rem_euclid(span)
        } else {
            0.0
        };
        match (is_rtl, reverse) {
            (false, false) => -offset,
            (false, true) => {
                if span > 1.0 {
                    offset - span
                } else {
                    0.0
                }
            }
            (true, false) => offset,
            (true, true) => {
                if span > 1.0 {
                    span - offset
                } else {
                    0.0
                }
            }
        }
    }

    /// Returns `true` while the controller's reactive signals remain alive.
    #[inline]
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.offset_px.try_with_untracked(|_| ()).is_ok()
    }

    /// Updates pointer-hover pause independently of focus and manual pause.
    #[inline]
    pub fn set_hover_paused(&self, paused: bool) {
        if untrack(|| self.hover_paused.try_with_untracked(|p| *p).ok()) != Some(paused) {
            let _ = self.hover_paused.try_set(paused);
        }
    }

    /// Updates keyboard-focus pause independently of hover and manual pause.
    #[inline]
    pub fn set_focus_paused(&self, paused: bool) {
        if untrack(|| self.focus_paused.try_with_untracked(|p| *p).ok()) != Some(paused) {
            let _ = self.focus_paused.try_set(paused);
        }
    }

    /// Updates programmatic manual pause independently of hover and focus pause.
    #[inline]
    pub fn set_paused(&self, paused: bool) {
        if untrack(|| self.manual_paused.try_with_untracked(|p| *p).ok()) != Some(paused) {
            let _ = self.manual_paused.try_set(paused);
        }
    }

    /// Returns `true` while marquee motion is paused for any reason (hover, focus, or manual,
    /// or `true` when disposed).
    #[inline]
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.hover_paused.try_with(|v| *v).unwrap_or(true)
            || self.focus_paused.try_with(|v| *v).unwrap_or(true)
            || self.manual_paused.try_with(|v| *v).unwrap_or(true)
    }

    /// Returns the current horizontal translation offset in logical pixels (`0.0` if disposed or
    /// non-finite).
    #[inline]
    #[must_use]
    pub fn offset_px(&self) -> f32 {
        let v = self.offset_px.try_with(|v| *v).unwrap_or(0.0);
        if v.is_finite() { v } else { 0.0 }
    }

    /// Resets the track offset back to `0.0`.
    #[inline]
    pub fn reset(&self) {
        let _ = self.offset_px.try_set(0.0);
    }
}

/// Creates a scoped [`MarqueeController`] in the current reactive scope.
#[inline]
#[must_use]
pub fn use_marquee(speed_px_per_sec: f32) -> MarqueeController {
    MarqueeController::new(speed_px_per_sec)
}
