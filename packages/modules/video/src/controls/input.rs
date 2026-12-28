use nativeview_abi::TimestampMs;

use super::controller::{PendingHold, PendingSingleTap, TapZone, VideoControlsController};
use super::types::{
    ScrubCommit, ScrubPreviewFrame, SkipDirection, SkipFeedback, VideoCommandSink,
    VideoControlCommand, VideoDurationMs, VideoKey, VideoKeyInput, VideoKeyOutcome,
};

/// Normalized stage pointer movement threshold beyond which a pending press-and-hold/tap is
/// cancelled as a drag gesture (never firing a stray 2× hold or accidental tap).
const STAGE_HOLD_MOVE_CANCEL_NORM: f32 = 0.04;

impl VideoControlsController {
    /// Handles a primary pointer down on the video stage with explicit `pointer_id` and
    /// normalized `(norm_x, norm_y)` coordinates. Ignores secondary contacts while a hold is active.
    pub fn stage_pointer_down_with_id(
        &mut self,
        now_ms: u64,
        pointer_id: u32,
        norm_x: f32,
        norm_y: f32,
        is_touch: bool,
    ) {
        if self.state.scrub.dragging || self.pending_hold.is_some() {
            return;
        }
        self.pending_hold = Some(PendingHold {
            pointer_id,
            started_at_ms: now_ms,
            norm_x: if norm_x.is_finite() { norm_x.clamp(0.0, 1.0) } else { 0.5 },
            norm_y: if norm_y.is_finite() { norm_y.clamp(0.0, 1.0) } else { 0.5 },
            is_touch,
            disarmed: false,
        });
    }

    /// Convenience stage pointer-down wrapper using default `pointer_id = 0` and `norm_y = 0.5`.
    pub fn stage_pointer_down(&mut self, now_ms: u64, norm_x: f32, is_touch: bool) {
        self.stage_pointer_down_with_id(now_ms, 0, norm_x, 0.5, is_touch);
    }

    /// Tracks movement of an active stage pointer; cancels a pending (not-yet-engaged) hold when
    /// the pointer moves beyond [`STAGE_HOLD_MOVE_CANCEL_NORM`].
    pub fn stage_pointer_move_with_id(
        &mut self,
        pointer_id: u32,
        norm_x: f32,
        norm_y: f32,
    ) {
        if let Some(ref mut hold) = self.pending_hold
            && hold.pointer_id == pointer_id
            && !hold.disarmed
            && !self.state.hold_speed_active
            && norm_x.is_finite()
            && norm_y.is_finite()
        {
            let dx = norm_x.clamp(0.0, 1.0) - hold.norm_x;
            let dy = norm_y.clamp(0.0, 1.0) - hold.norm_y;
            if dx * dx + dy * dy > STAGE_HOLD_MOVE_CANCEL_NORM * STAGE_HOLD_MOVE_CANCEL_NORM {
                hold.disarmed = true;
            }
        }
    }

    /// Handles pointer release for `pointer_id` on the video stage, ignoring non-initiating pointers.
    pub fn stage_pointer_up_with_id(
        &mut self,
        now_ms: u64,
        pointer_id: u32,
        out: &mut VideoCommandSink,
    ) {
        if let Some(hold) = self.pending_hold
            && hold.pointer_id != pointer_id
        {
            return;
        }
        let Some(hold) = self.pending_hold.take() else {
            if self.state.hold_speed_active {
                self.release_hold_speed(out);
            }
            return;
        };

        if self.state.hold_speed_active {
            self.release_hold_speed(out);
            return;
        }
        // If hold threshold fired while paused/unsupported or movement cancelled it, consume release.
        if hold.disarmed {
            return;
        }

        if hold.is_touch {
            let zone = TapZone::from_norm_x(hold.norm_x);
            match zone {
                TapZone::Center => {
                    self.pending_tap = None;
                    self.toggle_controls_visibility(now_ms);
                }
                TapZone::Left | TapZone::Right => {
                    let dir = if zone == TapZone::Left {
                        SkipDirection::Back
                    } else {
                        SkipDirection::Forward
                    };
                    if let Some(fb) = self.state.skip_feedback
                        && fb.direction == dir
                        && now_ms < fb.expires_at_ms.0
                    {
                        self.pending_tap = None;
                        self.apply_skip(dir, self.config.double_tap_skip_ms.0, now_ms, out);
                        return;
                    }
                    if let Some(prev) = self.pending_tap
                        && prev.zone == zone
                        && now_ms.saturating_sub(prev.at_ms) < self.config.double_tap_window_ms.0
                    {
                        self.pending_tap = None;
                        self.apply_skip(dir, self.config.double_tap_skip_ms.0, now_ms, out);
                    } else {
                        self.pending_tap = Some(PendingSingleTap { at_ms: now_ms, zone });
                    }
                }
            }
        } else {
            self.reveal_controls(now_ms);
            self.toggle_play_pause(now_ms, out);
        }
    }

