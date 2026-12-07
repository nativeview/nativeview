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
    /// Creates a new [`VrrVsyncController`] with explicit VRR and touch-prediction tuning,
    /// initializing `last_range` from `pacer_config`'s sanitized display bounds.
    #[inline]
    pub const fn new(
        pacer_config: VrrFramePacerConfig,
        touch_config: TouchInputPredictorConfig,
    ) -> Self {
        let pacer = VrrFramePacer::new(pacer_config);
        let last_range = pacer.current_range();
        Self {
            pacer,
            touch: TouchInputPredictor::new(touch_config),
            last_range,
        }
    }

    /// Updates panel min/max refresh bounds (e.g. when a window moves between 60 Hz and 120 Hz
    /// monitors) and refreshes [`Self::last_range`] when active.
    #[inline]
    pub fn set_display_hz_bounds(&mut self, min_hz: f32, max_hz: f32) {
        self.pacer.set_display_hz_bounds(min_hz, max_hz);
        if self.last_range.preferred_hz > 0.0 {
            self.last_range = self.pacer.current_range();
        }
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
    ///   `!active_gesture`, resets the internal [`VrrFramePacer`] to [`VrrTier::Idle24Hz`],
    ///   pauses `pacer` (`set_active(false)`), and emits [`FrameRateHint::Idle`] for strict 0%
    ///   idle CPU.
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
            self.pacer.reset_idle(now_us);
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

    const fn assert_copy<T: Copy>() {}

    const _: () = {
        assert_copy::<VrrVsyncController>();
        assert_copy::<FrameRateHint>();
    };

    #[test]
    fn vrr_controller_ramps_120hz_steps_down_gradually_and_predicts_touch() {
        let (mut pacer, handle) = ManualVsyncPacer::new();
        let mut ctrl = VrrVsyncController::default();

        // Active gesture -> immediate 120 Hz boost + active pacer.
        let (hint, range) =
            ctrl.sync_pacer(&mut pacer, TickDemand::NextFrame, false, true, 600.0, 10_000);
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

        // Still within 200 ms hysteresis cooldown -> holds ProMotion120Hz (High).
        let (hint_hold, range_hold) =
            ctrl.sync_pacer(&mut pacer, TickDemand::AfterMs(100), false, false, 0.0, 100_000);
        assert_eq!(hint_hold, FrameRateHint::High);
        assert_eq!(range_hold.preferred_hz, 120.0);
        assert!(!handle.is_active());

        // Step down one tier per 200 ms cooldown: 120 -> 90 -> 60 -> 30 -> 24 Hz.
        let (h90, r90) =
            ctrl.sync_pacer(&mut pacer, TickDemand::AfterMs(200), false, false, 0.0, 250_000);
        assert_eq!(ctrl.current_tier(), VrrTier::Smooth90Hz);
        assert_eq!(h90, FrameRateHint::High);
        assert_eq!(r90.preferred_hz, 90.0);

        let (h60, r60) =
            ctrl.sync_pacer(&mut pacer, TickDemand::AfterMs(200), false, false, 0.0, 450_000);
        assert_eq!(ctrl.current_tier(), VrrTier::Standard60Hz);
        assert_eq!(h60, FrameRateHint::Default);
        assert_eq!(r60.preferred_hz, 60.0);

        let (h30, r30) =
            ctrl.sync_pacer(&mut pacer, TickDemand::AfterMs(200), false, false, 0.0, 650_000);
        assert_eq!(ctrl.current_tier(), VrrTier::LowPower30Hz);
        assert_eq!(h30, FrameRateHint::Low);
        assert_eq!(r30.preferred_hz, 30.0);

        let (h24, r24) =
            ctrl.sync_pacer(&mut pacer, TickDemand::AfterMs(500), false, false, 0.0, 850_000);
        assert_eq!(ctrl.current_tier(), VrrTier::Idle24Hz);
        assert_eq!(h24, FrameRateHint::Low);
        assert_eq!(handle.frame_rate_hint(), FrameRateHint::Low);
        assert_eq!(r24.preferred_hz, 24.0);
        assert_eq!(FrameRateHint::Low.preferred_hz_range(), (24.0, 30.0, 30.0));

        // Quiescent -> Idle (0% CPU) and internal tier synced to Idle24Hz.
        let (hint_idle, range_idle) =
            ctrl.sync_pacer(&mut pacer, TickDemand::Idle, false, false, 0.0, 900_000);
        assert_eq!(hint_idle, FrameRateHint::Idle);
        assert_eq!(range_idle.preferred_hz, 0.0);
        assert_eq!(ctrl.current_tier(), VrrTier::Idle24Hz);
        assert!(!handle.is_active());
    }

    #[test]
    fn vrr_controller_pause_resets_pacer_60hz_caps_hint_and_handles_edge_cases() {
        let (mut pacer, handle) = ManualVsyncPacer::new();

        // 1. Paused resets internal pacer so resuming within 200 ms with low demand never re-emits High.
        let mut ctrl = VrrVsyncController::default();
        let (h1, _) = ctrl.sync_pacer(&mut pacer, TickDemand::NextFrame, false, true, 900.0, 10_000);
        assert_eq!(h1, FrameRateHint::High);
        assert_eq!(ctrl.current_tier(), VrrTier::ProMotion120Hz);

        let (hp, rp) = ctrl.sync_pacer(&mut pacer, TickDemand::NextFrame, true, true, 900.0, 50_000);
        assert_eq!(hp, FrameRateHint::Idle);
        assert_eq!(rp.preferred_hz, 0.0);
        assert_eq!(ctrl.current_tier(), VrrTier::Idle24Hz);
        assert!(!handle.is_active());

        // Resume 30 ms later (< 200 ms cooldown) with low-frequency timed demand -> Low, never High!
        let (h_res, r_res) =
            ctrl.sync_pacer(&mut pacer, TickDemand::AfterMs(500), false, false, 0.0, 80_000);
        assert_eq!(h_res, FrameRateHint::Low);
        assert_eq!(ctrl.current_tier(), VrrTier::Idle24Hz);
        assert_eq!(r_res.preferred_hz, 24.0);

        // 2. 60 Hz panel never reports ProMotion120Hz or FrameRateHint::High.
        let mut ctrl60 = VrrVsyncController::new(
            VrrFramePacerConfig::STANDARD_60HZ,
            TouchInputPredictorConfig::TOUCH_120HZ,
        );
        assert_eq!(ctrl60.last_range().preferred_hz, 60.0);
        let (h60, r60) =
            ctrl60.sync_pacer(&mut pacer, TickDemand::NextFrame, false, true, 1200.0, 10_000);
        assert_eq!(ctrl60.current_tier(), VrrTier::Standard60Hz);
        assert_eq!(h60, FrameRateHint::Default);
        assert_eq!(r60.preferred_hz, 60.0);

        // 3. Switching bounds from 240 Hz -> 60 Hz refreshes both current_tier and last_range immediately.
        let mut ctrl240 = VrrVsyncController::new(
            VrrFramePacerConfig::ULTRA_240HZ,
            TouchInputPredictorConfig::TOUCH_120HZ,
        );
        let (h240, r240) =
            ctrl240.sync_pacer(&mut pacer, TickDemand::NextFrame, false, true, 1500.0, 10_000);
        assert_eq!(h240, FrameRateHint::Ultra);
        assert_eq!(handle.frame_rate_hint(), FrameRateHint::Ultra);
        assert_eq!(FrameRateHint::Ultra.preferred_hz_range(), (120.0, 240.0, 240.0));
        assert!(FrameRateHint::Idle < FrameRateHint::Low);
        assert!(FrameRateHint::Low < FrameRateHint::Default);
        assert!(FrameRateHint::Default < FrameRateHint::High);
        assert!(FrameRateHint::High < FrameRateHint::Ultra);
        assert_eq!(r240.preferred_hz, 240.0);

        ctrl240.set_display_hz_bounds(30.0, 60.0);
        assert_eq!(ctrl240.current_tier(), VrrTier::Standard60Hz);
        assert_eq!(ctrl240.last_range().preferred_hz, 60.0);

        // 4. AfterMs(0) normalizes to NextFrame (active animation), backward timestamps & NaN speed are safe.
        let (h_zero, r_zero) =
            ctrl240.sync_pacer(&mut pacer, TickDemand::AfterMs(0), false, false, f32::NAN, 20_000);
        assert_eq!(h_zero, FrameRateHint::Default);
        assert_eq!(r_zero.preferred_hz, 60.0);
        assert!(handle.is_active());

        let (h_back, r_back) =
            ctrl240.sync_pacer(&mut pacer, TickDemand::AfterMs(500), false, false, f32::NAN, 5_000);
        assert_eq!(h_back, FrameRateHint::Default);
        assert_eq!(r_back.preferred_hz, 60.0);
    }

    #[test]
    fn vrr_controller_steady_state_is_strictly_zero_alloc() {
        let (mut pacer, _handle) = ManualVsyncPacer::new();
        let mut ctrl = VrrVsyncController::default();

        let (sum, allocs) = nativeview_test_support::count_allocs(|| {
            let mut acc = 0.0_f32;
            for i in 0..64u64 {
                let t = 1_000_000 + i * 8_333;
                let (hint, range) = ctrl.sync_pacer(
                    &mut pacer,
                    if i < 32 { TickDemand::NextFrame } else { TickDemand::AfterMs(200) },
                    false,
                    i < 16,
                    if i < 16 { 700.0 } else { 0.0 },
                    t,
                );
                acc += range.preferred_hz + (hint as u8 as f32);
                ctrl.on_touch_sample(t, i as f32 * 4.0, 20.0);
                if let Some(pred) = ctrl.predict_touch(1.0) {
                    acc += pred.x + pred.confidence;
                }
            }
            ctrl.end_touch();
            ctrl.set_display_hz_bounds(30.0, 60.0);
            let (_, r) = ctrl.sync_pacer(&mut pacer, TickDemand::Idle, false, false, 0.0, 2_000_000);
            acc + r.preferred_hz
        });

        assert_eq!(allocs, 0, "VrrVsyncController steady-state ops must be 0-alloc, saw {allocs}");
        assert!(sum.is_finite());
    }
}
