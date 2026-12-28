//! Camera session lifecycle, capture/recording commands, blob URL cleanup, and preview mode
//! helpers backing [`super::CameraShowcaseCard`].

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_app::{use_direct_session_event, DirectHostHandle};
use nativeview_camera::{
    CameraFlashMode, CameraLensKind, CameraMirrorMode, CameraPhotoQualityPrioritization,
    CameraPosition, CameraResizeMode, CameraSessionConfig, CameraStabilizationMode,
    CameraTorchMode, DirectCameraClient, PhotoCaptureFormat, PhotoCaptureOptions,
    RecordingOptions, EVENT_RECORDING_PROGRESS, NV_MOD_CAMERA_SERVICE_ID,
};
use nativeview_reactive::{on_cleanup, use_shared_signal, SharedSignal, SharedSignalHandle};

pub(super) fn next_fit(mode: CameraResizeMode) -> CameraResizeMode {
    match mode {
        CameraResizeMode::Cover => CameraResizeMode::Contain,
        CameraResizeMode::Contain => CameraResizeMode::Fill,
        CameraResizeMode::Fill | CameraResizeMode::None | CameraResizeMode::ScaleDown => {
            CameraResizeMode::Cover
        }
    }
}

pub(super) fn next_mirror(mode: CameraMirrorMode) -> CameraMirrorMode {
    match mode {
        CameraMirrorMode::Auto => CameraMirrorMode::Always,
        CameraMirrorMode::Always => CameraMirrorMode::Never,
        CameraMirrorMode::Never => CameraMirrorMode::Auto,
    }
}

#[cfg(feature = "web")]
use nativeview_camera_web::revoke_object_url as revoke_blob_url;

#[cfg(not(feature = "web"))]
#[inline]
fn revoke_blob_url(_url: &str) {}

fn replace_tracked_url(slot: &Mutex<Option<String>>, next: Option<String>) {
    let prev = {
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        core::mem::replace(&mut *guard, next)
    };
    if let Some(old) = prev {
        revoke_blob_url(&old);
    }
}

fn with_camera_client<R>(
    host: &DirectHostHandle,
    f: impl FnOnce(&DirectCameraClient) -> R,
) -> Option<R> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays alive while bound by the active host runtime.
    let client = unsafe { DirectCameraClient::from_env(env, Arc::clone(host.local_async())) }?;
    Some(f(&client))
}

#[derive(Clone)]
pub(super) struct CameraController {
    host: DirectHostHandle,
    pub session_id: SharedSignal<u32>,
    pub session_id_rx: SharedSignalHandle<u32>,
    pub pending_open_req: SharedSignal<Option<u64>>,
    pub pending_open_rx: SharedSignalHandle<Option<u64>>,
    pub is_recording: SharedSignal<bool>,
    pub is_recording_rx: SharedSignalHandle<bool>,
    pub is_starting_recording: SharedSignal<bool>,
    pub is_starting_recording_rx: SharedSignalHandle<bool>,
    pub is_stopping: SharedSignal<bool>,
    pub is_stopping_rx: SharedSignalHandle<bool>,
    pub status_text: SharedSignal<String>,
    pub status_text_rx: SharedSignalHandle<String>,
    pub photo_status: SharedSignal<String>,
    pub photo_status_rx: SharedSignalHandle<String>,
    pub record_status: SharedSignal<String>,
    pub record_status_rx: SharedSignalHandle<String>,
    mounted: Arc<AtomicBool>,
    open_epoch: Arc<AtomicU64>,
    last_photo_url: Arc<Mutex<Option<String>>>,
    last_video_url: Arc<Mutex<Option<String>>>,
}

impl CameraController {
    pub(super) fn new(host: DirectHostHandle) -> Self {
        let session_id = SharedSignal::new(0u32);
        let session_id_rx = use_shared_signal(&session_id);
        let pending_open_req = SharedSignal::new(None::<u64>);
        let pending_open_rx = use_shared_signal(&pending_open_req);
        let is_recording = SharedSignal::new(false);
        let is_recording_rx = use_shared_signal(&is_recording);
        let is_starting_recording = SharedSignal::new(false);
        let is_starting_recording_rx = use_shared_signal(&is_starting_recording);
        let is_stopping = SharedSignal::new(false);
        let is_stopping_rx = use_shared_signal(&is_stopping);
        let status_text =
            SharedSignal::new("Idle — click Start Camera to open a live preview".to_owned());
        let status_text_rx = use_shared_signal(&status_text);
        let photo_status = SharedSignal::new("Photo: none captured yet".to_owned());
        let photo_status_rx = use_shared_signal(&photo_status);
        let record_status = SharedSignal::new("Recording: idle".to_owned());
        let record_status_rx = use_shared_signal(&record_status);

        let ctrl = Self {
            host,
            session_id,
            session_id_rx,
            pending_open_req,
            pending_open_rx,
            is_recording,
            is_recording_rx,
            is_starting_recording,
            is_starting_recording_rx,
            is_stopping,
            is_stopping_rx,
            status_text,
            status_text_rx,
            photo_status,
            photo_status_rx,
            record_status,
            record_status_rx,
            mounted: Arc::new(AtomicBool::new(true)),
            open_epoch: Arc::new(AtomicU64::new(0)),
            last_photo_url: Arc::new(Mutex::new(None)),
            last_video_url: Arc::new(Mutex::new(None)),
        };
        ctrl.register_session_hooks();
        ctrl
    }

