//! Drives the host camera through `DirectCameraClient` (`NV_IFACE_DIRECT_HOST = 6`): the browser's
//! `getUserMedia` leaf on the web, the OS camera on native hosts. Async completions arrive as
//! `Send` callbacks, so the stage lives in a [`SharedSignal`] and every callback re-resolves the
//! client from the bound env; an epoch drops answers to requests the user has since superseded.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{LocalAsyncTable, NvDirectHostEnv, NvModStatus};
use nativeview_app::DirectHostHandle;
use nativeview_camera::{
    CameraFlashMode, CameraPosition, CameraSessionConfig, CameraTorchMode, DirectCameraClient,
    PhotoCaptureFormat, PhotoCaptureOptions,
};
use nativeview_reactive::SharedSignal;

use super::model::{Blocker, Photo, Stage};

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;

/// One camera conversation bound to the host env that was live when it started.
#[derive(Clone)]
pub(super) struct Rig {
    env: NvDirectHostEnv,
    local_async: Arc<LocalAsyncTable>,
    stage: SharedSignal<Stage>,
    epoch: Arc<AtomicU64>,
    pending: Arc<Mutex<Option<u64>>>,
}

/// UI-side handle: resolves a [`Rig`] from the surface's live [`DirectHostHandle`].
#[derive(Clone)]
pub(super) struct Camera {
    host: DirectHostHandle,
    pub(super) stage: SharedSignal<Stage>,
    epoch: Arc<AtomicU64>,
    pending: Arc<Mutex<Option<u64>>>,
}

impl Camera {
    pub(super) fn new(host: DirectHostHandle) -> Self {
        Self {
            host,
            stage: SharedSignal::new(Stage::default()),
            epoch: Arc::new(AtomicU64::new(0)),
            pending: Arc::new(Mutex::new(None)),
        }
    }

    fn rig(&self) -> Option<Rig> {
        let env = self.host.peek_env()?;
        Some(Rig {
            env,
            local_async: Arc::clone(self.host.local_async()),
            stage: self.stage.clone(),
            epoch: Arc::clone(&self.epoch),
            pending: Arc::clone(&self.pending),
        })
    }

    /// Supersedes in-flight requests: their answers are dropped and their host calls cancelled.
    fn supersede(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let (Some(req), Some(client)) = (pending, self.rig().and_then(|r| r.client())) {
            client.cancel(req);
        }
    }

    /// "Enable camera" / Retry: permission, devices, then a session on the preferred camera.
    pub(super) fn enable(&self) {
        self.supersede();
        self.stage.with_mut(Stage::begin_request);
        let Some(rig) = self.rig().filter(|r| r.client().is_some()) else {
            self.stage.with_mut(|s| s.block(Blocker::NoHost));
            return;
        };
        rig.request_permission();
    }

    /// Stop: closes the session and returns to the demo viewfinder.
    pub(super) fn stop(&self) {
        self.supersede();
        let session = self.stage.with(|s| s.session);
        if session != 0
            && let Some(client) = self.rig().and_then(|r| r.client())
        {
            let _ = client.close_session(session);
        }
        self.stage.with_mut(Stage::stopped);
    }

    /// Unmount: stop and release the last photo's host resource.
    pub(super) fn release(&self) {
        self.stop();
        if let Some(photo) = self.stage.with_mut(|s| s.photo.take()) {
            nativeview_camera_web::revoke_object_url(&photo.url);
        }
    }

    /// Moves the live session to the next camera (`configure_session` keeps the preview bound).
    pub(super) fn switch_device(&self) {
        let (session, next) = self.stage.with(|s| (s.session, s.next_device()));
        let (Some(next), Some(rig)) = (next, self.rig()) else { return };
        if session == 0 {
            return;
        }
        self.supersede();
        rig.stage.with_mut(|s| s.note = None);
        rig.configure(session, next);
    }

    pub(super) fn set_zoom(&self, zoom: f32) {
        let session = self.stage.with(|s| s.session);
        let Some(client) = self.rig().and_then(|r| r.client()) else { return };
        match client.set_zoom(session, zoom) {
            Ok(()) => self.stage.with_mut(|s| s.zoom = zoom),
            Err(status) => self.stage.with_mut(|s| s.note = Some(format!("Zoom failed: {status:?}"))),
        }
    }

    pub(super) fn toggle_torch(&self) {
        let (session, on) = self.stage.with(|s| (s.session, !s.torch_on));
        let Some(client) = self.rig().and_then(|r| r.client()) else { return };
        let mode = if on { CameraTorchMode::On } else { CameraTorchMode::Off };
        match client.set_torch(session, mode) {
            Ok(()) => self.stage.with_mut(|s| s.torch_on = on),
            Err(status) => self.stage.with_mut(|s| s.note = Some(format!("Torch failed: {status:?}"))),
        }
    }

