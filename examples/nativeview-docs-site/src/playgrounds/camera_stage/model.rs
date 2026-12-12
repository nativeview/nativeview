//! The stage's state machine: plain data plus pure transitions, so every host (and the headless
//! tests) walks the same `Idle → Requesting → Live | Blocked → Stopped` path.

use nativeview_abi::NvModStatus;
use nativeview_camera::{
    CameraDeviceInfo, CameraLensKind, CameraPermissionState, CameraPosition, CapturedPhoto,
    RecordedVideo,
};

/// Active capture mode on the adaptive camera stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureMode {
    #[default]
    Photo,
    Video,
}

/// The last recorded video clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoClip {
    pub location: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

impl VideoClip {
    pub fn from_recorded(video: &RecordedVideo) -> Self {
        Self {
            location: video.file_path.clone(),
            duration_ms: video.duration_ms,
            width: video.width,
            height: video.height,
            bytes: video.bytes_written,
        }
    }

    pub fn summary(&self) -> String {
        let secs = self.duration_ms as f64 / 1000.0;
        let kb = self.bytes / 1024;
        format!("{}×{} · {:.1}s · {} KB", self.width, self.height, secs, kb)
    }
}

/// Where the stage is in its lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Demo viewfinder, nothing requested yet (also the server-rendered state).
    Idle,
    /// Permission prompt or session start in flight.
    Requesting,
    /// A session streams into the viewfinder.
    Live,
    /// The camera can't start; the viewfinder stays in demo mode with an explanation.
    Blocked(Blocker),
    /// The user stopped the session.
    Stopped,
}

/// Why the camera can't start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocker {
    /// The user or the OS refused camera access.
    Denied,
    /// The host has a camera service but no camera is connected.
    NoCamera,
    /// No camera API: a browser outside a secure context, or a host without camera support.
    NoCameraApi,
    /// The host binds no Direct-FFI services at all.
    NoHost,
    /// Any other host failure.
    Failed(NvModStatus),
}

impl Blocker {
    /// Maps a failed camera call to what the user is told.
    pub fn from_status(status: NvModStatus) -> Self {
        match status {
            NvModStatus::PermissionDenied => Self::Denied,
            NvModStatus::NotFound => Self::NoCamera,
            NvModStatus::Unsupported => Self::NoCameraApi,
            other => Self::Failed(other),
        }
    }

    /// Headline and one-line explanation.
    pub fn copy(self) -> (&'static str, String) {
        let web = cfg!(target_arch = "wasm32");
        match self {
            Self::Denied => (
                "Camera access is off",
                if web {
                    "Allow the camera for this site in the address bar, then retry.".to_owned()
                } else {
                    "Allow camera access in the system privacy settings, then retry.".to_owned()
                },
            ),
            Self::NoCamera => ("No camera found", "Connect a camera, then retry.".to_owned()),
            Self::NoCameraApi if web => (
                "Camera needs a secure page",
                "Browsers expose cameras only over HTTPS or on localhost.".to_owned(),
            ),
            Self::NoCameraApi | Self::NoHost => (
                "No camera on this host",
                "This build has no camera service, so the viewfinder stays in demo mode.".to_owned(),
            ),
            Self::Failed(status) => ("Camera couldn't start", format!("The host answered {status:?}.")),
        }
    }
}

/// The parts of a [`CameraDeviceInfo`] the stage shows and acts on.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub position: CameraPosition,
    pub lens_kind: CameraLensKind,
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub neutral_zoom: f32,
    pub min_exposure_bias: f32,
    pub max_exposure_bias: f32,
    pub has_torch: bool,
    pub has_flash: bool,
    pub is_multi_cam: bool,
}

