//! Direct-FFI camera session, permission, photo, and video recording actions.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use nativeview_app::DirectHostHandle;
use nativeview_camera::{
    CameraSessionState, DEFAULT_SNAPSHOT_QUALITY, DirectCameraClient, PhotoCaptureFormat,
    PhotoCaptureOptions, RecordingOptions, SnapshotOptions,
};

use crate::capture_options::{
    SnapshotTimer, format_captured_snapshot, hydrate_formats_for_active_device,
    next_snapshot_output_path,
};
use crate::format::{
    format_captured_photo, format_recorded_video, permission_label, photo_format_label,
};
use crate::state::{
    CameraDemoSignals, CameraDemoWriters, CameraLifetime, build_session_config, invoke_camera,
    next_photo_output_path, next_video_output_path, release_web_url, swap_blob_slot,
};

fn apply_inventory(client: &DirectCameraClient, writers: &CameraDemoWriters) {
    let caps = client.capabilities().ok();
    let perm = client.check_permission(true).ok();
    let devs = client.list_devices().unwrap_or_default();
    let _ = writers.capabilities.set(caps);
    if let Some(p) = perm {
        let _ = writers.permission.set(p);
    }
    let dev_len = devs.len();
    let _ = writers.devices.set(devs);
    if dev_len > 0 && writers.selected_device_idx.get() >= dev_len {
        let _ = writers.selected_device_idx.set(0);
    }
    hydrate_formats_for_active_device(client, writers);
    let sid = writers.session_id.get();
    if let Ok(fx) = client.get_video_effects(sid) {
        let _ = writers.video_effects.set(fx);
    }
}

pub fn refresh_host_inventory(host: &DirectHostHandle, signals: &CameraDemoSignals) -> bool {
    let writers = signals.writers();
    invoke_camera(host, |client| apply_inventory(client, &writers)).is_some()
}

pub fn request_camera_permission(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    signals.set_status("Requesting camera & microphone permission…");
    let writers = signals.writers();
    let life_cb = life.clone();
    let req_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let req_slot_cb = Arc::clone(&req_slot);
    let started = host.peek_env().and_then(|env| {
        let local_async = Arc::clone(host.local_async());
        let cb_async = Arc::clone(&local_async);
        // SAFETY: `env` stays valid while bound by the active host runtime.
        let client = unsafe { DirectCameraClient::from_env(env, local_async) }?;
        Some(client.request_permission(
            true,
            Box::new(move |res| {
                if let Some(id) = req_slot_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    life_cb.untrack_request(id);
                }
                if !life_cb.mounted.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(state) => {
                        let _ = writers.permission.set(state);
                        // SAFETY: `env` resolves through generation-safe target lookup.
                        if let Some(c) = unsafe { DirectCameraClient::from_env(env, cb_async) } {
                            apply_inventory(&c, &writers);
                        }
                        writers.set_status(format!("Permission: {}", permission_label(state)));
                    }
                    Err(err) => {
                        writers.set_status(format!("Permission request failed: {err:?}"));
                    }
                }
            }),
        ))
    });
    if let Some(Some(id)) = started {
        *req_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        life.track_request(Some(id));
    } else if started.is_none() {
        signals.set_status("Direct camera host unavailable");
    }
}

fn open_camera_with_env(
    env: nativeview_abi::NvDirectHostEnv,
    local_async: Arc<nativeview_abi::LocalAsyncTable>,
    writers: CameraDemoWriters,
    life: &CameraLifetime,
) {
    let my_epoch = life.epoch.fetch_add(1, Ordering::AcqRel) + 1;
    let existing = writers.session_id.get();
    // SAFETY: `env` stays valid while bound by the active host runtime.
    let Some(client) = (unsafe { DirectCameraClient::from_env(env, Arc::clone(&local_async)) })
    else {
        writers.set_status("Direct camera host unavailable");
        return;
    };
    if existing != 0 {
        let _ = client.close_session(existing);
        life.set_active_session(0);
        let _ = writers.session_id.set(0);
        writers.reset_transient_session_flags();
    }
    let cfg = build_session_config(writers.active_device().as_ref(), &writers);
    writers.set_status("Opening camera session…");
    let life_cb = life.clone();
    let cb_async = Arc::clone(&local_async);
    let req_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let req_slot_cb = Arc::clone(&req_slot);
    let started = client.open_session(
        cfg,
        Box::new(move |res| {
            if let Some(id) = req_slot_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
                life_cb.untrack_request(id);
            }
            let still_current = life_cb.mounted.load(Ordering::Acquire)
                && life_cb.epoch.load(Ordering::Acquire) == my_epoch;
            match res {
                Ok(sid) => {
                    if !still_current {
                        // SAFETY: `env` resolves through generation-safe target lookup.
                        if let Some(c) = unsafe { DirectCameraClient::from_env(env, cb_async) } {
                            let _ = c.close_session(sid);
                        }
                        return;
                    }
                    let _ = writers.session_id.set(sid);
                    life_cb.set_active_session(sid);
                    let _ = writers.session_state.set(CameraSessionState::Active);
                    hydrate_video_effects_from_env(env, cb_async, sid, &writers);
                    writers.reset_transient_session_flags();
                    writers.set_status(format!("Live · session #{sid}"));
                }
                Err(err) => {
                    if still_current {
                        writers.set_status(format!("Open camera failed: {err:?}"));
                    }
                }
            }
        }),
    );
    if let Some(id) = started {
        *req_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        life.track_request(Some(id));
    }
}

