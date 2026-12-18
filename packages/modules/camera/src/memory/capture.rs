//! Capture on the in-memory camera: photos, snapshots, recordings, and video effects.


use nativeview_host_services::ServiceError;

use crate::spec::{
    CameraPosition, CameraReactionKind, CameraVideoEffectKind, CameraVideoEffectsState,
    CapturedPhoto, PhotoCaptureFormat, PhotoCaptureOptions, RecordedVideo, RecordingOptions,
    SnapshotOptions,
};

use super::fixtures::{build_memory_photo, build_memory_snapshot};
use super::session::snapshot_memory_video_effects;
use super::MemoryCameraBackend;

impl MemoryCameraBackend {
    /// Takes a photo with fake image data. Fails with `InvalidArg` if `opts.quality` is above
    /// `100`, and with `Unsupported` for RAW formats the camera cannot capture.
    pub fn take_photo(
        &self,
        session_id: u32,
        opts: PhotoCaptureOptions,
    ) -> Result<CapturedPhoto, ServiceError> {
        if opts.quality > 100 {
            return Err(ServiceError::InvalidArg("photo quality must be <= 100".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get(&session_id).ok_or(ServiceError::NotFound)?;
        let dev_raw = st
            .devices
            .iter()
            .find(|d| d.id == sess.device_id)
            .is_some_and(|d| d.supports_raw);
        if matches!(
            opts.format,
            PhotoCaptureFormat::RawDng
                | PhotoCaptureFormat::AppleProRaw
                | PhotoCaptureFormat::RawPlusJpeg
        ) && !(st.capabilities.supports_raw && dev_raw)
        {
            return Err(ServiceError::Unsupported);
        }
        let width = sess.photo_width;
        let height = sess.photo_height;
        let iso = sess.manual_iso.unwrap_or(100.0);
        let exposure_duration_ns = sess.manual_exposure_duration_ns.unwrap_or(8_333_333);
        st.photo_seq += 1;
        let seq = st.photo_seq;
        Ok(build_memory_photo(
            opts,
            width,
            height,
            iso,
            exposure_duration_ns,
            seq,
        ))
    }

    /// Grabs a still image of the live preview. Fails with `InvalidArg` unless the session is
    /// active.
    pub fn take_snapshot(
        &self,
        session_id: u32,
        opts: SnapshotOptions,
    ) -> Result<CapturedPhoto, ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get(&session_id).ok_or(ServiceError::NotFound)?;
        if !sess.active {
            return Err(ServiceError::InvalidArg(
                "camera session is not active".into(),
            ));
        }
        let width = sess.width;
        let height = sess.height;
        let dev = st.devices.iter().find(|d| d.id == sess.device_id);
        let orientation_deg = dev.map_or(0, |d| d.sensor_orientation_deg);
        let is_mirrored = dev.is_some_and(|d| d.position == CameraPosition::Front);
        st.photo_seq += 1;
        let seq = st.photo_seq;
        build_memory_snapshot(opts, width, height, orientation_deg, is_mirrored, seq)
    }

    /// Starts a video recording to `opts.output_path`. Fails with `InvalidArg` if the path is empty
    /// or a recording is already running.
    pub fn start_recording(
        &self,
        session_id: u32,
        opts: RecordingOptions,
    ) -> Result<(), ServiceError> {
        if opts.output_path.is_empty() {
            return Err(ServiceError::InvalidArg("recording output_path is empty".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        if sess.recording_path.is_some() {
            return Err(ServiceError::InvalidArg("recording already active".into()));
        }
        sess.recording_path = Some(opts.output_path);
        sess.recording_paused = false;
        sess.recording_audio = opts.enable_audio;
        Ok(())
    }

    /// Pauses the running recording.
    pub fn pause_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        self.set_recording_paused(session_id, true)
    }

    /// Resumes a paused recording.
    pub fn resume_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        self.set_recording_paused(session_id, false)
    }

    /// Stops the recording and returns fixed fake results (`1_000` ms, `65_536` bytes). Fails with
    /// `InvalidArg` if nothing is recording.
    pub fn stop_recording(&self, session_id: u32) -> Result<RecordedVideo, ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get_mut(&session_id).ok_or(ServiceError::NotFound)?;
        let file_path = sess
            .recording_path
            .take()
            .ok_or_else(|| ServiceError::InvalidArg("no active recording".into()))?;
        sess.recording_paused = false;
        Ok(RecordedVideo {
            file_path,
            duration_ms: 1_000,
            bytes_written: 65_536,
            width: sess.width,
            height: sess.height,
            has_audio: sess.recording_audio,
        })
    }

    /// Returns the current state of the video effects of a session.
    pub fn get_video_effects(&self, session_id: u32) -> Result<CameraVideoEffectsState, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(snapshot_memory_video_effects(&st, session_id)?.1)
    }

    /// Turns one video effect on or off, e.g. `Portrait`.
    pub fn set_video_effect_enabled(
        &self,
        session_id: u32,
        effect: CameraVideoEffectKind,
        enabled: bool,
    ) -> Result<(), ServiceError> {
        self.mutate_video_effects(session_id, |fx| {
            match effect {
                CameraVideoEffectKind::CenterStage => fx.center_stage_enabled = enabled,
                CameraVideoEffectKind::Portrait => fx.portrait_enabled = enabled,
                CameraVideoEffectKind::StudioLight => fx.studio_light_enabled = enabled,
                CameraVideoEffectKind::BackgroundReplacement => fx.background_replacement_enabled = enabled,
                CameraVideoEffectKind::Reactions => fx.reactions_enabled = enabled,
                CameraVideoEffectKind::ReactionGestures => fx.reaction_gestures_enabled = enabled,
            }
            Ok(())
        })
    }

    /// Sets the strength of `Portrait` (aperture, clamped to its range) or `StudioLight` (`0.0` to
    /// `1.0`). Other effects fail with `Unsupported`; non-finite values with `InvalidArg`.
    pub fn set_video_effect_intensity(
        &self,
        session_id: u32,
        effect: CameraVideoEffectKind,
        value: f32,
    ) -> Result<(), ServiceError> {
        if !value.is_finite() {
            return Err(ServiceError::InvalidArg("intensity must be finite".into()));
        }
        self.mutate_video_effects(session_id, |fx| match effect {
            CameraVideoEffectKind::Portrait => {
                fx.portrait_aperture = value.clamp(fx.portrait_aperture_min, fx.portrait_aperture_max);
                Ok(())
            }
            CameraVideoEffectKind::StudioLight => {
                fx.studio_light_intensity = value.clamp(0.0, 1.0);
                Ok(())
            }
            _ => Err(ServiceError::Unsupported),
        })
    }

    /// Sets the image shown behind the person when background replacement is on, e.g.
    /// `https://example.com/bg.jpg`.
    pub fn set_background_replacement_url(&self, session_id: u32, url: &str) -> Result<(), ServiceError> {
        self.mutate_video_effects(session_id, |fx| {
            fx.background_replacement_url = url.to_owned();
            Ok(())
        })
    }

    /// Triggers a video reaction such as a thumbs up. Fails with `InvalidArg` unless the session is
    /// active, and with `Unsupported` if reactions are turned off.
    pub fn perform_reaction(
        &self,
        session_id: u32,
        reaction: CameraReactionKind,
    ) -> Result<(), ServiceError> {
        if session_id == 0 {
            return Err(ServiceError::InvalidArg("session_id must be non-zero".into()));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sess = st.sessions.get(&session_id).ok_or(ServiceError::NotFound)?;
        if !sess.active {
            return Err(ServiceError::InvalidArg("camera session is not active".into()));
        }
        if !st.video_effects.reactions_enabled {
            return Err(ServiceError::Unsupported);
        }
        st.last_reaction = Some(reaction);
        Ok(())
    }

    /// Pretends to open the system video-effects panel and counts the call; see
    /// `system_effects_ui_opens`.
    pub fn show_system_video_effects_ui(&self) -> Result<(), ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.system_effects_ui_opens += 1;
        Ok(())
    }
}
