//! Transport, PiP, fullscreen, captions, playback rate, and volume commands on
//! [`VideoControlsController`].

use crate::policy::{MAX_PLAYBACK_RATE, MIN_PLAYBACK_RATE};
use crate::spec::VideoPlaybackState;
use crate::VideoEvent;

use super::super::types::{
    format_rate_label_into, VideoCommandSink, VideoControlCommand, DEFAULT_HOLD_SPEED_RATE,
    DEFAULT_PLAYBACK_RATES,
};
use super::VideoControlsController;

impl VideoControlsController {
    /// Requests entering or exiting Picture-in-Picture when `capabilities.supports_pip` is true.
    /// Coalesces duplicate taps while an enter/exit transition is already in-flight and increments
    /// the single authoritative `pip_request_gen` echoed by hosts on [`VideoEvent::PipChanged`].
    pub fn toggle_pip(&mut self, out: &mut VideoCommandSink) -> bool {
        self.request_pip(!self.state.pip_active, out)
    }

    /// Requests an explicit Picture-in-Picture target (`enable`) using the single authoritative
    /// `pip_request_gen`, returning `false` when unsupported, already in-flight, or unchanged.
    pub fn request_pip(&mut self, enable: bool, out: &mut VideoCommandSink) -> bool {
        if !self.state.capabilities.supports_pip
            || self.state.pip_in_flight
            || self.state.pip_active == enable
        {
            return false;
        }
        self.state.pip_requested = enable;
        self.state.pip_in_flight = true;
        self.state.pip_request_gen = self.state.pip_request_gen.wrapping_add(1).max(1);
        out.push(VideoControlCommand::SetPictureInPicture(enable));
        true
    }

    /// Clears any unconfirmed in-flight PiP request (e.g. subscriber replacement or unmount).
    pub fn cancel_pending_pip_request(&mut self) {
        self.state.pip_in_flight = false;
        self.state.pip_requested = self.state.pip_active;
    }

    /// Resets session-specific PiP state when binding a different session id so outgoing
    /// `pip_active` is never inherited by the incoming session.
    pub fn reset_session_pip_state(&mut self) {
        self.state.pip_active = false;
        self.state.pip_requested = false;
        self.state.pip_in_flight = false;
    }

    /// Synchronizes an unsolicited (OS-initiated) Picture-in-Picture transition.
    pub fn on_pip_changed(&mut self, active: bool) {
        self.on_pip_changed_for_gen(active, 0);
    }

    /// Synchronizes an authoritative Picture-in-Picture transition fenced by `request_gen`:
    /// accepts `0` (unsolicited OS transition) or an exact match for the active in-flight request.
    pub fn on_pip_changed_for_gen(&mut self, active: bool, request_gen: u32) -> bool {
        if request_gen != 0
            && (!self.state.pip_in_flight || request_gen != self.state.pip_request_gen)
        {
            return false;
        }
        self.state.pip_in_flight = false;
        self.state.pip_requested = active;
        if self.state.pip_active != active {
            self.state.pip_active = active;
            self.announce(if active {
                "Entered Picture-in-Picture"
            } else {
                "Exited Picture-in-Picture"
            });
        }
        true
    }

    /// Reconciles a rejected Picture-in-Picture enter or exit request (latest generation).
    pub fn on_pip_rejected(&mut self) {
        self.on_pip_rejected_for_gen(0);
    }

    /// Reconciles a rejected Picture-in-Picture enter or exit request fenced by `request_gen`.
    pub fn on_pip_rejected_for_gen(&mut self, request_gen: u32) -> bool {
        if request_gen != 0
            && (!self.state.pip_in_flight || request_gen != self.state.pip_request_gen)
        {
            return false;
        }
        self.state.pip_in_flight = false;
        self.state.pip_requested = self.state.pip_active;
        true
    }

    /// Routes an incoming [`VideoEvent`] fenced by `expected_session_id` and `expected_media_gen`.
    pub fn handle_video_event_for_session(
        &mut self,
        expected_session_id: u32,
        expected_media_gen: u64,
        event: &VideoEvent,
    ) -> bool {
        if expected_media_gen != self.media_generation {
            return false;
        }
        match *event {
            VideoEvent::PipChanged { session_id, .. }
                if expected_session_id != 0 && session_id != expected_session_id =>
            {
                false
            }
            _ => self.handle_video_event(event),
        }
    }

    /// Routes an incoming [`VideoEvent`] (specifically [`VideoEvent::PipChanged`]) into the
    /// controller with generation fencing.
    pub fn handle_video_event(&mut self, event: &VideoEvent) -> bool {
        match *event {
            VideoEvent::PipChanged { active, rejected, request_gen, .. } => {
                if rejected {
                    let ok = self.on_pip_rejected_for_gen(request_gen);
                    if ok && self.state.pip_active != active {
                        self.state.pip_active = active;
                        self.state.pip_requested = active;
                    }
                    ok
                } else {
                    self.on_pip_changed_for_gen(active, request_gen)
                }
            }
            _ => false,
        }
    }

    /// Toggles fullscreen presentation.
    pub fn toggle_fullscreen(&mut self, out: &mut VideoCommandSink) {
        let next = !self.state.fullscreen_active;
        self.state.fullscreen_active = next;
        self.announce(if next { "Entered fullscreen" } else { "Exited fullscreen" });
        out.push(VideoControlCommand::SetFullscreen(next));
    }

    /// Synchronizes OS-initiated fullscreen transitions.
    pub fn on_fullscreen_changed(&mut self, active: bool) {
        self.state.fullscreen_active = active;
    }