fn hydrate_video_effects_from_env(
    env: nativeview_abi::NvDirectHostEnv,
    local_async: Arc<nativeview_abi::LocalAsyncTable>,
    sid: u32,
    writers: &CameraDemoWriters,
) {
    // SAFETY: `env` resolves through generation-safe target lookup.
    if let Some(c) = unsafe { DirectCameraClient::from_env(env, local_async) }
        && let Ok(fx) = c.get_video_effects(sid)
    {
        let _ = writers.video_effects.set(fx);
    }
}

pub fn open_camera_session(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    let Some(env) = host.peek_env() else {
        signals.set_status("Direct camera host unavailable");
        return;
    };
    open_camera_with_env(env, Arc::clone(host.local_async()), signals.writers(), life);
}

pub fn switch_camera_device(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    let count = signals.devices.read().len();
    if count == 0 {
        signals.set_status("No camera devices available to switch");
        return;
    }
    let next_idx = (signals.selected_device_idx.peek() + 1) % count;
    signals.selected_device_idx.set(next_idx);
    let writers = signals.writers();
    let _ = invoke_camera(host, |client| {
        hydrate_formats_for_active_device(client, &writers);
    });
    let next_dev = writers.active_device();
    let dev_name = next_dev
        .as_ref()
        .map_or_else(|| "default".to_owned(), |d| d.name.clone());
    let target_sid = writers.session_id.get();
    if target_sid == 0 {
        signals.set_status(format!("Selected camera: {dev_name}"));
        return;
    }
    let req_epoch = life.epoch.load(Ordering::Acquire);
    let cfg = build_session_config(next_dev.as_ref(), &writers);
    signals.set_status(format!("Switching to {dev_name}…"));
    let life_cb = life.clone();
    let req_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let req_slot_cb = Arc::clone(&req_slot);
    let started = host.peek_env().and_then(|env| {
        let local_async = Arc::clone(host.local_async());
        let cb_async = Arc::clone(&local_async);
        // SAFETY: `env` stays valid while bound by the active host runtime.
        let client = unsafe { DirectCameraClient::from_env(env, local_async) }?;
        Some(client.configure_session(
            target_sid,
            cfg,
            Box::new(move |res| {
                if let Some(id) = req_slot_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    life_cb.untrack_request(id);
                }
                if !life_cb.is_session_current(req_epoch, target_sid) {
                    return;
                }
                match res {
                    Ok(()) => {
                        hydrate_video_effects_from_env(env, cb_async, target_sid, &writers);
                        writers.set_status(format!("Switched camera to {dev_name}"));
                    }
                    Err(_) => open_camera_with_env(env, cb_async, writers, &life_cb),
                }
            }),
        ))
    });
    if let Some(Some(id)) = started {
        *req_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        life.track_request(Some(id));
    }
}

pub fn stop_camera_session(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    life.epoch.fetch_add(1, Ordering::AcqRel);
    let pending: Vec<u64> = {
        let mut guard = life
            .pending_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        core::mem::take(&mut *guard)
    };
    let sid = signals.session_id.peek();
    let _ = invoke_camera(host, |client| {
        for req_id in pending {
            client.cancel(req_id);
        }
        if sid != 0 {
            let _ = client.close_session(sid);
        }
        if let Ok(fx) = client.get_video_effects(0) {
            signals.video_effects.set(fx);
        }
    });
    signals.session_id.set(0);
    life.set_active_session(0);
    signals.session_state.set(CameraSessionState::Closed);
    signals.reset_transient_session_flags();
    signals.set_status("Camera stopped · session released");
}

