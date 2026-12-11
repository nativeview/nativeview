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
    CameraFlashMode, CameraPosition, CameraSessionConfig, CameraTorchMode, CapturedPhoto, DirectCameraClient,
    PhotoCaptureFormat, PhotoCaptureOptions,
};
use nativeview_reactive::SharedSignal;

use super::model::{Blocker, Phase, Photo, Stage};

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
    fn photo_taken(&self, res: Result<CapturedPhoto, NvModStatus>) {
        let photo = res.map(|p| Photo::from_captured(&p, "JPEG"));
        if self.released.load(Ordering::Acquire) {
            if let Ok(late) = &photo {
                late.release();
            }
            return;
        }
        if let Some(replaced) = self.stage.with_mut(|s| s.shot(photo)) {
            replaced.release();
        }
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

    /// Unmount: stop and release the last photo's host resource.
    pub(super) fn release(&self) {
        self.shared.released.store(true, Ordering::Release);
        self.stop();
        if let Some(photo) = self.stage().with_mut(|s| s.photo.take()) {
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
        let (session, next, busy) = self.stage().with(|s| (s.session, s.next_device(), s.switching || s.shooting));
        if session == 0 || busy {
            return;
        }
        let Some(next) = next else { return };
        self.supersede();
        self.stage().with_mut(|s| {
            s.note = None;
            s.switching = true;
        });
        self.rig().configure(session, next);
    }

    pub(super) fn set_zoom(&self, zoom: f32) {
        let session = self.stage().with(|s| s.session);
        let Some(client) = self.client().filter(|_| session != 0) else { return };
        match client.set_zoom(session, zoom) {
            Ok(()) => self.stage().with_mut(|s| s.zoom = zoom),
            Err(status) => self.stage().with_mut(|s| s.note = Some(format!("Zoom failed: {status:?}"))),
        }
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
        let shared = self.shared.clone();
        let _ = client.take_photo(session, opts, Box::new(move |res| shared.photo_taken(res)));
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