impl Device {
    pub fn from_info(info: &CameraDeviceInfo) -> Self {
        Self {
            id: info.id.clone(),
            name: info.name.clone(),
            position: info.position,
            lens_kind: info.lens_kind,
            min_zoom: info.min_zoom,
            max_zoom: info.max_zoom,
            neutral_zoom: info.neutral_zoom,
            min_exposure_bias: info.min_exposure_bias,
            max_exposure_bias: info.max_exposure_bias,
            has_torch: info.has_torch,
            has_flash: info.has_flash,
            is_multi_cam: info.is_multi_cam,
        }
    }

    /// Whether the device reports a real optical/digital zoom range.
    pub fn zooms(&self) -> bool {
        self.max_zoom > self.min_zoom + 0.01
    }

    /// Human-readable facing label.
    pub fn facing_label(&self) -> &'static str {
        match self.position {
            CameraPosition::Front => "Front",
            CameraPosition::Back => "Back",
            CameraPosition::External => "External",
            CameraPosition::Unknown => "Camera",
        }
    }

    /// Human-readable lens label.
    pub fn lens_label(&self) -> &'static str {
        match self.lens_kind {
            CameraLensKind::Wide => "Wide",
            CameraLensKind::UltraWide => "Ultra-Wide",
            CameraLensKind::Telephoto => "Telephoto",
            CameraLensKind::TrueDepth => "TrueDepth",
            CameraLensKind::DualWide | CameraLensKind::Triple => "Multi-Cam",
            _ => "Standard",
        }
    }
}

/// The last captured still.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    /// Where the host put the image: a `blob:` URL in browsers, a temp file path on native hosts.
    pub location: String,
    pub width: u32,
    pub height: u32,
    pub format: &'static str,
}

impl Photo {
    pub fn from_captured(photo: &CapturedPhoto, format: &'static str) -> Self {
        Self { location: photo.file_path.clone(), width: photo.width, height: photo.height, format }
    }

    /// An image source for [`Self::location`]: URLs as they are, bare paths as `file://` URIs.
    pub fn src(&self) -> String {
        if self.location.contains(':') && !is_windows_drive_path(&self.location) {
            self.location.clone()
        } else {
            nativeview_resources::file_uri_for_path(&self.location, cfg!(windows))
        }
    }

    /// Frees the host resource once the photo is replaced or the stage unmounts: revokes the
    /// browser's object URL, deletes the native temp file.
    pub fn release(&self) {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            nativeview_camera_web::revoke_object_url(&self.location);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.location.contains("://") {
            let _ = std::fs::remove_file(&self.location);
        }
    }

    pub fn dimensions(&self) -> String {
        format!("{}×{}", self.width, self.height)
    }
}

fn is_windows_drive_path(p: &str) -> bool {
    matches!(p.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

/// Maximum number of earlier stills retained in [`Stage::previous_photos`] for the capture strip.
const MAX_PRIOR_PHOTOS: usize = 2;

/// Everything the stage renders.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub phase: Phase,
    pub session: u32,
    pub devices: Vec<Device>,
    pub device: usize,
    pub zoom: f32,
    pub exposure_ev: f32,
    pub focus_point: Option<(f32, f32)>,
    pub torch_supported: bool,
    pub torch_on: bool,
    pub capture_mode: CaptureMode,
    pub recording: bool,
    /// `stop_recording` in flight (guards against duplicate stop dispatches).
    pub stopping_recording: bool,
    pub shooting: bool,
    /// `configure_session` to another camera in flight.
    pub switching: bool,
    pub photo: Option<Photo>,
    /// Earlier captured stills kept for the capture chapter's media strip (single owner each).
    pub previous_photos: Vec<Photo>,
    pub last_capture_ms: Option<u32>,
    pub last_video: Option<VideoClip>,
    /// Transient one-line notice (failed shot, interruption).
    pub note: Option<String>,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            session: 0,
            devices: Vec::new(),
            device: 0,
            zoom: 1.0,
            exposure_ev: 0.0,
            focus_point: None,
            torch_supported: false,
            torch_on: false,
            capture_mode: CaptureMode::Photo,
            recording: false,
            stopping_recording: false,
            shooting: false,
            switching: false,
            photo: None,
            previous_photos: Vec::new(),
            last_capture_ms: None,
            last_video: None,
            note: None,
        }
    }
}

