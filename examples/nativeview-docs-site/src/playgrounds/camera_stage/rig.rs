//! Drives the host camera through `DirectCameraClient`: the browser's `getUserMedia` leaf on the
//! web, the OS camera on native hosts. Async completions arrive as `Send` callbacks, so the stage
//! lives in a [`SharedSignal`]. Clients are lent per action (`DirectHostHandle::client`); a
//! completion runs on the UI thread in the app's root scope and connects again from there.
//!
//! Every user action that replaces the conversation (Enable, Stop, Switch, a host rebind) bumps
//! an epoch. A superseded answer is not shown; a session it opened is closed at once, so a Stop
//! or a page change during "Connecting…" never leaves the camera running. A host rebind drops
//! pending answers with the old env (its sessions close with it); the stage then reads Stopped.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use nativeview_abi::NvModStatus;
use nativeview_app::{DirectClientRef, DirectHostHandle, use_direct_host};
use nativeview_camera::{
    CameraFlashMode, CameraPosition, CameraSessionConfig, CameraTorchMode, CapturedPhoto,
    DirectCameraClient, PhotoCaptureFormat, PhotoCaptureOptions, RecordedVideo, RecordingOptions,
};
use nativeview_docs::state::StageCommand;
use nativeview_reactive::SharedSignal;

use super::model::{Blocker, CaptureMode, Phase, Photo, Stage, VideoClip};

fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.performance())
            .map_or_else(js_sys::Date::now, |p| p.now())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
    }
}

fn recording_output_path() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        "nv-docs-camera-clip.webm".to_owned()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::temp_dir()
            .join("nv-docs-camera-clip.mp4")
            .to_string_lossy()
            .into_owned()
    }
}

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;

/// State shared by the UI handle and every in-flight continuation.
#[derive(Clone)]
struct Shared {
    stage: SharedSignal<Stage>,
    epoch: Arc<AtomicU64>,
    /// Set on unmount: photos that arrive later are released instead of shown.
    released: Arc<AtomicBool>,
}

impl Shared {
    fn photo_taken(&self, res: Result<CapturedPhoto, NvModStatus>, started_ms: f64) {
        let elapsed = (now_ms() - started_ms).max(0.0).round() as u32;
        let photo = res.map(|p| Photo::from_captured(&p, "JPEG"));
        if self.released.load(Ordering::Acquire) {
            if let Ok(late) = &photo {
                late.release();
            }
            return;
        }
        if let Some(evicted) = self.stage.with_mut(|s| s.shot_with_latency(photo, Some(elapsed))) {
            evicted.release();
        }
    }

    fn video_stopped(&self, res: Result<RecordedVideo, NvModStatus>, started_ms: f64) {
        let elapsed = (now_ms() - started_ms).max(0.0).round() as u32;
        if self.released.load(Ordering::Acquire) {
            return;
        }
        let clip = res.map(|v| VideoClip::from_recorded(&v));
        self.stage.with_mut(|s| s.video_finished(clip, Some(elapsed)));
    }
}

/// UI-side handle: connects a client through the surface's [`DirectHostHandle`] per action.
#[derive(Clone)]
pub(super) struct Camera {
    host: DirectHostHandle,
    shared: Shared,
}

/// One step of a conversation on the UI thread: the window's host plus the shared state.
struct Rig {
    host: DirectHostHandle,
    shared: Shared,
}

impl Camera {
    pub(super) fn new(host: DirectHostHandle) -> Self {
        let shared = Shared {
            stage: SharedSignal::new(Stage::default()),
            epoch: Arc::new(AtomicU64::new(0)),
            released: Arc::new(AtomicBool::new(false)),
        };
        Self { host, shared }
    }

    pub(super) fn stage(&self) -> &SharedSignal<Stage> {
        &self.shared.stage
    }