    fn register_session_hooks(&self) {
        let progress_rec_status = self.record_status.clone();
        let progress_sid_rx = self.session_id_rx.clone();
        use_direct_session_event(
            NV_MOD_CAMERA_SERVICE_ID,
            EVENT_RECORDING_PROGRESS,
            move || {
                let sid = progress_sid_rx.get();
                (sid != 0).then_some(sid)
            },
            move |payload| {
                if let Ok(ev) = nativeview_camera::decode_camera_recording_progress(payload) {
                    progress_rec_status.set(format!(
                        "Recording live · session={} · {}ms · {} B",
                        ev.session_id, ev.duration_ms, ev.bytes_written
                    ));
                }
            },
        );

        let drop_ctrl = self.clone();
        on_cleanup(move || {
            drop_ctrl.mounted.store(false, Ordering::Release);
            drop_ctrl.open_epoch.fetch_add(1, Ordering::AcqRel);
            if let Some(req_id) = drop_ctrl.pending_open_req.get() {
                let _ = with_camera_client(&drop_ctrl.host, |c| c.cancel(req_id));
            }
            let sid = drop_ctrl.session_id.get();
            if sid != 0 {
                let _ = with_camera_client(&drop_ctrl.host, |c| {
                    let _ = c.close_session(sid);
                });
            }
            replace_tracked_url(&drop_ctrl.last_photo_url, None);
            replace_tracked_url(&drop_ctrl.last_video_url, None);
        });
    }

    pub(super) fn start(&self) {
        if self.session_id.get() != 0 || self.pending_open_req.get().is_some() {
            return;
        }
        let my_epoch = self.open_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let st_sig = self.status_text.clone();
        let sid_sig = self.session_id.clone();
        let pend_sig = self.pending_open_req.clone();
        let cb_mounted = Arc::clone(&self.mounted);
        let cb_epoch = Arc::clone(&self.open_epoch);
        st_sig.set("Opening camera session...".to_owned());

        let started = self.host.peek_env().and_then(|env| {
            let local_async = Arc::clone(self.host.local_async());
            let cb_async = Arc::clone(&local_async);
            // SAFETY: `env` stays alive while bound by the active host runtime.
            let client = unsafe { DirectCameraClient::from_env(env, local_async) }?;
            let cfg = CameraSessionConfig {
                device_id: String::new(),
                position: CameraPosition::Front,
                lens_kind: CameraLensKind::Wide,
                format_id: None,
                constraints: Vec::new(),
                enable_photo: true,
                enable_video: true,
                enable_audio: false,
                enable_frame_processor: true,
                target_fps: 30.0,
                zoom: 1.0,
                torch: CameraTorchMode::Off,
                stabilization: CameraStabilizationMode::Off,
                active: true,
                enable_hdr: false,
                enable_multi_cam: false,
                photo_quality_prioritization: CameraPhotoQualityPrioritization::Balanced,
                max_photo_dimensions: None,
                barcode_scan: Default::default(),
            };
            let cb_st = st_sig.clone();
            let cb_sid = sid_sig.clone();
            let cb_pend = pend_sig.clone();
            Some(client.open_session(
                cfg,
                Box::new(move |res| {
                    cb_pend.set(None);
                    let still_active = cb_mounted.load(Ordering::Acquire)
                        && cb_epoch.load(Ordering::Acquire) == my_epoch;
                    match res {
                        Ok(id) => {
                            if !still_active {
                                // SAFETY: `env` resolves through generation-safe lookup;
                                // returns `None` if host already dropped.
                                let client = unsafe { DirectCameraClient::from_env(env, cb_async) };
                                if let Some(c) = client {
                                    let _ = c.close_session(id);
                                }
                                return;
                            }
                            cb_sid.set(id);
                            cb_st.set(format!("Active · session={id}"));
                        }
                        Err(err) => {
                            if still_active {
                                cb_st.set(format!("Open failed: {err:?}"));
                            }
                        }
                    }
                }),
            ))
        });

        match started {
            Some(Some(req_id)) => {
                if self.open_epoch.load(Ordering::Acquire) == my_epoch
                    && self.session_id.get() == 0
                {
                    pend_sig.set(Some(req_id));
                }
            }
            Some(None) => {}
            None => {
                st_sig.set("Camera host unavailable on this runtime".to_owned());
            }
        }
    }