    /// Convenience stage pointer-up wrapper using default `pointer_id = 0`.
    pub fn stage_pointer_up(&mut self, now_ms: u64, out: &mut VideoCommandSink) {
        self.stage_pointer_up_with_id(now_ms, 0, out);
    }

    /// Cancels an in-flight stage gesture matching `pointer_id` (e.g. lost pointer capture),
    /// restoring normal playback speed if hold speed was engaged.
    pub fn stage_pointer_cancel_with_id(&mut self, pointer_id: u32, out: &mut VideoCommandSink) {
        if let Some(hold) = self.pending_hold
            && hold.pointer_id != pointer_id
        {
            return;
        }
        self.stage_pointer_cancel(out);
    }

    /// Unconditionally cancels any active stage pointer gesture (used on lost capture or disposal),
    /// restoring normal playback speed if hold speed was engaged.
    pub fn stage_pointer_cancel(&mut self, out: &mut VideoCommandSink) {
        self.pending_hold = None;
        if self.state.hold_speed_active {
            self.release_hold_speed(out);
        }
    }

    /// Centralized teardown for custom overlay interactions (native-controls switch, media
    /// replacement, or view disposal): clears pending hold, restores speed boost, clears deferred
    /// single tap, cancels active scrub drag & hover preview, resets hover/focus flags, and clears
    /// or rearms auto-hide using a real monotonic timestamp (`None` = clear without rearming).
    pub fn teardown_custom_interactions(
        &mut self,
        now_ms: Option<u64>,
        out: &mut VideoCommandSink,
    ) {
        self.pending_hold = None;
        if self.state.hold_speed_active {
            self.release_hold_speed(out);
        }
        self.pending_tap = None;
        self.state.skip_feedback = None;
        if self.state.scrub.dragging {
            self.state.scrub.preview_ms = self.state.scrub.origin_ms;
        }
        self.state.scrub.dragging = false;
        self.state.scrub.hovering = false;
        self.state.scrub.velocity_ratio_per_sec = 0.0;
        self.state.scrub.frame = None;
        self.pointer_over_controls = false;
        self.controls_focused = false;
        self.controls_hide_at_ms = None;
        self.pending_auto_hide_rearm = false;
        if let Some(t) = now_ms {
            self.schedule_auto_hide(t);
        }
    }

    /// Rearms custom overlay visibility and auto-hide when transitioning from host-native controls
    /// back into the custom overlay. When `now_ms` is `Some(t)` (explicit clock), schedules
    /// immediately from `t`; when `None`, defers arming until the next fresh monotonic timestamp
    /// arrives in `sync_snapshot` / `tick` / pointer / key input (never arming an expired timer).
    pub fn on_custom_controls_entered(&mut self, now_ms: Option<u64>) {
        self.state.skip_feedback = None;
        self.state.controls_visible = true;
        match now_ms {
            Some(t) => self.schedule_auto_hide(t),
            None => {
                self.controls_hide_at_ms = None;
                self.pending_auto_hide_rearm = self.can_auto_hide();
            }
        }
    }

