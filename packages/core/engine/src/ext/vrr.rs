//! Zero-allocation VRR pacing & touch-input prediction controller ([`VrrVsyncController`])
//! bridging [`nativeview_physics::VrrFramePacer`] and [`nativeview_physics::TouchInputPredictor`]
//! onto any [`VsyncPacer`] (`CADisplayLink`, `DwmFlush`, Wayland, Android VRR, `ManualVsyncPacer`).

use nativeview_physics::{
    PredictedTouchSample, TouchInputPredictor, TouchInputPredictorConfig, VrrFramePacer,
    VrrFramePacerConfig, VrrFrameRateRange, VrrTier,
};

use super::frame::TickDemand;
use super::vsync::{FrameRateHint, VsyncPacer};

/// Zero-allocation controller coordinating [`VrrFramePacer`], [`TouchInputPredictor`], and any
/// [`VsyncPacer`] with instant ramp-up on gesture/high velocity, hysteresis-damped step-down
/// (`120 Hz -> 60 Hz -> 30 Hz`), and strict 0% idle CPU when quiescent or paused.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrrVsyncController {
    pacer: VrrFramePacer,
    touch: TouchInputPredictor,
    last_range: VrrFrameRateRange,
}

impl Default for VrrVsyncController {
    #[inline]
    fn default() -> Self {
        Self::new(
            VrrFramePacerConfig::PROMOTION_120HZ,
            TouchInputPredictorConfig::TOUCH_120HZ,
        )
    }
}

impl VrrVsyncController {
    /// Creates a new [`VrrVsyncController`] with explicit VRR and touch-prediction tuning.
    #[inline]
    pub const fn new(
        pacer_config: VrrFramePacerConfig,
        touch_config: TouchInputPredictorConfig,
    ) -> Self {
        Self {
            pacer: VrrFramePacer::new(pacer_config),
            touch: TouchInputPredictor::new(touch_config),
            last_range: VrrFrameRateRange {
                min_hz: 30.0,
                preferred_hz: 60.0,
                max_hz: 60.0,
            },
        }
    }

    /// Updates panel min/max refresh bounds (e.g. when a window moves between 60 Hz and 120 Hz
    /// monitors).
    #[inline]
    pub fn set_display_hz_bounds(&mut self, min_hz: f32, max_hz: f32) {
        self.pacer.set_display_hz_bounds(min_hz, max_hz);
    }

    /// Returns the most recently computed [`VrrTier`].
    #[inline]
    pub const fn current_tier(&self) -> VrrTier {
        self.pacer.current_tier()
    }

    /// Returns the most recently computed [`VrrFrameRateRange`].
    #[inline]
    pub const fn last_range(&self) -> VrrFrameRateRange {
        self.last_range
    }

    /// Feeds one measured pointer/touch sample into the embedded [`TouchInputPredictor`].
    #[inline]
    pub fn on_touch_sample(&mut self, timestamp_us: u64, x: f32, y: f32) -> bool {
        self.touch.push(timestamp_us, x, y)
    }

    /// Clears touch velocity history (call on `PointerUp` / `PointerCancel` / `PointerDown`).
    #[inline]
    pub fn end_touch(&mut self) {
        self.touch.reset();
    }

    /// Predicts `lead_frames` display frames ahead at the active VRR target refresh rate.
    #[inline]
    pub fn predict_touch(&self, lead_frames: f32) -> Option<PredictedTouchSample> {
        let hz = if self.last_range.preferred_hz > 0.0 {
            self.last_range.preferred_hz
        } else {
            60.0
        };
        self.touch.predict_for_refresh_hz(hz, lead_frames)
    }