impl Stage {
    pub fn current(&self) -> Option<&Device> {
        self.devices.get(self.device)
    }

    pub fn is_live(&self) -> bool {
        self.phase == Phase::Live && self.session != 0
    }

    /// The press on "Enable camera" (or Retry).
    pub fn begin_request(&mut self) {
        self.phase = Phase::Requesting;
        self.note = None;
        self.switching = false;
    }

    pub fn block(&mut self, blocker: Blocker) {
        self.phase = Phase::Blocked(blocker);
        self.session = 0;
        self.torch_on = false;
        self.recording = false;
        self.stopping_recording = false;
        self.shooting = false;
        self.switching = false;
    }

    /// The permission answer; `true` when the session may be opened.
    pub fn permission(&mut self, state: CameraPermissionState) -> bool {
        match state {
            CameraPermissionState::Granted | CameraPermissionState::NotDetermined => true,
            CameraPermissionState::Denied | CameraPermissionState::Restricted => {
                self.block(Blocker::Denied);
                false
            }
        }
    }

    /// Stores the device list and picks the camera to open: the one already selected when it is
    /// still connected, else the user-facing one, else the first. `None` when there is none.
    pub fn devices_loaded(&mut self, list: &[CameraDeviceInfo]) -> Option<usize> {
        let selected = self.current().map(|d| d.id.clone());
        self.devices = list.iter().map(Device::from_info).collect();
        let pick = selected
            .and_then(|id| self.devices.iter().position(|d| d.id == id))
            .or_else(|| self.devices.iter().position(|d| d.position == CameraPosition::Front))
            .or((!self.devices.is_empty()).then_some(0));
        if let Some(i) = pick {
            self.device = i;
        } else {
            self.block(Blocker::NoCamera);
        }
        pick
    }

    /// A device-list refresh during a session: stores `list` and returns `true` while the
    /// streaming camera is still connected. When it is gone the stage is left as it was, so the
    /// caller ends the session before anything else reads a selection the stream never used.
    pub fn devices_changed(&mut self, list: &[CameraDeviceInfo]) -> bool {
        let streaming = self.current().is_some_and(|d| list.iter().any(|info| info.id == d.id));
        if streaming {
            self.devices_loaded(list);
        }
        streaming
    }

    /// A session on `devices[device]` streams. `torch_capability` is the host-wide answer of a
    /// live session (browsers learn torch support only from the running track); hosts that report
    /// torches per device are trusted per device.
    pub fn opened(&mut self, session: u32, device: usize, torch_capability: bool) {
        self.phase = Phase::Live;
        self.session = session;
        self.device = device;
        self.zoom = self.current().map_or(1.0, |d| d.neutral_zoom.max(d.min_zoom));
        self.exposure_ev = 0.0;
        self.focus_point = None;
        self.torch_supported = if self.devices.iter().any(|d| d.has_torch) {
            self.current().is_some_and(|d| d.has_torch)
        } else {
            torch_capability
        };
        self.torch_on = false;
        self.recording = false;
        self.stopping_recording = false;
        self.switching = false;
        self.note = None;
    }

    /// The device after the current one, cycling.
    pub fn next_device(&self) -> Option<usize> {
        (self.devices.len() > 1).then(|| (self.device + 1) % self.devices.len())
    }

    /// Stop, unmount, or the host closed the session.
    pub fn stopped(&mut self) {
        self.phase = Phase::Stopped;
        self.session = 0;
        self.torch_on = false;
        self.recording = false;
        self.stopping_recording = false;
        self.shooting = false;
        self.switching = false;
    }