pub fn toggle_stream_active(host: &DirectHostHandle, signals: &CameraDemoSignals) {
    let sid = signals.session_id.peek();
    if sid == 0 {
        signals.set_status("Start camera before pausing/resuming");
        return;
    }
    let next_active = signals.stream_paused.peek();
    match invoke_camera(host, |c| -> Result<_, nativeview_abi::NvModStatus> {
        c.set_active(sid, next_active)?;
        Ok(c.get_video_effects(sid).ok())
    }) {
        Some(Ok(fx_opt)) => {
            if let Some(fx) = fx_opt {
                signals.video_effects.set(fx);
            }
            signals.stream_paused.set(!next_active);
            let next_state = if next_active {
                CameraSessionState::Active
            } else {
                CameraSessionState::Ready
            };
            signals.session_state.set(next_state);
            signals.set_status(if next_active {
                format!("Stream resumed · session #{sid}")
            } else {
                format!("Stream paused · session #{sid}")
            });
        }
        Some(Err(err)) => signals.set_status(format!("set_active failed: {err:?}")),
        None => signals.set_status("Direct camera host unavailable"),
    }
}

fn dispatch_photo_like(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
    sid: u32,
    pending_msg: String,
    format_result: impl FnOnce(
        Result<&nativeview_camera::CapturedPhoto, nativeview_abi::NvModStatus>,
    ) -> String
    + Send
    + 'static,
    start: impl FnOnce(
        &DirectCameraClient,
        u32,
        Box<
            dyn FnOnce(Result<nativeview_camera::CapturedPhoto, nativeview_abi::NvModStatus>)
                + Send,
        >,
    ) -> Option<u64>,
) {
    signals.photo_summary.set(pending_msg);
    let writers = signals.writers();
    let req_epoch = life.epoch.load(Ordering::Acquire);
    let life_cb = life.clone();
    let req_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let req_slot_cb = Arc::clone(&req_slot);
    let started = invoke_camera(host, |client| {
        start(
            client,
            sid,
            Box::new(move |res| {
                if let Some(id) = req_slot_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    life_cb.untrack_request(id);
                }
                let still_current = life_cb.is_session_current(req_epoch, sid);
                match res {
                    Ok(photo) => {
                        if !still_current {
                            release_web_url(&photo.file_path);
                            return;
                        }
                        let summary = format_result(Ok(&photo));
                        let _ = writers.photo_summary.set(summary);
                        swap_blob_slot(&life_cb.last_photo_url, Some(photo.file_path));
                    }
                    Err(err) => {
                        if still_current {
                            let msg = format_result(Err(err));
                            let _ = writers.photo_summary.set(msg);
                        }
                    }
                }
            }),
        )
    });
    if let Some(Some(id)) = started {
        *req_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        life.track_request(Some(id));
    }
}

pub fn trigger_take_photo(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    let sid = signals.session_id.peek();
    if sid == 0 {
        signals
            .photo_summary
            .set("Photo: start camera first".to_owned());
        return;
    }
    let fmt = signals.photo_format.peek();
    let opts = PhotoCaptureOptions {
        flash: signals.photo_flash.peek(),
        quality: signals.photo_quality.peek(),
        enable_hdr: signals.recording_hdr.peek(),
        enable_shutter_sound: true,
        output_path: next_photo_output_path(fmt),
        format: fmt,
        preserve_exif: signals.preserve_exif.peek(),
    };
    dispatch_photo_like(
        host,
        signals,
        life,
        sid,
        format!("Photo: capturing {}…", photo_format_label(fmt)),
        |res| match res {
            Ok(photo) => format_captured_photo(photo),
            Err(err) => format!("Photo capture failed: {err:?}"),
        },
        |client, sid, cb| client.take_photo(sid, opts, cb),
    );
}

pub fn trigger_take_snapshot(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    let sid = signals.session_id.peek();
    if sid == 0 {
        signals
            .photo_summary
            .set("Snapshot: start camera first".to_owned());
        return;
    }
    let fmt = match signals.photo_format.peek() {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        PhotoCaptureFormat::Heif => PhotoCaptureFormat::Heif,
        _ => PhotoCaptureFormat::Jpeg,
    };
    let opts = SnapshotOptions {
        quality: DEFAULT_SNAPSHOT_QUALITY,
        output_path: next_snapshot_output_path(fmt),
        format: fmt,
    };
    let timer = SnapshotTimer::start();
    dispatch_photo_like(
        host,
        signals,
        life,
        sid,
        format!(
            "Snapshot: grabbing {} preview frame…",
            photo_format_label(fmt)
        ),
        move |res| {
            let ms = timer.elapsed_ms();
            match res {
                Ok(photo) => format_captured_snapshot(photo, ms),
                Err(err) => format!("Snapshot failed ({ms:.1} ms): {err:?}"),
            }
        },
        |client, sid, cb| client.take_snapshot(sid, opts, cb),
    );
}