    /// Advances VRR tier selection and drives `pacer`'s active state and [`FrameRateHint`].
    ///
    /// - When `paused` is `true`, or `demand` normalizes to [`TickDemand::Idle`] with
    ///   `!active_gesture`, pauses `pacer` (`set_active(false)`) and emits [`FrameRateHint::Idle`]
    ///   for strict 0% idle CPU.
    /// - Otherwise evaluates [`VrrFramePacer::update`], applies the corresponding
    ///   [`FrameRateHint`], and activates continuous vsync pacing for [`TickDemand::NextFrame`]
    ///   or active user gestures.
    pub fn sync_pacer<P: VsyncPacer + ?Sized>(
        &mut self,
        pacer: &mut P,
        demand: TickDemand,
        paused: bool,
        active_gesture: bool,
        motion_speed_dp_per_s: f32,
        now_us: u64,
    ) -> (FrameRateHint, VrrFrameRateRange) {
        let norm = demand.normalize();
        if paused || (norm == TickDemand::Idle && !active_gesture) {
            pacer.set_active(false);
            pacer.set_frame_rate_hint(FrameRateHint::Idle);
            let idle = VrrFrameRateRange {
                min_hz: 0.0,
                preferred_hz: 0.0,
                max_hz: 0.0,
            };
            self.last_range = idle;
            return (FrameRateHint::Idle, idle);
        }

        let active_animation = norm == TickDemand::NextFrame;
        let range = self
            .pacer
            .update(now_us, motion_speed_dp_per_s, active_gesture, active_animation);
        self.last_range = range;
        let hint = FrameRateHint::from_vrr_tier(self.pacer.current_tier());
        pacer.set_frame_rate_hint(hint);
        pacer.set_active(active_animation || active_gesture);
        (hint, range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::vsync::ManualVsyncPacer;

    #[test]
    fn vrr_controller_ramps_120hz_steps_down_with_hysteresis_and_predicts_touch() {
        let (mut pacer, handle) = ManualVsyncPacer::new();
        let mut ctrl = VrrVsyncController::default();

        // Active gesture -> immediate 120 Hz boost + active pacer.
        let (hint, range) = ctrl.sync_pacer(&mut pacer, TickDemand::NextFrame, false, true, 600.0, 10_000);
        assert_eq!(hint, FrameRateHint::High);
        assert_eq!(handle.frame_rate_hint(), FrameRateHint::High);
        assert!(handle.is_active());
        assert_eq!(range.preferred_hz, 120.0);

        // Touch samples at 120 Hz (~1000 dp/s along +X) -> 1-frame lead (~8.33 ms -> +8.33 dp).
        assert!(ctrl.on_touch_sample(10_000, 100.0, 50.0));
        assert!(ctrl.on_touch_sample(18_333, 108.333, 50.0));
        assert!(ctrl.on_touch_sample(26_666, 116.666, 50.0));
        let pred = ctrl.predict_touch(1.0).expect("predicted touch");
        assert!(pred.x > 120.0 && pred.x < 130.0, "expected ~125 dp, got {}", pred.x);
        assert!(pred.confidence > 0.5);
        ctrl.end_touch();
        assert!(ctrl.predict_touch(1.0).is_none());

        // Still within 200 ms hysteresis cooldown -> holds High.
        let (hint_hold, _) = ctrl.sync_pacer(&mut pacer, TickDemand::AfterMs(100), false, false, 0.0, 100_000);
        assert_eq!(hint_hold, FrameRateHint::High);
        assert!(!handle.is_active());

        // Past 200 ms hysteresis cooldown with timed low-frequency demand -> steps down to Low (24–30 Hz).
        let (hint_low, range_low) = ctrl.sync_pacer(&mut pacer, TickDemand::AfterMs(500), false, false, 0.0, 250_000);
        assert_eq!(hint_low, FrameRateHint::Low);
        assert_eq!(handle.frame_rate_hint(), FrameRateHint::Low);
        assert_eq!(range_low.preferred_hz, 24.0);
        assert_eq!(FrameRateHint::Low.preferred_hz_range(), (24.0, 30.0, 30.0));

        // Quiescent -> Idle (0% CPU).
        let (hint_idle, range_idle) = ctrl.sync_pacer(&mut pacer, TickDemand::Idle, false, false, 0.0, 300_000);
        assert_eq!(hint_idle, FrameRateHint::Idle);
        assert_eq!(range_idle.preferred_hz, 0.0);
        assert!(!handle.is_active());
    }
}