    /// Shutter: a full-resolution JPEG still from the live session.
    pub(super) fn shoot(&self) {
        let session = self.stage.with(|s| s.session);
        let busy = self.stage.with(|s| s.shooting);
        let Some(rig) = self.rig() else { return };
        if session == 0 || busy {
            return;
        }
        rig.stage.with_mut(|s| s.shooting = true);
        let opts = PhotoCaptureOptions {
            flash: CameraFlashMode::Off,
            quality: 92,
            enable_hdr: false,
            enable_shutter_sound: true,
            output_path: None,
            format: PhotoCaptureFormat::Jpeg,
            preserve_exif: true,
        };
        // A shot neither supersedes nor is superseded by the session's own requests.
        let stage = rig.stage.clone();
        if let Some(client) = rig.client() {
            let started = client.take_photo(
                session,
                opts,
                Box::new(move |res| {
                    let replaced = stage.with_mut(|s| s.shot(res.map(|p| Photo::from_captured(&p, "JPEG"))));
                    if let Some(old) = replaced {
                        nativeview_camera_web::revoke_object_url(&old.url);
                    }
                }),
            );
            if started.is_none() && rig.stage.with(|s| s.shooting) {
                rig.stage.with_mut(|s| s.shooting = false);
            }
        }
    }

    /// The host reports the session gone (closed by the OS, device unplugged, page hidden).
    pub(super) fn session_lost(&self, note: Option<String>) {
        self.supersede();
        self.stage.with_mut(|s| {
            s.stopped();
            s.note = note;
        });
    }

    /// A device appeared or vanished: refresh the list, keeping the selection.
    pub(super) fn refresh_devices(&self) {
        let Some(client) = self.rig().and_then(|r| r.client()) else { return };
        if let Ok(list) = client.list_devices()
            && !list.is_empty()
        {
            self.stage.with_mut(|s| s.devices_loaded(&list));
        }
    }
}

impl Rig {
    fn client(&self) -> Option<DirectCameraClient> {
        // SAFETY: hosts keep `env` live until `bind_direct_host(None)`, which cancels every slot
        // this rig allocated before its callbacks could run against a dead env.
        unsafe { DirectCameraClient::from_env(self.env, Arc::clone(&self.local_async)) }
    }

    /// Runs one async step; its continuation sees the rig only while the epoch is unchanged.
    fn step<T: Send + 'static>(
        &self,
        start: impl FnOnce(&DirectCameraClient, Done<T>) -> Option<u64>,
        then: impl FnOnce(&Rig, Result<T, NvModStatus>) + Send + 'static,
    ) {
        let Some(client) = self.client() else {
            self.stage.with_mut(|s| s.block(Blocker::NoHost));
            return;
        };
        let epoch = self.epoch.load(Ordering::Acquire);
        let answered = Arc::new(AtomicBool::new(false));
        let (rig, answered_cb) = (self.clone(), Arc::clone(&answered));
        let req = start(
            &client,
            Box::new(move |res| {
                answered_cb.store(true, Ordering::Release);
                if rig.epoch.load(Ordering::Acquire) != epoch {
                    return;
                }
                rig.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
                then(&rig, res);
            }),
        );
        // A synchronous answer already ran the continuation (which may have started the next
        // step): only a request still in flight is pending.
        if !answered.load(Ordering::Acquire) && self.epoch.load(Ordering::Acquire) == epoch {
            *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = req;
        }
    }

    fn fail(&self, status: NvModStatus) {
        self.stage.with_mut(|s| s.block(Blocker::from_status(status)));
    }

    fn request_permission(&self) {
        let Some(client) = self.client() else { return };
        match client.capabilities() {
            Ok(caps) if !caps.has_camera => return self.fail(NvModStatus::Unsupported),
            Err(status) => return self.fail(status),
            Ok(_) => {}
        }
        self.step(
            |c, done| c.request_permission(false, done),
            |rig, res| match res {
                Ok(state) => {
                    if rig.stage.with_mut(|s| s.permission(state)) {
                        rig.open();
                    }
                }
                Err(status) => rig.fail(status),
            },
        );
    }

    fn open(&self) {
        let Some(client) = self.client() else { return };
        let list = match client.list_devices() {
            Ok(list) => list,
            Err(status) => return self.fail(status),
        };
        let Some(device) = self.stage.with_mut(|s| s.devices_loaded(&list)) else { return };
        let config = self.config(device);
        self.step(
            |c, done| c.open_session(config, done),
            move |rig, res| match res {
                Ok(session) => rig.live(session, device),
                Err(status) => rig.fail(status),
            },
        );
    }

    fn configure(&self, session: u32, device: usize) {
        let config = self.config(device);
        self.step(
            |c, done| c.configure_session(session, config, done),
            move |rig, res| match res {
                Ok(()) => rig.live(session, device),
                Err(status) => rig.stage.with_mut(|s| s.note = Some(format!("Switching cameras failed: {status:?}"))),
            },
        );
    }

    fn config(&self, device: usize) -> CameraSessionConfig {
        let (id, position) = self.stage.with(|s| {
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

    /// The session streams; torch support is known only once a live track exists (browsers).
    fn live(&self, session: u32, device: usize) {
        let torch = self.client().and_then(|c| c.capabilities().ok()).is_some_and(|c| c.supports_torch);
        self.stage.with_mut(|s| s.opened(session, device, torch));
    }
}