pub fn trigger_start_recording(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    let sid = signals.session_id.peek();
    if sid == 0 {
        signals
            .recording_summary
            .set("Video: start camera first".to_owned());
        return;
    }
    if signals.is_recording.peek() || signals.recording_starting.peek() {
        return;
    }
    signals.recording_starting.set(true);
    let opts = RecordingOptions {
        output_path: next_video_output_path(),
        enable_audio: signals.recording_audio.peek(),
        max_duration_ms: 120_000,
        max_file_size_bytes: 0,
        video_bitrate_bps: 4_000_000,
    };
    signals
        .recording_summary
        .set("Video: starting recording…".to_owned());
    let writers = signals.writers();
    let req_epoch = life.epoch.load(Ordering::Acquire);
    let life_cb = life.clone();
    let req_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let req_slot_cb = Arc::clone(&req_slot);
    let started = invoke_camera(host, |client| {
        client.start_recording(
            sid,
            opts,
            Box::new(move |res| {
                if let Some(id) = req_slot_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    life_cb.untrack_request(id);
                }
                if !life_cb.is_session_current(req_epoch, sid) {
                    return;
                }
                let _ = writers.recording_starting.set(false);
                match res {
                    Ok(()) => {
                        let _ = writers.is_recording.set(true);
                        let _ = writers.recording_paused.set(false);
                        let _ = writers
                            .recording_summary
                            .set(format!("Recording active · session #{sid}"));
                    }
                    Err(err) => {
                        let _ = writers
                            .recording_summary
                            .set(format!("Start recording failed: {err:?}"));
                    }
                }
            }),
        )
    });
    match started {
        Some(Some(id)) => {
            *req_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
            life.track_request(Some(id));
        }
        Some(None) => {}
        None => {
            signals.recording_starting.set(false);
        }
    }
}

pub fn trigger_toggle_pause_recording(host: &DirectHostHandle, signals: &CameraDemoSignals) {
    let sid = signals.session_id.peek();
    if sid == 0 || !signals.is_recording.peek() {
        return;
    }
    let currently_paused = signals.recording_paused.peek();
    let res = invoke_camera(host, |c| {
        if currently_paused {
            c.resume_recording(sid)
        } else {
            c.pause_recording(sid)
        }
    });
    match res {
        Some(Ok(())) => {
            signals.recording_paused.set(!currently_paused);
            signals.recording_summary.set(if currently_paused {
                format!("Recording resumed · session #{sid}")
            } else {
                format!("Recording paused · session #{sid}")
            });
        }
        Some(Err(err)) => {
            signals
                .recording_summary
                .set(format!("Pause/resume recording failed: {err:?}"));
        }
        None => {}
    }
}

pub fn trigger_stop_recording(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    let sid = signals.session_id.peek();
    if sid == 0 || !signals.is_recording.peek() || signals.recording_stopping.peek() {
        return;
    }
    signals.recording_stopping.set(true);
    signals
        .recording_summary
        .set("Video: finalizing recording…".to_owned());
    let writers = signals.writers();
    let req_epoch = life.epoch.load(Ordering::Acquire);
    let life_cb = life.clone();
    let req_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let req_slot_cb = Arc::clone(&req_slot);
    let started = invoke_camera(host, |client| {
        client.stop_recording(
            sid,
            Box::new(move |res| {
                if let Some(id) = req_slot_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    life_cb.untrack_request(id);
                }
                let still_current = life_cb.is_session_current(req_epoch, sid);
                if !still_current {
                    if let Ok(video) = res {
                        release_web_url(&video.file_path);
                    }
                    return;
                }
                let _ = writers.recording_stopping.set(false);
                let _ = writers.is_recording.set(false);
                let _ = writers.recording_paused.set(false);
                match res {
                    Ok(video) => {
                        let summary = format_recorded_video(&video);
                        let _ = writers.recording_summary.set(summary);
                        swap_blob_slot(&life_cb.last_video_url, Some(video.file_path));
                    }
                    Err(err) => {
                        let _ = writers
                            .recording_summary
                            .set(format!("Stop recording failed: {err:?}"));
                    }
                }
            }),
        )
    });
    match started {
        Some(Some(id)) => {
            *req_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
            life.track_request(Some(id));
        }
        Some(None) => {}
        None => {
            signals.recording_stopping.set(false);
        }
    }
}
