//! Deterministic media lifecycle simulation hooks for [`MemoryVideo`].

use nativeview_abi::{lock_unpoison, NvModStatus};

use crate::spec::{
    emit_video_ended, emit_video_error, emit_video_progress, emit_video_ready,
    emit_video_state_changed, VideoPlaybackState,
};
use crate::VideoEvent;

use super::MemoryVideo;

impl MemoryVideo {
    /// Simulates media metadata becoming ready for `session_id` and emits `ready` + `state_changed`.
    pub fn simulate_ready(
        &self,
        session_id: u32,
        duration_ms: u64,
        width: u32,
        height: u32,
    ) -> Result<(), NvModStatus> {
        let (owner, sink, next_state) = {
            let mut guard = lock_unpoison(&self.inner);
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            s.snapshot.duration_ms = duration_ms;
            s.snapshot.video_width = width;
            s.snapshot.video_height = height;
            let next_state = if s.autoplay {
                VideoPlaybackState::Playing
            } else {
                VideoPlaybackState::Ready
            };
            s.snapshot.state = next_state;
            let owner = s.owner_surface;
            guard.recorded_events.push((
                owner,
                VideoEvent::Ready { session_id, duration_ms, width, height },
            ));
            guard.recorded_events.push((
                owner,
                VideoEvent::StateChanged { session_id, state: next_state },
            ));
            (owner, guard.sink, next_state)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_ready(sink, owner, session_id, duration_ms, width, height);
            let _ = emit_video_state_changed(sink, owner, session_id, next_state);
        }
        Ok(())
    }

    /// Simulates a periodic progress tick (no-op returning `Ok(false)` if `progress_interval_ms == 0`).
    pub fn simulate_progress(
        &self,
        session_id: u32,
        position_ms: u64,
        buffered_ms: u64,
    ) -> Result<bool, NvModStatus> {
        let (owner, sink, duration_ms) = {
            let mut guard = lock_unpoison(&self.inner);
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            s.snapshot.position_ms = position_ms;
            s.snapshot.buffered_ms = buffered_ms;
            if s.progress_interval_ms.0 == 0 {
                return Ok(false);
            }
            let owner = s.owner_surface;
            let dur = s.snapshot.duration_ms;
            guard.recorded_events.push((
                owner,
                VideoEvent::Progress {
                    session_id,
                    position_ms,
                    duration_ms: dur,
                    buffered_ms,
                },
            ));
            (owner, guard.sink, dur)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_progress(sink, owner, session_id, position_ms, duration_ms, buffered_ms);
        }
        Ok(true)
    }

    /// Simulates end-of-item playback, looping to 0 if `looping == true`, else transitioning to `Ended`.
    pub fn simulate_ended(&self, session_id: u32) -> Result<(), NvModStatus> {
        let (owner, sink, state_transition) = {
            let mut guard = lock_unpoison(&self.inner);
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            let owner = s.owner_surface;
            let state_transition = if s.snapshot.looping {
                s.snapshot.position_ms = 0;
                s.snapshot.state = VideoPlaybackState::Playing;
                None
            } else {
                s.snapshot.state = VideoPlaybackState::Ended;
                Some(VideoPlaybackState::Ended)
            };
            guard
                .recorded_events
                .push((owner, VideoEvent::Ended { session_id }));
            if let Some(st) = state_transition {
                guard.recorded_events.push((
                    owner,
                    VideoEvent::StateChanged { session_id, state: st },
                ));
            }
            (owner, guard.sink, state_transition)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_ended(sink, owner, session_id);
            if let Some(st) = state_transition {
                let _ = emit_video_state_changed(sink, owner, session_id, st);
            }
        }
        Ok(())
    }

    /// Simulates a playback error, transitioning to `Failed` and emitting `error` + `state_changed`.
    pub fn simulate_error(
        &self,
        session_id: u32,
        code: i32,
        message: impl Into<String>,
    ) -> Result<(), NvModStatus> {
        let msg = message.into();
        let (owner, sink) = {
            let mut guard = lock_unpoison(&self.inner);
            let Some(s) = guard.sessions.get_mut(&session_id) else {
                return Err(NvModStatus::NotFound);
            };
            s.snapshot.state = VideoPlaybackState::Failed;
            let owner = s.owner_surface;
            guard.recorded_events.push((
                owner,
                VideoEvent::Error { session_id, code, message: msg.clone() },
            ));
            guard.recorded_events.push((
                owner,
                VideoEvent::StateChanged { session_id, state: VideoPlaybackState::Failed },
            ));
            (owner, guard.sink)
        };
        if !owner.is_null() && let Some(sink) = sink {
            let _ = emit_video_error(sink, owner, session_id, code, &msg);
            let _ = emit_video_state_changed(sink, owner, session_id, VideoPlaybackState::Failed);
        }
        Ok(())
    }
}