    /// Toggles closed captions / subtitles.
    pub fn toggle_captions(&mut self, out: &mut VideoCommandSink) {
        let next = !self.state.captions_enabled;
        self.state.captions_enabled = next;
        self.announce(if next { "Captions enabled" } else { "Captions disabled" });
        out.push(VideoControlCommand::SetCaptionsEnabled(next));
    }

    /// Cycles playback speed through [`DEFAULT_PLAYBACK_RATES`].
    pub fn cycle_playback_rate(&mut self, out: &mut VideoCommandSink) -> bool {
        if !self.state.capabilities.supports_rate_control {
            return false;
        }
        let cur = self.state.playback.playback_rate;
        let next = DEFAULT_PLAYBACK_RATES
            .iter()
            .copied()
            .find(|&r| r > cur + 0.01)
            .unwrap_or(DEFAULT_PLAYBACK_RATES[0]);
        self.set_playback_rate(next, out)
    }

    /// Explicitly sets playback speed (clamped to policy bounds).
    pub fn set_playback_rate(&mut self, rate: f32, out: &mut VideoCommandSink) -> bool {
        if !self.state.capabilities.supports_rate_control || !rate.is_finite() || rate <= 0.0 {
            return false;
        }
        let clamped = rate.clamp(MIN_PLAYBACK_RATE, MAX_PLAYBACK_RATE);
        self.state.playback.playback_rate = clamped;
        self.state.pre_hold_rate = clamped;
        self.state.hold_speed_active = false;
        out.push(VideoControlCommand::SetPlaybackRate(clamped));
        true
    }

    /// Explicitly sets linear audio volume (`0.0..=1.0`, unmuting when raised above `0.0`).
    pub fn set_volume(&mut self, volume: f32, out: &mut VideoCommandSink) {
        if !volume.is_finite() {
            return;
        }
        let rounded = (volume.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        if rounded > 0.0 {
            self.last_non_zero_volume = rounded;
            if self.state.playback.muted {
                self.state.playback.muted = false;
                out.push(VideoControlCommand::SetMuted(false));
            }
        }
        self.state.playback.volume = rounded;
        out.push(VideoControlCommand::SetVolume(rounded));
    }

    /// Explicitly engages hold playback speed (sanitizing `NaN` / non-positive config via policy).
    pub fn engage_hold_speed(&mut self, out: &mut VideoCommandSink) {
        if self.state.hold_speed_active
            || !self.state.capabilities.supports_rate_control
            || self.state.playback.state != VideoPlaybackState::Playing
        {
            return;
        }
        let prev = self.state.playback.playback_rate;
        self.state.pre_hold_rate = if prev.is_finite() && prev > 0.0 { prev } else { 1.0 };
        let configured = self.config.hold_speed_rate;
        let safe = if configured.is_finite() && configured > 0.0 {
            configured
        } else {
            DEFAULT_HOLD_SPEED_RATE
        };
        let target = safe.clamp(MIN_PLAYBACK_RATE, MAX_PLAYBACK_RATE);
        self.state.hold_speed_active = true;
        self.state.playback.playback_rate = target;
        self.state.announcement.clear();
        format_rate_label_into(target, &mut self.state.announcement);
        self.state.announcement.push_str(" speed");
        out.push(VideoControlCommand::SetPlaybackRate(target));
    }

    /// Releases hold playback speed and restores `pre_hold_rate`.
    pub fn release_hold_speed(&mut self, out: &mut VideoCommandSink) {
        if !self.state.hold_speed_active {
            return;
        }
        let restore = self.state.pre_hold_rate.clamp(MIN_PLAYBACK_RATE, MAX_PLAYBACK_RATE);
        self.state.hold_speed_active = false;
        self.state.playback.playback_rate = restore;
        out.push(VideoControlCommand::SetPlaybackRate(restore));
    }

    /// Toggles Play / Pause (restarting from `0` when at `Ended`) and updates auto-hide cleanly.
    pub fn toggle_play_pause(&mut self, now_ms: u64, out: &mut VideoCommandSink) {
        match self.state.playback.state {
            VideoPlaybackState::Playing => {
                if self.state.hold_speed_active {
                    self.release_hold_speed(out);
                }
                self.state.playback.state = VideoPlaybackState::Paused;
                self.state.controls_visible = true;
                self.controls_hide_at_ms = None;
                out.push(VideoControlCommand::Pause);
            }
            VideoPlaybackState::Ended => {
                self.pending_resume_seek = None;
                self.state.playback.position_ms = 0;
                self.state.playback.state = VideoPlaybackState::Playing;
                self.schedule_auto_hide(now_ms);
                out.push(VideoControlCommand::SeekMs(0));
                out.push(VideoControlCommand::Play);
            }
            _ => {
                self.state.playback.state = VideoPlaybackState::Playing;
                self.schedule_auto_hide(now_ms);
                out.push(VideoControlCommand::Play);
            }
        }
    }

    /// Toggles mute, restoring the previous non-zero volume when unmuting from `0.0`.
    pub fn toggle_mute(&mut self, out: &mut VideoCommandSink) {
        let next_muted = !self.state.playback.muted;
        self.state.playback.muted = next_muted;
        out.push(VideoControlCommand::SetMuted(next_muted));
        if !next_muted && self.state.playback.volume <= 0.0 {
            let vol = self.last_non_zero_volume.clamp(0.05, 1.0);
            self.state.playback.volume = vol;
            out.push(VideoControlCommand::SetVolume(vol));
        }
    }
}