    /// A finished shot; pushes any previous photo into `previous_photos` and returns an evicted
    /// older photo so its host resource can be released.
    pub fn shot_with_latency(
        &mut self,
        result: Result<Photo, NvModStatus>,
        latency_ms: Option<u32>,
    ) -> Option<Photo> {
        self.shooting = false;
        match result {
            Ok(photo) => {
                self.note = None;
                self.last_capture_ms = latency_ms;
                if let Some(prev) = self.photo.replace(photo) {
                    self.previous_photos.insert(0, prev);
                    if self.previous_photos.len() > MAX_PRIOR_PHOTOS {
                        return self.previous_photos.pop();
                    }
                }
                None
            }
            Err(NvModStatus::Cancelled) => None,
            Err(status) => {
                self.note = Some(format!("Photo failed: {status:?}"));
                None
            }
        }
    }

    /// A finished shot; returns the evicted photo so its host resource can be released. A shot
    /// cancelled by Stop is no failure the reader needs to hear about.
    pub fn shot(&mut self, result: Result<Photo, NvModStatus>) -> Option<Photo> {
        self.shot_with_latency(result, None)
    }

    /// Recent captured stills newest-first (up to 3).
    pub fn recent_photos(&self) -> Vec<&Photo> {
        self.photo
            .iter()
            .chain(self.previous_photos.iter())
            .collect()
    }

