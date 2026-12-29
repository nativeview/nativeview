use nativeview_abi::TimestampMs;
use crate::spec::{VideoCapabilities, VideoPlaybackSnapshot, VideoPlaybackState};

use super::resume::ResumePositionStore;
use super::types::{
    ScrubPreviewState, VideoCommandSink, VideoControlCommand, VideoControlsConfig,
    VideoControlsState, VideoDurationMs,
};

mod actions;

/// Maximum duration (`5 s`) a pending resume seek guards against stale pre-seek host snapshots
/// before expiring automatically so a failed host seek never suppresses positions forever.
const PENDING_RESUME_SEEK_TTL_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy)]
pub(super) struct PendingHold {
    pub(super) pointer_id: u32,
    pub(super) started_at_ms: u64,
    pub(super) norm_x: f32,
    pub(super) norm_y: f32,
    pub(super) is_touch: bool,
    /// Once the hold threshold elapses (or movement cancels it), disarmed prevents `next_deadline_ms`
    /// from looping on an expired deadline.
    pub(super) disarmed: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PendingSingleTap {
    pub(super) at_ms: u64,
    pub(super) zone: TapZone,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PendingResumeSeek {
    pub(super) target_ms: u64,
    pub(super) issued_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TapZone {
    Left,
    Center,
    Right,
}

impl TapZone {
    #[inline]
    pub(super) fn from_norm_x(norm_x: f32) -> Self {
        let x = if norm_x.is_finite() { norm_x.clamp(0.0, 1.0) } else { 0.5 };
        if x < 0.35 { Self::Left } else if x > 0.65 { Self::Right } else { Self::Center }
    }
}

/// Deterministic, platform-neutral controller driving familiar video-player interactions.
///
/// Consumes monotonic timestamps (`now_ms`) and writes outbound [`VideoControlCommand`]s into a
/// zero-allocation [`VideoCommandSink`]. Inspect [`Self::next_deadline_ms`] to schedule the exact
/// next timer wakeup with zero polling.
pub struct VideoControlsController {
    pub(super) config: VideoControlsConfig,
    pub(super) state: VideoControlsState,
    pub(super) media_generation: u64,
    pub(super) stall_started_ms: Option<TimestampMs>,
    pub(super) controls_hide_at_ms: Option<TimestampMs>,
    pub(super) pending_auto_hide_rearm: bool,
    pub(super) pointer_over_controls: bool,
    pub(super) controls_focused: bool,
    pub(super) pending_hold: Option<PendingHold>,
    pub(super) pending_tap: Option<PendingSingleTap>,
    pub(super) last_non_zero_volume: f32,
    pub(super) last_resume_saved_ms: Option<TimestampMs>,
    pub(super) resume_applied_for_key: bool,
    pub(super) pending_resume_seek: Option<PendingResumeSeek>,
    pub(super) resume_store: Option<Box<dyn ResumePositionStore>>,
}

impl VideoControlsController {
    /// Creates a controller with `config` and `capabilities`.
    #[must_use]
    pub fn new(config: VideoControlsConfig, capabilities: VideoCapabilities) -> Self {
        Self {
            config,
            state: VideoControlsState {
                playback: VideoPlaybackSnapshot {
                    position_ms: 0, duration_ms: 0, buffered_ms: 0, volume: 1.0, playback_rate: 1.0,
                    video_width: 0, video_height: 0, state: VideoPlaybackState::Idle,
                    muted: false, looping: false, allow_background_audio: false, reserved: 0,
                },
                capabilities,
                controls_visible: true,
                spinner_visible: false,
                hold_speed_active: false,
                pre_hold_rate: 1.0,
                pip_active: false,
                pip_requested: false,
                pip_in_flight: false,
                pip_request_gen: 0,
                fullscreen_active: false,
                captions_enabled: false,
                skip_feedback: None,
                scrub: ScrubPreviewState::default(),
                media_key: String::new(),
                announcement: String::new(),
            },
            media_generation: 0, stall_started_ms: None, controls_hide_at_ms: None,
            pending_auto_hide_rearm: false, pointer_over_controls: false, controls_focused: false,
            pending_hold: None, pending_tap: None, last_non_zero_volume: 1.0,
            last_resume_saved_ms: None, resume_applied_for_key: false, pending_resume_seek: None,
            resume_store: None,
        }
    }

    /// Attaches a [`ResumePositionStore`] persistence hook.
    pub fn set_resume_store(&mut self, store: Option<Box<dyn ResumePositionStore>>) {
        self.resume_store = store;
    }

    /// Current configuration.
    #[must_use]
    #[inline]
    pub fn config(&self) -> &VideoControlsConfig { &self.config }

    /// Monotonic media generation incremented on every [`Self::set_media_key`] swap.
    #[must_use]
    #[inline]
    pub const fn media_generation(&self) -> u64 { self.media_generation }

    /// Updates runtime configuration (e.g. `reduced_motion` or `rtl` changes).
    pub fn set_config(&mut self, config: VideoControlsConfig) {
        self.config = config;
        if !self.can_auto_hide() {
            self.controls_hide_at_ms = None;
            if self.config.reduced_motion { self.state.controls_visible = true; }
        }
    }

    /// Current read-only controls UI state.
    #[must_use] #[inline] pub fn state(&self) -> &VideoControlsState { &self.state }
    /// Explicitly acknowledges completion of a pending resume seek.
    pub fn ack_resume_seek(&mut self) { self.pending_resume_seek = None; }
    /// Explicitly rejects/cancels a failed resume seek so subsequent host snapshots apply immediately.
    pub fn reject_resume_seek(&mut self) { self.pending_resume_seek = None; }

    /// Earliest monotonic timestamp (`ms`) when [`Self::tick`] needs to run next, or `None` when idle.
    #[must_use]
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let mut earliest: Option<u64> = None;
        let mut consider = |t: u64| {
            earliest = Some(match earliest { Some(cur) => cur.min(t), None => t });
        };
        if let Some(start) = self.stall_started_ms && !self.state.spinner_visible {
            consider(start.0.saturating_add(self.config.spinner_delay_ms.0));
        }
        if let Some(hold) = self.pending_hold && !hold.disarmed && !self.state.hold_speed_active {
            consider(hold.started_at_ms.saturating_add(self.config.hold_speed_delay_ms.0));
        }
        if let Some(tap) = self.pending_tap {
            consider(tap.at_ms.saturating_add(self.config.double_tap_window_ms.0));
        }
        if let Some(hide_at) = self.controls_hide_at_ms
            && self.state.controls_visible
            && self.can_auto_hide()
        {
            consider(hide_at.0);
        }
        if let Some(fb) = self.state.skip_feedback {
            consider(fb.expires_at_ms.0);
        }
        if let Some(pending) = self.pending_resume_seek {
            consider(pending.issued_at_ms.saturating_add(PENDING_RESUME_SEEK_TTL_MS));
        }
        earliest
    }

    /// Transactionally switches to a new media item: flushes the outgoing item's resume offset,
    /// increments `media_generation`, resets all per-media lifecycle/visibility/transient state,
    /// and applies any saved resume seek for the incoming `media_key`.
    pub fn set_media_key(
        &mut self,
        media_key: impl Into<String>,
        duration_ms: u64,
        now_ms: u64,
        out: &mut VideoCommandSink,
    ) -> u64 {
        if !self.state.media_key.is_empty() {
            self.flush_resume(now_ms);
        }
        if self.state.hold_speed_active {
            self.release_hold_speed(out);
        }
        self.media_generation = self.media_generation.wrapping_add(1);
        self.pending_hold = None; self.pending_tap = None; self.stall_started_ms = None;
        self.controls_hide_at_ms = None; self.pending_auto_hide_rearm = false;
        self.last_resume_saved_ms = None; self.resume_applied_for_key = false;
        self.pending_resume_seek = None;
        self.state.controls_visible = true; self.state.spinner_visible = false;
        self.state.pip_in_flight = false; self.state.pip_requested = self.state.pip_active;
        self.state.skip_feedback = None; self.state.scrub = ScrubPreviewState::default();
        self.state.announcement.clear();
        self.state.playback.state = VideoPlaybackState::Idle;
        self.state.playback.position_ms = 0; self.state.playback.buffered_ms = 0;
        self.state.playback.duration_ms = duration_ms;
        self.state.media_key = media_key.into();
        self.maybe_apply_resume(now_ms, out);
        self.media_generation
    }

    /// Applies an updated [`VideoPlaybackSnapshot`] tagged with `generation`; snapshots from an
    /// older media generation are ignored cleanly.
    pub fn sync_snapshot_for_generation(
        &mut self,
        generation: u64,
        snapshot: VideoPlaybackSnapshot,
        now_ms: u64,
        out: &mut VideoCommandSink,
    ) -> bool {
        if generation != self.media_generation {
            return false;
        }
        self.sync_snapshot(snapshot, now_ms, out);
        true
    }

    /// Applies an updated [`VideoPlaybackSnapshot`] from the video host at `now_ms`.
    pub fn sync_snapshot(
        &mut self,
        mut snapshot: VideoPlaybackSnapshot,
        now_ms: u64,
        out: &mut VideoCommandSink,
    ) {
        if snapshot.volume > 0.0 && snapshot.volume.is_finite() {
            self.last_non_zero_volume = snapshot.volume.clamp(0.0, 1.0);
        }
        // Bounded pending resume seek guard: clears on arrival OR after PENDING_RESUME_SEEK_TTL_MS.
        if let Some(pending) = self.pending_resume_seek {
            let expired = now_ms.saturating_sub(pending.issued_at_ms) >= PENDING_RESUME_SEEK_TTL_MS;
            let reached = snapshot.position_ms.abs_diff(pending.target_ms) <= 1_500
                || snapshot.position_ms >= pending.target_ms;
            if reached || expired {
                self.pending_resume_seek = None;
            } else {
                snapshot.position_ms = pending.target_ms;
            }
        }
        if self.state.scrub.dragging && snapshot.duration_ms != self.state.playback.duration_ms {
            self.state.scrub.preview_ms = VideoDurationMs(
                ((snapshot.duration_ms as f64) * f64::from(self.state.scrub.ratio)).round() as u64,
            );
        }
        let prev_state = self.state.playback.state;
        self.state.playback = snapshot;

        if snapshot.state != VideoPlaybackState::Playing {
            if let Some(ref mut hold) = self.pending_hold {
                hold.disarmed = true;
            }
            if self.state.hold_speed_active {
                self.release_hold_speed(out);
            }
        }

        let is_stalled = matches!(
            snapshot.state,
            VideoPlaybackState::Loading | VideoPlaybackState::Buffering
        );
        if is_stalled {
            let start = *self.stall_started_ms.get_or_insert(TimestampMs(now_ms));
            if now_ms.saturating_sub(start.0) >= self.config.spinner_delay_ms.0 {
                self.state.spinner_visible = true;
            }
        } else {
            self.stall_started_ms = None;
            self.state.spinner_visible = false;
        }

        if snapshot.duration_ms > 0 && !self.resume_applied_for_key {
            self.maybe_apply_resume(now_ms, out);
        }

        match snapshot.state {
            VideoPlaybackState::Ended => {
                self.clear_resume();
                self.state.controls_visible = true;
                self.controls_hide_at_ms = None;
            }
            VideoPlaybackState::Paused => {
                self.persist_resume_if_worthy(
                    self.state.playback.position_ms,
                    snapshot.duration_ms,
                    now_ms,
                    true,
                );
                self.state.controls_visible = true;
                self.controls_hide_at_ms = None;
            }
            VideoPlaybackState::Playing => {
                if self.pending_resume_seek.is_none() {
                    self.persist_resume_if_worthy(
                        self.state.playback.position_ms,
                        snapshot.duration_ms,
                        now_ms,
                        false,
                    );
                }
                if prev_state != VideoPlaybackState::Playing
                    || (self.state.controls_visible && self.controls_hide_at_ms.is_none())
                {
                    self.schedule_auto_hide(now_ms);
                }
            }
            _ => {}
        }
    }

    /// Saves the current resume position immediately (call on view detach / app background).
    pub fn flush_resume(&mut self, now_ms: u64) {
        if self.pending_resume_seek.is_some() { return; }
        self.persist_resume_if_worthy(
            self.state.playback.position_ms,
            self.state.playback.duration_ms,
            now_ms,
            true,
        );
    }

    /// Advances time-based transitions (Doherty spinner delay, hold-for-2× engagement, single-tap
    /// commit, skip HUD expiry, pending-seek TTL, and controls auto-hide).
    pub fn tick(&mut self, now_ms: u64, out: &mut VideoCommandSink) {
        if self.pending_auto_hide_rearm {
            self.pending_auto_hide_rearm = false;
            self.schedule_auto_hide(now_ms);
        }
        if let Some(pending) = self.pending_resume_seek
            && now_ms.saturating_sub(pending.issued_at_ms) >= PENDING_RESUME_SEEK_TTL_MS
        {
            self.pending_resume_seek = None;
        }
        if let Some(start) = self.stall_started_ms
            && !self.state.spinner_visible
            && now_ms.saturating_sub(start.0) >= self.config.spinner_delay_ms.0
        {
            self.state.spinner_visible = true;
            self.announce("Buffering");
        }
        if let Some(ref mut hold) = self.pending_hold
            && !hold.disarmed
            && !self.state.hold_speed_active
            && now_ms.saturating_sub(hold.started_at_ms) >= self.config.hold_speed_delay_ms.0
        {
            hold.disarmed = true;
            self.pending_tap = None;
            self.engage_hold_speed(out);
        }
        if let Some(tap) = self.pending_tap
            && now_ms.saturating_sub(tap.at_ms) >= self.config.double_tap_window_ms.0
        {
            self.pending_tap = None;
            self.toggle_controls_visibility(now_ms);
        }
        if let Some(fb) = self.state.skip_feedback && now_ms >= fb.expires_at_ms.0 {
            self.state.skip_feedback = None;
        }
        if let Some(hide_at) = self.controls_hide_at_ms && now_ms >= hide_at.0 {
            self.controls_hide_at_ms = None;
            if self.can_auto_hide() {
                self.state.controls_visible = false;
            }
        }
    }

    #[inline]
    pub(super) fn announce(&mut self, msg: &str) {
        self.state.announcement.clear();
        self.state.announcement.push_str(msg);
    }

    #[inline]
    pub(super) fn can_auto_hide(&self) -> bool {
        self.state.playback.state == VideoPlaybackState::Playing
            && !self.state.scrub.dragging && !self.state.scrub.hovering
            && !self.pointer_over_controls && !self.controls_focused && !self.config.reduced_motion
    }

    pub(super) fn reveal_controls(&mut self, now_ms: u64) {
        self.state.controls_visible = true;
        self.schedule_auto_hide(now_ms);
    }

    pub(super) fn toggle_controls_visibility(&mut self, now_ms: u64) {
        if self.state.controls_visible && self.can_auto_hide() {
            self.state.controls_visible = false;
            self.controls_hide_at_ms = None;
        } else {
            self.reveal_controls(now_ms);
        }
    }

    pub(super) fn schedule_auto_hide(&mut self, now_ms: u64) {
        self.pending_auto_hide_rearm = false;
        self.controls_hide_at_ms = if self.can_auto_hide() && self.config.controls_auto_hide_ms.0 > 0 {
            Some(TimestampMs(now_ms.saturating_add(self.config.controls_auto_hide_ms.0)))
        } else { None };
    }

    pub(super) fn maybe_apply_resume(&mut self, now_ms: u64, out: &mut VideoCommandSink) {
        if self.resume_applied_for_key || self.state.media_key.is_empty() || self.state.playback.duration_ms == 0 { return; }
        self.resume_applied_for_key = true;
        let Some(saved) = self.resume_store.as_deref().and_then(|s| s.load(&self.state.media_key)) else { return };
        let upper = self.state.playback.duration_ms.saturating_sub(self.config.resume_end_margin_ms.0);
        if saved >= self.config.resume_min_position_ms.0 && saved < upper {
            self.state.playback.position_ms = saved;
            self.pending_resume_seek = Some(PendingResumeSeek { target_ms: saved, issued_at_ms: now_ms });
            out.push(VideoControlCommand::SeekMs(saved));
        }
    }

    pub(super) fn persist_resume_if_worthy(&mut self, pos_ms: u64, dur_ms: u64, now_ms: u64, force: bool) {
        if self.state.media_key.is_empty() || dur_ms == 0 { return; }
        let Some(store) = self.resume_store.as_deref() else { return };
        if pos_ms >= dur_ms.saturating_sub(self.config.resume_end_margin_ms.0) {
            store.clear(&self.state.media_key);
            self.last_resume_saved_ms = Some(TimestampMs(now_ms));
            return;
        }
        if pos_ms < self.config.resume_min_position_ms.0 { return; }
        if !force && self.last_resume_saved_ms.is_some_and(|p| now_ms.saturating_sub(p.0) < self.config.resume_save_interval_ms.0) {
            return;
        }
        store.save(&self.state.media_key, pos_ms);
        self.last_resume_saved_ms = Some(TimestampMs(now_ms));
    }

    pub(super) fn clear_resume(&mut self) {
        if !self.state.media_key.is_empty() && let Some(store) = self.resume_store.as_deref() {
            store.clear(&self.state.media_key);
        }
    }
}