    /// Notifies the controller of desktop pointer movement over the player surface.
    pub fn pointer_move(&mut self, now_ms: u64, over_controls: bool) {
        self.pointer_over_controls = over_controls;
        self.reveal_controls(now_ms);
    }

    /// Notifies the controller when the pointer leaves the player chrome.
    pub fn pointer_leave(&mut self, now_ms: u64) {
        self.pointer_over_controls = false;
        if self.can_auto_hide() {
            self.schedule_auto_hide(now_ms);
        }
    }

    /// Tracks keyboard focus inside the controls chrome so auto-hide never hides focused buttons.
    pub fn set_controls_focused(&mut self, focused: bool, now_ms: u64) {
        self.controls_focused = focused;
        if focused {
            self.state.controls_visible = true;
            self.controls_hide_at_ms = None;
        } else if self.can_auto_hide() {
            self.schedule_auto_hide(now_ms);
        }
    }

    /// Handles a keyboard event, returning [`VideoKeyOutcome::Ignored`] whenever focus is inside a
    /// text input, IME composition is active, or an OS modifier chord (`Ctrl`/`Alt`/`Meta`) is held.
    pub fn handle_key(
        &mut self,
        input: VideoKeyInput,
        now_ms: u64,
        out: &mut VideoCommandSink,
    ) -> VideoKeyOutcome {
        if input.is_composing || input.target_is_text_input || input.ctrl || input.alt || input.meta
        {
            return VideoKeyOutcome::Ignored;
        }
        // Only continuous seek/volume arrow keys honor held-key auto-repeat; toggle and jump
        // shortcuts suppress repeats so holding Space/M/F/C/P never strobes state.
        if input.repeat && !input.key.allows_repeat() {
            return VideoKeyOutcome::Ignored;
        }
        match input.key {
            VideoKey::ArrowLeft => {
                let step = if input.shift { self.config.double_tap_skip_ms.0 } else { self.config.seek_step_ms.0 };
                self.apply_skip(SkipDirection::Back, step, now_ms, out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::ArrowRight => {
                let step = if input.shift { self.config.double_tap_skip_ms.0 } else { self.config.seek_step_ms.0 };
                self.apply_skip(SkipDirection::Forward, step, now_ms, out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::ArrowUp => {
                self.adjust_volume(self.config.volume_step.abs(), out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::ArrowDown => {
                self.adjust_volume(-self.config.volume_step.abs(), out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::Space | VideoKey::KeyK => {
                self.toggle_play_pause(now_ms, out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::KeyJ => {
                self.apply_skip(SkipDirection::Back, self.config.double_tap_skip_ms.0, now_ms, out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::KeyL => {
                self.apply_skip(SkipDirection::Forward, self.config.double_tap_skip_ms.0, now_ms, out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::KeyM => {
                self.toggle_mute(out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::KeyP => {
                if self.toggle_pip(out) {
                    self.reveal_controls(now_ms);
                    VideoKeyOutcome::Handled
                } else {
                    VideoKeyOutcome::Ignored
                }
            }
            VideoKey::KeyF => {
                self.toggle_fullscreen(out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::KeyC => {
                self.toggle_captions(out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::Home => {
                self.seek_to(0, out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::End => {
                let dur = self.state.playback.duration_ms;
                self.seek_to(dur, out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::Digit(d) if d <= 9 => {
                let dur = self.state.playback.duration_ms;
                let target = (dur.saturating_mul(u64::from(d))) / 10;
                self.seek_to(target, out);
                self.reveal_controls(now_ms);
                VideoKeyOutcome::Handled
            }
            VideoKey::Escape => {
                if self.state.scrub.dragging {
                    self.cancel_scrub(now_ms);
                    VideoKeyOutcome::Handled
                } else if self.state.fullscreen_active {
                    self.toggle_fullscreen(out);
                    VideoKeyOutcome::Handled
                } else if self.state.controls_visible && self.can_auto_hide() {
                    self.state.controls_visible = false;
                    self.controls_hide_at_ms = None;
                    VideoKeyOutcome::Handled
                } else {
                    VideoKeyOutcome::Ignored
                }
            }
            VideoKey::Digit(_) => VideoKeyOutcome::Ignored,
        }
    }

    /// Updates scrub-bar hover preview without committing a seek (keeps controls visible while hovering).
    pub fn hover_scrub<F>(&mut self, ratio: f32, preview_provider: Option<F>)
    where
        F: FnOnce(u64, u64) -> Option<ScrubPreviewFrame>,
    {
        if self.state.scrub.dragging {
            return;
        }
        let r = self.normalize_scrub_ratio(ratio);
        let dur = self.state.playback.duration_ms;
        let ms = ((dur as f64) * f64::from(r)).round() as u64;
        self.state.scrub.hovering = true;
        self.state.scrub.ratio = r;
        self.state.scrub.preview_ms = VideoDurationMs(ms);
        self.state.scrub.frame = preview_provider.and_then(|f| f(ms, dur));
        self.controls_hide_at_ms = None;
    }

    /// Clears hover scrub preview when the pointer leaves the scrub bar.
    pub fn leave_scrub(&mut self, now_ms: u64) {
        if !self.state.scrub.dragging {
            self.state.scrub.hovering = false;
            self.state.scrub.frame = None;
            if self.can_auto_hide() {
                self.schedule_auto_hide(now_ms);
            }
        }
    }

    /// Begins a 1:1 scrub drag at normalized `ratio` (`0.0..=1.0`), cancelling any pending stage hold.
    pub fn begin_scrub<F>(
        &mut self,
        now_ms: u64,
        ratio: f32,
        preview_provider: Option<F>,
        out: &mut VideoCommandSink,
    ) where
        F: FnOnce(u64, u64) -> Option<ScrubPreviewFrame>,
    {
        self.pending_hold = None;
        if self.state.hold_speed_active {
            self.release_hold_speed(out);
        }
        self.state.controls_visible = true;
        self.controls_hide_at_ms = None;
        self.state.scrub.origin_ms = VideoDurationMs(self.state.playback.position_ms);
        self.state.scrub.dragging = true;
        self.state.scrub.hovering = true;
        self.state.scrub.last_sample_ms = TimestampMs(now_ms);
        self.state.scrub.velocity_ratio_per_sec = 0.0;
        self.update_scrub(now_ms, ratio, preview_provider);
    }

    /// Updates an active scrub drag 1:1 with pointer position and computes pointer velocity.
    pub fn update_scrub<F>(&mut self, now_ms: u64, ratio: f32, preview_provider: Option<F>)
    where
        F: FnOnce(u64, u64) -> Option<ScrubPreviewFrame>,
    {
        if !self.state.scrub.dragging {
            return;
        }
        let r = self.normalize_scrub_ratio(ratio);
        let dt_ms = now_ms.saturating_sub(self.state.scrub.last_sample_ms.0);
        if dt_ms > 0 {
            let dr = r - self.state.scrub.ratio;
            let inst_v = dr / (dt_ms as f32 / 1000.0);
            self.state.scrub.velocity_ratio_per_sec = if self.state.scrub.velocity_ratio_per_sec == 0.0 {
                inst_v
            } else {
                self.state.scrub.velocity_ratio_per_sec * 0.4 + inst_v * 0.6
            };
        }
        self.state.scrub.last_sample_ms = TimestampMs(now_ms);
        let dur = self.state.playback.duration_ms;
        let ms = ((dur as f64) * f64::from(r)).round() as u64;
        self.state.scrub.ratio = r;
        self.state.scrub.preview_ms = VideoDurationMs(ms);
        self.state.scrub.frame = preview_provider.and_then(|f| f(ms, dur));
    }

    /// Commits an active scrub drag, optionally sampling a final release `ratio` and updating
    /// velocity right before emitting [`VideoControlCommand::SeekMs`]. Returns `None` if no scrub
    /// drag is currently active (e.g. cancelled earlier by `Escape` or media swap).
    pub fn commit_scrub_at(
        &mut self,
        now_ms: u64,
        final_ratio: Option<f32>,
        out: &mut VideoCommandSink,
    ) -> Option<ScrubCommit> {
        if !self.state.scrub.dragging {
            return None;
        }
        if let Some(ratio) = final_ratio {
            self.update_scrub::<fn(u64, u64) -> Option<ScrubPreviewFrame>>(now_ms, ratio, None);
        }
        let target = self.state.scrub.preview_ms.0;
        let release_velocity = self.state.scrub.velocity_ratio_per_sec;
        self.state.scrub.dragging = false;
        self.state.scrub.hovering = false;
        self.state.scrub.velocity_ratio_per_sec = 0.0;
        self.state.scrub.frame = None;
        self.seek_to(target, out);
        let position_ms = self.state.playback.position_ms;
        self.persist_resume_if_worthy(position_ms, self.state.playback.duration_ms, now_ms, true);
        self.schedule_auto_hide(now_ms);
        Some(ScrubCommit { position_ms: VideoDurationMs(position_ms), release_velocity })
    }

    /// Commits an active scrub drag at its last sampled position.
    pub fn commit_scrub(&mut self, now_ms: u64, out: &mut VideoCommandSink) -> Option<ScrubCommit> {
        self.commit_scrub_at(now_ms, None, out)
    }

    /// Cancels an active scrub drag without seeking.
    pub fn cancel_scrub(&mut self, now_ms: u64) {
        if !self.state.scrub.dragging {
            return;
        }
        self.state.scrub.dragging = false;
        self.state.scrub.hovering = false;
        self.state.scrub.velocity_ratio_per_sec = 0.0;
        self.state.scrub.preview_ms = self.state.scrub.origin_ms;
        self.state.scrub.frame = None;
        self.schedule_auto_hide(now_ms);
    }

    fn adjust_volume(&mut self, delta: f32, out: &mut VideoCommandSink) {
        let base = if self.state.playback.muted && delta > 0.0 {
            0.0
        } else {
            self.state.playback.volume
        };
        self.set_volume(base + delta, out);
    }

    fn apply_skip(
        &mut self,
        direction: SkipDirection,
        delta_ms: u64,
        now_ms: u64,
        out: &mut VideoCommandSink,
    ) {
        let cur = self.state.playback.position_ms;
        let dur = self.state.playback.duration_ms;
        let target = match direction {
            SkipDirection::Back => cur.saturating_sub(delta_ms),
            SkipDirection::Forward => {
                let next = cur.saturating_add(delta_ms);
                if dur > 0 { next.min(dur) } else { next }
            }
        };
        self.seek_to(target, out);

        let (total_delta_ms, streak) = match self.state.skip_feedback {
            Some(prev) if prev.direction == direction && now_ms < prev.expires_at_ms.0 => (
                prev.total_delta_ms.0.saturating_add(delta_ms),
                prev.streak.saturating_add(1),
            ),
            _ => (delta_ms, 1),
        };
        self.state.skip_feedback = Some(SkipFeedback {
            direction,
            total_delta_ms: VideoDurationMs(total_delta_ms),
            streak,
            expires_at_ms: TimestampMs(now_ms.saturating_add(self.config.double_tap_window_ms.0.max(600))),
        });
    }

    fn seek_to(&mut self, target_ms: u64, out: &mut VideoCommandSink) {
        self.pending_resume_seek = None;
        let dur = self.state.playback.duration_ms;
        let clamped = if dur > 0 { target_ms.min(dur) } else { target_ms };
        self.state.playback.position_ms = clamped;
        out.push(VideoControlCommand::SeekMs(clamped));
    }

    fn normalize_scrub_ratio(&self, ratio: f32) -> f32 {
        let clamped = if ratio.is_finite() { ratio.clamp(0.0, 1.0) } else { 0.0 };
        if self.config.rtl { 1.0 - clamped } else { clamped }
    }
}