    fn client(&self) -> Option<DirectClientRef<'_, DirectCameraClient>> {
        self.host.client::<DirectCameraClient>()
    }

    fn rig(&self) -> Rig {
        Rig { host: self.host.clone(), shared: self.shared.clone() }
    }

    /// Answers to requests started before this point are no longer shown.
    fn supersede(&self) {
        self.shared.epoch.fetch_add(1, Ordering::AcqRel);
    }

    fn close_session(&self) {
        let session = self.stage().with(|s| s.session);
        if session != 0
            && let Some(client) = self.client()
        {
            let _ = client.close_session(session);
        }
    }

    /// "Enable camera" / Retry: permission, devices, then a session on the preferred camera.
    pub(super) fn enable(&self) {
        self.supersede();
        self.stage().with_mut(Stage::begin_request);
        self.rig().request_permission();
    }

    /// Stop: closes the session and returns to the demo viewfinder.
    pub(super) fn stop(&self) {
        self.supersede();
        self.close_session();
        self.stage().with_mut(Stage::stopped);
    }

    /// Unmount: stop and release every retained photo's host resource.
    pub(super) fn release(&self) {
        self.shared.released.store(true, Ordering::Release);
        self.stop();
        let photos = self.stage().with_mut(|s| {
            let mut out = Vec::new();
            if let Some(photo) = s.photo.take() {
                out.push(photo);
            }
            out.append(&mut s.previous_photos);
            out
        });
        for photo in photos {
            photo.release();
        }
    }

    /// The surface's host env changed: the old host closed its sessions and dropped their
    /// pending answers, so a running or starting camera reads Stopped.
    pub(super) fn host_rebound(&self) {
        self.supersede();
        self.stage().with_mut(|s| {
            if matches!(s.phase, Phase::Requesting | Phase::Live) {
                s.stopped();
            }
        });
    }

    /// The host reports the session gone. `close` releases a session the host only paused
    /// (page hidden, interruption, error) so its tracks stop; a `Closed` one needs nothing.
    pub(super) fn session_lost(&self, note: Option<String>, close: bool) {
        self.supersede();
        if close {
            self.close_session();
        }
        self.stage().with_mut(|s| {
            s.stopped();
            s.note = note;
        });
    }

    /// Moves the live session to the next camera (`configure_session` keeps the preview bound).
    pub(super) fn switch_device(&self) {
        let next = self.stage().with(Stage::next_device);
        if let Some(next) = next {
            self.select_device(next);
        }
    }

    /// Selects camera `target` by index (`configure_session` keeps the live preview bound).
    pub(super) fn select_device(&self, target: usize) {
        let (session, cur, len, busy) = self.stage().with(|s| {
            (s.session, s.device, s.devices.len(), s.switching || s.shooting || s.recording)
        });
        if target >= len || target == cur || busy {
            return;
        }
        if session == 0 {
            self.stage().with_mut(|s| s.device = target);
            return;
        }
        self.supersede();
        self.stage().with_mut(|s| {
            s.note = None;
            s.switching = true;
        });
        self.rig().configure(session, target);
    }

    pub(super) fn set_zoom(&self, zoom: f32) {
        let (session, clamped) = self.stage().with(|s| {
            let z = s
                .current()
                .map_or(zoom.max(1.0), |d| zoom.clamp(d.min_zoom, d.max_zoom));
            (s.session, z)
        });
        let Some(client) = self.client().filter(|_| session != 0) else {
            self.stage().with_mut(|s| s.zoom = clamped);
            return;
        };
        match client.set_zoom(session, clamped) {
            Ok(()) => self.stage().with_mut(|s| {
                s.zoom = clamped;
                s.note = None;
            }),
            Err(status) => self.stage().with_mut(|s| s.note = Some(format!("Zoom failed: {status:?}"))),
        }
    }

    pub(super) fn set_exposure_bias(&self, ev: f32) {
        let (session, clamped) = self.stage().with(|s| {
            let v = s
                .current()
                .filter(|d| d.max_exposure_bias > d.min_exposure_bias)
                .map_or(ev.clamp(-2.0, 2.0), |d| ev.clamp(d.min_exposure_bias, d.max_exposure_bias));
            (s.session, v)
        });
        let Some(client) = self.client().filter(|_| session != 0) else {
            self.stage().with_mut(|s| s.exposure_ev = clamped);
            return;
        };
        match client.set_exposure_bias(session, clamped) {
            Ok(()) => self.stage().with_mut(|s| {
                s.exposure_ev = clamped;
                s.note = None;
            }),
            Err(status) => self.stage().with_mut(|s| s.note = Some(format!("Exposure failed: {status:?}"))),
        }
    }

    pub(super) fn focus_at(&self, x: f32, y: f32) {
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        let session = self.stage().with(|s| s.session);
        let Some(client) = self.client().filter(|_| session != 0) else {
            self.stage().with_mut(|s| s.focus_point = Some((x, y)));
            return;
        };
        match client.focus_point(session, x, y) {
            Ok(()) => self.stage().with_mut(|s| {
                s.focus_point = Some((x, y));
                s.note = None;
            }),
            Err(status) => self.stage().with_mut(|s| s.note = Some(format!("Focus failed: {status:?}"))),
        }
    }

    pub(super) fn set_capture_mode(&self, mode: CaptureMode) {
        self.stage().with_mut(|s| {
            s.capture_mode = mode;
            s.note = None;
        });
    }

    pub(super) fn toggle_torch(&self) {
        let (session, on) = self.stage().with(|s| (s.session, !s.torch_on));
        let Some(client) = self.client().filter(|_| session != 0) else { return };
        let mode = if on { CameraTorchMode::On } else { CameraTorchMode::Off };
        match client.set_torch(session, mode) {
            Ok(()) => self.stage().with_mut(|s| s.torch_on = on),
            Err(status) => self.stage().with_mut(|s| s.note = Some(format!("Torch failed: {status:?}"))),
        }
    }

    /// Starts or stops video recording on the live session.
    pub(super) fn toggle_recording(&self) {
        let (session, recording, busy) = self
            .stage()
            .with(|s| (s.session, s.recording, s.switching || s.shooting));
        if session == 0 || busy {
            return;
        }
        let Some(client) = self.client() else { return };
        let shared = self.shared.clone();
        if recording {
            let started_ms = now_ms();
            let _ = client.stop_recording(
                session,
                Box::new(move |res| shared.video_stopped(res, started_ms)),
            );
        } else {
            let opts = RecordingOptions {
                output_path: recording_output_path(),
                enable_audio: false,
                max_duration_ms: 30_000,
                max_file_size_bytes: 0,
                video_bitrate_bps: 0,
            };
            self.stage().with_mut(|s| {
                s.recording = true;
                s.note = None;
            });
            let _ = client.start_recording(
                session,
                opts,
                Box::new(move |res| {
                    if let Err(status) = res {
                        shared.stage.with_mut(|s| {
                            s.recording = false;
                            s.note = Some(format!("Record failed: {status:?}"));
                        });
                    }
                }),
            );
        }
    }

    /// Shutter: a full-resolution JPEG still from the live session. A shot is not part of the
    /// session conversation: Stop cancels it on the host, unmount releases a late result.
    pub(super) fn shoot(&self) {
        let (session, busy) = self.stage().with(|s| (s.session, s.shooting || s.switching));
        if session == 0 || busy {
            return;
        }
        let Some(client) = self.client() else { return };
        self.stage().with_mut(|s| s.shooting = true);
        let opts = PhotoCaptureOptions {
            flash: CameraFlashMode::Off,
            quality: 92,
            enable_hdr: false,
            enable_shutter_sound: true,
            output_path: None,
            format: PhotoCaptureFormat::Jpeg,
            preserve_exif: true,
        };
        let started_ms = now_ms();
        let shared = self.shared.clone();
        let _ = client.take_photo(
            session,
            opts,
            Box::new(move |res| shared.photo_taken(res, started_ms)),
        );
    }

    /// Applies a typed [`StageCommand`] from a docs action strip and returns user-visible feedback.
    pub(super) fn apply_command(&self, cmd: &StageCommand) -> Option<String> {
        let val = cmd.value.as_deref().unwrap_or_default();
        match cmd.action.as_str() {
            "camera.enable" => {
                self.enable();
                Some("Enabling camera…".to_owned())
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
                Some(match mode {
                    CaptureMode::Photo => "Photo mode".to_owned(),
                    CaptureMode::Video => "Video mode".to_owned(),
                })
            }
            "camera.shoot" => {
                if self.stage().with(Stage::is_live) {
                    self.shoot();
                    Some("Capturing photo…".to_owned())
                } else {
                    self.enable();
                    Some("Enable camera to shoot".to_owned())
                }
            }
            "camera.record" => {
                self.set_capture_mode(CaptureMode::Video);
                if self.stage().with(Stage::is_live) {
                    let was_rec = self.stage().with(|s| s.recording);
                    self.toggle_recording();
                    Some(if was_rec { "Stopping recording…" } else { "Recording video…" }.to_owned())
                } else {
                    Some("Video mode ready (enable camera)".to_owned())
                }
            }
            "camera.zoom" => {
                let target = val.trim_end_matches(['x', '×', 'X']).parse::<f32>().unwrap_or(2.0);
                self.set_zoom(target);
                let applied = self.stage().with(|s| s.zoom);
                Some(format!("Zoom {}×", (applied * 10.0).round() / 10.0))
            }
            "camera.exposure" => {
                let ev = val.parse::<f32>().unwrap_or(0.0);
                self.set_exposure_bias(ev);
                let applied = self.stage().with(|s| s.exposure_ev);
                Some(format!("Exposure {applied:+.1} EV"))
            }
            "camera.focus" => {
                self.focus_at(0.5, 0.5);
                Some("Focused center (0.5, 0.5)".to_owned())
            }
            "camera.torch" => {
                if self.stage().with(|s| s.is_live() && s.torch_supported) {
                    self.toggle_torch();
                    let on = self.stage().with(|s| s.torch_on);
                    Some(if on { "Torch on" } else { "Torch off" }.to_owned())
                } else {
                    Some("Torch requires a live torch-capable camera".to_owned())
                }
            }
            "camera.switch" => {
                self.switch_device();
                Some("Switching camera…".to_owned())
            }
            "camera.device" => {
                if let Ok(idx) = val.parse::<usize>() {
                    self.select_device(idx);
                    Some(format!("Selected camera #{}", idx + 1))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// A device appeared or vanished while live: refresh the list, keeping the selection. When
    /// the streaming camera itself vanished, the session ends instead of the selection moving
    /// to another camera under it.
    pub(super) fn refresh_devices(&self) {
        if !self.stage().with(Stage::is_live) {
            return;
        }
        let Some(client) = self.client() else { return };
        let Ok(list) = client.list_devices() else { return };
        drop(client);
        if !self.stage().with_mut(|s| s.devices_changed(&list)) {
            self.session_lost(Some("The camera was disconnected.".to_owned()), true);
        }
    }
}

impl Rig {
    fn stage(&self) -> &SharedSignal<Stage> {
        &self.shared.stage
    }

    fn client(&self) -> Option<DirectClientRef<'_, DirectCameraClient>> {
        self.host.client::<DirectCameraClient>()
    }

    /// Runs one async step. The answer reaches `then` while the conversation is current;
    /// a superseded success goes to `stale` so it can release what it acquired. Both run on the
    /// UI thread with the window's host connected again.
    fn step<T: Send + 'static>(
        &self,
        start: impl FnOnce(&DirectCameraClient, Done<T>) -> Option<u64>,
        then: impl FnOnce(&Rig, Result<T, NvModStatus>) + Send + 'static,
        stale: impl FnOnce(&Rig, T) + Send + 'static,
    ) {
        let Some(client) = self.client() else {
            return self.stage().with_mut(|s| s.block(Blocker::NoHost));
        };
        let epoch = self.shared.epoch.load(Ordering::Acquire);
        let shared = self.shared.clone();
        let _ = start(
            &client,
            Box::new(move |res| {
                let rig = Rig { host: use_direct_host(), shared };
                match res {
                    _ if rig.shared.epoch.load(Ordering::Acquire) == epoch => then(&rig, res),
                    Ok(value) => stale(&rig, value),
                    Err(_) => {}
                }
            }),
        );
    }

    fn fail(&self, status: NvModStatus) {
        self.stage().with_mut(|s| s.block(Blocker::from_status(status)));
    }

    fn request_permission(&self) {
        let Some(client) = self.client() else {
            return self.fail_no_host();
        };
        let caps = client.capabilities();
        drop(client);
        match caps {
            Ok(caps) if !caps.has_camera => return self.fail(NvModStatus::Unsupported),
            Err(status) => return self.fail(status),
            Ok(_) => {}
        }
        self.step(
            |c, done| c.request_permission(false, done),
            |rig, res| match res {
                Ok(state) => {
                    if rig.stage().with_mut(|s| s.permission(state)) {
                        rig.open();
                    }
                }
                Err(status) => rig.fail(status),
            },
            |_, _| {},
        );
    }

    fn fail_no_host(&self) {
        self.stage().with_mut(|s| s.block(Blocker::NoHost));
    }

    fn open(&self) {
        let Some(list) = self.client().map(|c| c.list_devices()) else {
            return self.fail_no_host();
        };
        let list = match list {
            Ok(list) => list,
            Err(status) => return self.fail(status),
        };
        let Some(device) = self.stage().with_mut(|s| s.devices_loaded(&list)) else { return };
        let config = self.config(device);
        self.step(
            |c, done| c.open_session(config, done),
            move |rig, res| match res {
                Ok(session) => rig.live(session, device),
                Err(status) => rig.fail(status),
            },
            |rig, session| rig.close(session),
        );
    }

    fn configure(&self, session: u32, device: usize) {
        let config = self.config(device);
        self.step(
            |c, done| c.configure_session(session, config, done),
            move |rig, res| match res {
                Ok(()) => rig.live(session, device),
                Err(status) => {
                    // The host tore the old tracks down before failing: release the session.
                    rig.close(session);
                    rig.stage().with_mut(|s| {
                        s.stopped();
                        s.note = Some(format!("Switching cameras failed: {status:?}"));
                    });
                }
            },
            |_, ()| {},
        );
    }

    fn config(&self, device: usize) -> CameraSessionConfig {
        let (id, position) = self.stage().with(|s| {
            s.devices
                .get(device)
                .map_or_else(|| (String::new(), CameraPosition::Unknown), |d| (d.id.clone(), d.position))
        });
        CameraSessionConfig {
            device_id: id,
            position,
            enable_photo: true,
            enable_video: true,
            active: true,
            ..CameraSessionConfig::default()
        }
    }

    fn close(&self, session: u32) {
        if let Some(client) = self.client() {
            let _ = client.close_session(session);
        }
    }

    /// The session streams; torch support is known only once a live track exists (browsers).
    fn live(&self, session: u32, device: usize) {
        let torch = self.client().is_some_and(|c| c.capabilities().is_ok_and(|caps| caps.supports_torch));
        self.stage().with_mut(|s| s.opened(session, device, torch));
    }
}
