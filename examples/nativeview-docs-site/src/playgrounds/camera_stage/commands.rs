//! Typed [`StageCommand`] dispatch for [`super::rig::Camera`] with truthful user-visible feedback
//! for every pre-permission, busy, out-of-bounds, and host-error state.

use nativeview_docs::state::StageCommand;

use super::model::{CaptureMode, Phase};
use super::rig::Camera;

impl Camera {
    /// Applies a typed [`StageCommand`] from a docs action strip and returns user-visible feedback.
    pub(super) fn apply_command(&self, cmd: &StageCommand) -> Option<String> {
        let val = cmd.value.as_deref().unwrap_or_default();
        match cmd.action.as_str() {
            "camera.enable" => {
                if self.stage().with(|s| s.is_live()) {
                    Some("Camera already active".to_owned())
                } else if self.stage().with(|s| s.phase == Phase::Requesting) {
                    Some("Waiting for camera permission…".to_owned())
                } else {
                    self.enable();
                    Some("Enabling camera…".to_owned())
                }
            }
            "camera.stop" => {
                self.stop();
                Some("Camera stopped".to_owned())
            }
            "camera.mode" => {
                let mode = if val.eq_ignore_ascii_case("video") {
                    CaptureMode::Video
                } else {
                    CaptureMode::Photo
                };
                self.set_capture_mode(mode);
                Some(if mode == CaptureMode::Video { "Video mode" } else { "Photo mode" }.to_owned())
            }
            "camera.shoot" => match self
                .stage()
                .with(|s| (s.phase, s.is_live(), s.shooting || s.switching || s.stopping_recording))
            {
                (Phase::Requesting, _, _) => Some("Waiting for camera permission…".to_owned()),
                (_, true, true) => Some("Capture already in progress".to_owned()),
                (_, true, false) => {
                    self.shoot();
                    Some("Capturing photo…".to_owned())
                }
                (_, false, _) => {
                    self.enable();
                    Some("Enable camera to shoot".to_owned())
                }
            },
            "camera.record" => {
                self.set_capture_mode(CaptureMode::Video);
                match self
                    .stage()
                    .with(|s| (s.is_live(), s.recording, s.stopping_recording, s.switching || s.shooting))
                {
                    (false, _, _, _) => Some("Video mode ready (enable camera)".to_owned()),
                    (true, _, true, _) => Some("Stopping recording…".to_owned()),
                    (true, _, false, true) => Some("Camera busy".to_owned()),
                    (true, was_rec, false, false) => {
                        self.toggle_recording();
                        Some(if was_rec { "Stopping recording…" } else { "Recording video…" }.to_owned())
                    }
                }
            }
            "camera.zoom" => {
                let target = val.trim_end_matches(['x', '×', 'X']).parse::<f32>().unwrap_or(2.0);
                match self.try_set_zoom(target) {
                    Ok(applied) => Some(format!("Zoom {}×", (applied * 10.0).round() / 10.0)),
                    Err(msg) => Some(msg),
                }
            }
            "camera.exposure" => {
                let ev = val.parse::<f32>().unwrap_or(0.0);
                match self.try_set_exposure_bias(ev) {
                    Ok(applied) => Some(format!("Exposure {applied:+.1} EV")),
                    Err(msg) => Some(msg),
                }
            }
            "camera.focus" => match self.try_focus_at(0.5, 0.5) {
                Ok((x, y)) => Some(format!("Focused center ({x:.1}, {y:.1})")),
                Err(msg) => Some(msg),
            },
            "camera.torch" => {
                if self.stage().with(|s| s.is_live() && s.torch_supported) {
                    self.toggle_torch();
                    Some(if self.stage().with(|s| s.torch_on) { "Torch on" } else { "Torch off" }.to_owned())
                } else {
                    Some("Torch requires a live torch-capable camera".to_owned())
                }
            }
            "camera.switch" => {
                let check = self.stage().with(|s| {
                    if s.session == 0 {
                        Err("Enable camera first")
                    } else if s.next_device().is_none() {
                        Err("Only one camera available")
                    } else if s.switching || s.shooting || s.recording || s.stopping_recording {
                        Err("Camera busy")
                    } else {
                        Ok(())
                    }
                });
                match check {
                    Ok(()) => {
                        self.switch_device();
                        Some("Switching camera…".to_owned())
                    }
                    Err(msg) => Some(msg.to_owned()),
                }
            }
            "camera.device" => {
                let Ok(idx) = val.parse::<usize>() else { return None };
                let check = self.stage().with(|s| {
                    if s.devices.is_empty() && s.session == 0 {
                        Err("Enable camera first")
                    } else if idx >= s.devices.len() {
                        Err("Camera device not available")
                    } else if s.switching || s.shooting || s.recording || s.stopping_recording {
                        Err("Camera busy")
                    } else {
                        Ok(idx == s.device)
                    }
                });
                match check {
                    Ok(already) => {
                        if !already {
                            self.select_device(idx);
                        }
                        Some(format!("Selected camera #{}", idx + 1))
                    }
                    Err(msg) => Some(msg.to_owned()),
                }
            }
            _ => None,
        }
    }
}