    pub(super) fn stop(&self) {
        self.open_epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(req_id) = self.pending_open_req.with_mut(|slot| slot.take()) {
            let _ = with_camera_client(&self.host, |c| c.cancel(req_id));
        }
        let sid = self.session_id.get();
        if sid != 0 {
            let _ = with_camera_client(&self.host, |c| c.close_session(sid));
        }
        self.session_id.set(0);
        self.is_recording.set(false);
        self.is_starting_recording.set(false);
        self.is_stopping.set(false);
        self.status_text.set("Stopped · stream released".to_owned());
    }

    pub(super) fn take_photo(&self) {
        let sid = self.session_id.get();
        if sid == 0 {
            self.photo_status.set("Photo: start camera first".to_owned());
            return;
        }
        let cb_mounted = Arc::clone(&self.mounted);
        let cb_url_slot = Arc::clone(&self.last_photo_url);
        let p_sig = self.photo_status.clone();
        p_sig.set("Photo: capturing...".to_owned());
        let _ = with_camera_client(&self.host, |client| {
            let opts = PhotoCaptureOptions {
                flash: CameraFlashMode::Off,
                quality: 90,
                enable_hdr: false,
                enable_shutter_sound: false,
                output_path: None,
                format: PhotoCaptureFormat::Jpeg,
                preserve_exif: true,
            };
            let _ = client.take_photo(
                sid,
                opts,
                Box::new(move |res| match res {
                    Ok(photo) => {
                        let url = photo.file_path;
                        if !cb_mounted.load(Ordering::Acquire) {
                            revoke_blob_url(&url);
                            return;
                        }
                        let label = format!(
                            "Photo: {}x{} ts={} url={}",
                            photo.width, photo.height, photo.timestamp_ns, url
                        );
                        p_sig.set(label);
                        replace_tracked_url(&cb_url_slot, Some(url));
                    }
                    Err(err) => {
                        p_sig.set(format!("Photo failed: {err:?}"));
                    }
                }),
            );
        });
    }

    pub(super) fn toggle_recording(&self) {
        let sid = self.session_id.get();
        if sid == 0 {
            self.record_status
                .set("Recording: start camera first".to_owned());
            return;
        }
        if self.is_recording.get() {
            if self.is_stopping.get() {
                return;
            }
            self.is_stopping.set(true);
            self.record_status.set("Recording: stopping...".to_owned());
            let cb_mounted = Arc::clone(&self.mounted);
            let cb_url_slot = Arc::clone(&self.last_video_url);
            let cb_stopping = self.is_stopping.clone();
            let cb_rec_flag = self.is_recording.clone();
            let cb_r_sig = self.record_status.clone();
            let started = with_camera_client(&self.host, |client| {
                let _ = client.stop_recording(
                    sid,
                    Box::new(move |res| {
                        cb_stopping.set(false);
                        cb_rec_flag.set(false);
                        match res {
                            Ok(vid) => {
                                let url = vid.file_path;
                                if !cb_mounted.load(Ordering::Acquire) {
                                    revoke_blob_url(&url);
                                    return;
                                }
                                let label = format!(
                                    "Recorded: {}ms {}B {}x{} url={}",
                                    vid.duration_ms,
                                    vid.bytes_written,
                                    vid.width,
                                    vid.height,
                                    url
                                );
                                cb_r_sig.set(label);
                                replace_tracked_url(&cb_url_slot, Some(url));
                            }
                            Err(err) => {
                                cb_r_sig.set(format!("Stop recording failed: {err:?}"));
                            }
                        }
                    }),
                );
            });
            if started.is_none() {
                self.is_stopping.set(false);
            }
        } else {
            if self.is_starting_recording.get() {
                return;
            }
            self.is_starting_recording.set(true);
            self.record_status.set("Recording: starting...".to_owned());
            let my_epoch = self.open_epoch.load(Ordering::Acquire);
            let cb_mounted = Arc::clone(&self.mounted);
            let cb_epoch = Arc::clone(&self.open_epoch);
            let cb_starting = self.is_starting_recording.clone();
            let cb_rec_flag = self.is_recording.clone();
            let cb_r_sig = self.record_status.clone();
            let started = with_camera_client(&self.host, |client| {
                let opts = RecordingOptions {
                    output_path: "camera-clip.webm".to_owned(),
                    enable_audio: false,
                    max_duration_ms: 30_000,
                    max_file_size_bytes: 0,
                    video_bitrate_bps: 1_500_000,
                };
                let _ = client.start_recording(
                    sid,
                    opts,
                    Box::new(move |res| {
                        cb_starting.set(false);
                        let still_active = cb_mounted.load(Ordering::Acquire)
                            && cb_epoch.load(Ordering::Acquire) == my_epoch;
                        if !still_active {
                            return;
                        }
                        match res {
                            Ok(()) => {
                                cb_rec_flag.set(true);
                                cb_r_sig.set(format!("Recording active · session={sid}"));
                            }
                            Err(err) => {
                                cb_r_sig.set(format!("Start recording failed: {err:?}"));
                            }
                        }
                    }),
                );
            });
            if started.is_none() {
                self.is_starting_recording.set(false);
            }
        }
    }
}