    /// Records a finished video recording.
    pub fn video_finished(
        &mut self,
        result: Result<VideoClip, NvModStatus>,
        latency_ms: Option<u32>,
    ) {
        self.recording = false;
        self.stopping_recording = false;
        match result {
            Ok(clip) => {
                self.note = None;
                self.last_capture_ms = latency_ms;
                self.last_video = Some(clip);
            }
            Err(NvModStatus::Cancelled) => {}
            Err(status) => {
                self.note = Some(format!("Video failed: {status:?}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_camera::MemoryCameraBackend;

    fn devices() -> Vec<CameraDeviceInfo> {
        MemoryCameraBackend::new().list_devices().expect("memory devices")
    }

    #[test]
    fn walks_idle_requesting_live_stopped() {
        let mut s = Stage::default();
        assert_eq!(s.phase, Phase::Idle);
        s.begin_request();
        assert_eq!(s.phase, Phase::Requesting);
        assert!(s.permission(CameraPermissionState::Granted));
        let list = devices();
        let pick = s.devices_loaded(&list).expect("a device");
        assert_eq!(s.devices[pick].position, CameraPosition::Front, "user-facing camera first");
        s.opened(7, pick, true);
        assert!(s.is_live());
        assert_eq!(s.torch_supported, list[pick].has_torch, "per-device torches win over the host-wide flag");
        let mut web = Stage::default();
        let mut no_torch = list.clone();
        no_torch.iter_mut().for_each(|d| d.has_torch = false);
        web.devices_loaded(&no_torch);
        web.opened(1, 0, true);
        assert!(web.torch_supported, "without per-device answers the live session's capability decides");
        s.stopped();
        assert_eq!((s.phase, s.session, s.torch_on), (Phase::Stopped, 0, false));
    }

    #[test]
    fn denial_and_failures_block_with_copy() {
        let mut s = Stage::default();
        s.begin_request();
        assert!(!s.permission(CameraPermissionState::Denied));
        assert_eq!(s.phase, Phase::Blocked(Blocker::Denied));
        assert_eq!(Blocker::from_status(NvModStatus::PermissionDenied), Blocker::Denied);
        assert_eq!(Blocker::from_status(NvModStatus::Unsupported), Blocker::NoCameraApi);
        assert_eq!(Blocker::from_status(NvModStatus::IoError), Blocker::Failed(NvModStatus::IoError));
        for b in [Blocker::Denied, Blocker::NoCamera, Blocker::NoCameraApi, Blocker::NoHost, Blocker::Failed(NvModStatus::IoError)] {
            let (title, body) = b.copy();
            assert!(!title.is_empty() && body.ends_with('.'), "{b:?}");
        }
        assert_eq!(s.devices_loaded(&[]), None);
        assert_eq!(s.phase, Phase::Blocked(Blocker::NoCamera));
    }

    #[test]
    fn reload_keeps_the_selected_device_and_cycles() {
        let mut s = Stage::default();
        let list = devices();
        s.devices_loaded(&list);
        let next = s.next_device().expect("memory backend has several cameras");
        s.opened(1, next, false);
        assert_eq!(s.devices_loaded(&list), Some(next), "selection survives a device-list refresh");
        let single = &list[..1];
        s.devices_loaded(single);
        assert_eq!(s.next_device(), None, "one camera: nothing to switch to");
    }

    #[test]
    fn unplugging_the_streaming_camera_ends_the_session_instead_of_moving_the_selection() {
        let mut s = Stage::default();
        let list = devices();
        let pick = s.devices_loaded(&list).expect("a device");
        s.opened(5, pick, false);
        let streaming = s.current().expect("current").id.clone();
        // Another camera leaves: the list shrinks, the selection follows the streaming camera.
        let other: Vec<_> = list.iter().filter(|d| d.id != streaming).cloned().collect();
        let mut kept = vec![list[pick].clone()];
        kept.extend(other.iter().skip(1).cloned());
        assert!(s.devices_changed(&kept));
        assert_eq!(s.current().map(|d| d.id.as_str()), Some(streaming.as_str()));
        assert_eq!(s.devices.len(), kept.len());
        // The streaming camera leaves: nothing is reselected under the live session.
        let before = (s.device, s.devices.len(), s.session);
        assert!(!s.devices_changed(&other));
        assert_eq!((s.device, s.devices.len(), s.session), before);
        assert!(!s.devices_changed(&[]), "an empty list also ends the session");
    }

    #[test]
    fn shots_replace_the_photo_and_report_errors() {
        let mut s = Stage::default();
        let first = Photo { location: "blob:a".into(), width: 640, height: 480, format: "JPEG" };
        s.shooting = true;
        assert_eq!(s.shot(Ok(first.clone())), None);
        assert_eq!(first.dimensions(), "640×480");
        let second = Photo { location: "blob:b".into(), ..first.clone() };
        assert_eq!(s.shot(Ok(second)), None, "first photo moves into capture history strip");
        let third = Photo { location: "blob:c".into(), ..first.clone() };
        assert_eq!(s.shot(Ok(third)), None);
        let fourth = Photo { location: "blob:d".into(), ..first.clone() };
        assert_eq!(s.shot(Ok(fourth)), Some(first), "fourth photo evicts oldest history entry");
        assert_eq!(s.shot(Err(NvModStatus::Cancelled)), None);
        assert_eq!(s.note, None, "Stop cancelling a shot is silent");
        assert_eq!(s.shot(Err(NvModStatus::IoError)), None);
        assert_eq!(s.note.as_deref(), Some("Photo failed: IoError"));
        assert_eq!(s.photo.as_ref().map(|p| p.location.as_str()), Some("blob:d"), "a failed shot keeps the last photo");
    }

    #[test]
    fn photo_sources_are_loadable_uris() {
        let at = |location: &str| Photo { location: location.into(), width: 1, height: 1, format: "JPEG" }.src();
        assert_eq!(at("blob:http://127.0.0.1/1f"), "blob:http://127.0.0.1/1f");
        assert_eq!(at("file:///tmp/a.jpg"), "file:///tmp/a.jpg");
        if cfg!(windows) {
            assert_eq!(at(r"C:\Temp\nv photo.jpg"), "file:///C:/Temp/nv%20photo.jpg");
        } else {
            assert_eq!(at("/var/folders/x/nv-photo 1.jpg"), "file:///var/folders/x/nv-photo%201.jpg");
        }
    }

    #[test]
    fn switching_is_cleared_by_every_outcome() {
        let mut s = Stage::default();
        s.devices_loaded(&devices());
        s.opened(3, 0, false);
        for end in [Stage::stopped as fn(&mut Stage), Stage::begin_request, |s: &mut Stage| s.opened(3, 1, false)] {
            s.switching = true;
            end(&mut s);
            assert!(!s.switching);
        }
    }
}
