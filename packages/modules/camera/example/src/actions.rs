//! Direct-FFI camera session, permission, photo, and video recording actions.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use dioxus_signals::{ReadableExt, WritableExt};
use nativeview_camera::{
    CameraSessionState, DirectCameraClient, PhotoCaptureFormat, PhotoCaptureOptions,
    RecordingOptions, SnapshotOptions, DEFAULT_SNAPSHOT_QUALITY,
};
use nativeview_dioxus::DirectHostHandle;

use crate::capture_options::{
    format_captured_snapshot, hydrate_formats_for_active_device, next_snapshot_output_path,
    SnapshotTimer,
};
use crate::state::{
    build_session_config, format_captured_photo, format_recorded_video, invoke_camera,
    next_photo_output_path, next_video_output_path, permission_label, photo_format_label,
    release_web_url, swap_blob_slot, CameraDemoSignals, CameraLifetime,
};

fn apply_inventory(
    client: &DirectCameraClient,
    mut signals: CameraDemoSignals,
) {
    let caps = client.capabilities().ok();
    let perm = client.check_permission(true).ok();
    let devs = client.list_devices().unwrap_or_default();
    let _ = signals.capabilities.try_write().map(|mut w| *w = caps);
    if let Some(p) = perm {
        let _ = signals.permission.try_write().map(|mut w| *w = p);
    }
    let dev_len = devs.len();
    let _ = signals.devices.try_write().map(|mut w| *w = devs);
    if dev_len > 0 {
        let cur = *signals.selected_device_idx.read();
        if cur >= dev_len {
            let _ = signals.selected_device_idx.try_write().map(|mut w| *w = 0);
        }
    }
    hydrate_formats_for_active_device(client, signals);
    let sid = *signals.session_id.peek();
    if let Ok(fx) = client.get_video_effects(sid) {
        let _ = signals.video_effects.try_write().map(|mut w| *w = fx);
    }
}

pub fn refresh_host_inventory(host: &DirectHostHandle, signals: CameraDemoSignals) -> bool {
    invoke_camera(host, |client| apply_inventory(client, signals)).is_some()
}

pub fn request_camera_permission(
    host: &DirectHostHandle,
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
) {
    signals.set_status("Requesting camera & microphone permission…");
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
                        let _ = signals.permission.try_write().map(|mut w| *w = state);
                        // SAFETY: `env` resolves through generation-safe target lookup.
                        if let Some(c) = unsafe { DirectCameraClient::from_env(env, cb_async) } {
                            apply_inventory(&c, signals);
                        }
                        signals.set_status(format!("Permission: {}", permission_label(state)));
                    }
                    Err(err) => {
                        signals.set_status(format!("Permission request failed: {err:?}"));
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
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
) {
    let my_epoch = life.epoch.fetch_add(1, Ordering::AcqRel) + 1;
    let existing = *signals.session_id.read();
    // SAFETY: `env` stays valid while bound by the active host runtime.
    let Some(client) = (unsafe { DirectCameraClient::from_env(env, Arc::clone(&local_async)) })
    else {
        signals.set_status("Direct camera host unavailable");
        return;
    };
    if existing != 0 {
        let _ = client.close_session(existing);
        life.set_active_session(0);
        let _ = signals.session_id.try_write().map(|mut w| *w = 0);
        signals.reset_transient_session_flags();
    }
    let cfg = build_session_config(signals.active_device().as_ref(), signals);
    signals.set_status("Opening camera session…");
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
                    if !still_current
                        || signals.session_id.try_write().map(|mut w| *w = sid).is_err()
                    {
                        // SAFETY: `env` resolves through generation-safe target lookup.
                        if let Some(c) = unsafe { DirectCameraClient::from_env(env, cb_async) } {
                            let _ = c.close_session(sid);
                        }
                        return;
                    }
                    life_cb.set_active_session(sid);
                    let _ = signals
                        .session_state
                        .try_write()
                        .map(|mut w| *w = CameraSessionState::Active);
                    hydrate_video_effects_from_env(env, cb_async, sid, signals);
                    signals.reset_transient_session_flags();
                    signals.set_status(format!("Live · session #{sid}"));
                }
                Err(err) => {
                    if still_current {
                        signals.set_status(format!("Open camera failed: {err:?}"));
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
    mut signals: CameraDemoSignals,
) {
    // SAFETY: `env` resolves through generation-safe target lookup.
    if let Some(c) = unsafe { DirectCameraClient::from_env(env, local_async) }
        && let Ok(fx) = c.get_video_effects(sid)
    {
        let _ = signals.video_effects.try_write().map(|mut w| *w = fx);
    }
}

pub fn open_camera_session(
    host: &DirectHostHandle,
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
) {
    let Some(env) = host.peek_env() else {
        signals.set_status("Direct camera host unavailable");
        return;
    };
    open_camera_with_env(env, Arc::clone(host.local_async()), signals, life);
}

pub fn switch_camera_device(
    host: &DirectHostHandle,
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
) {
    let count = signals.devices.read().len();
    if count == 0 {
        signals.set_status("No camera devices available to switch");
        return;
    }
    let next_idx = (*signals.selected_device_idx.read() + 1) % count;
    let _ = signals
        .selected_device_idx
        .try_write()
        .map(|mut w| *w = next_idx);
    let _ = invoke_camera(host, |client| {
        hydrate_formats_for_active_device(client, signals);
    });
    let next_dev = signals.active_device();
    let dev_name = next_dev
        .as_ref()
        .map_or_else(|| "default".to_owned(), |d| d.name.clone());
    let target_sid = *signals.session_id.read();
    if target_sid == 0 {
        signals.set_status(format!("Selected camera: {dev_name}"));
        return;
    }
    let req_epoch = life.epoch.load(Ordering::Acquire);
    let cfg = build_session_config(next_dev.as_ref(), signals);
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
                        hydrate_video_effects_from_env(env, cb_async, target_sid, signals);
                        signals.set_status(format!("Switched camera to {dev_name}"));
                    }
                    Err(_) => open_camera_with_env(env, cb_async, signals, &life_cb),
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
    mut signals: CameraDemoSignals,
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
    let sid = *signals.session_id.read();
    let _ = invoke_camera(host, |client| {
        for req_id in pending { client.cancel(req_id); }
        if sid != 0 { let _ = client.close_session(sid); }
        if let Ok(fx) = client.get_video_effects(0) {
            let _ = signals.video_effects.try_write().map(|mut w| *w = fx);
        }
    });
    let _ = signals.session_id.try_write().map(|mut w| *w = 0);
    life.set_active_session(0);
    let _ = signals.session_state.try_write().map(|mut w| *w = CameraSessionState::Closed);
    signals.reset_transient_session_flags();
    signals.set_status("Camera stopped · session released");
}

pub fn toggle_stream_active(host: &DirectHostHandle, mut signals: CameraDemoSignals) {
    let sid = *signals.session_id.read();
    if sid == 0 {
        signals.set_status("Start camera before pausing/resuming");
        return;
    }
    let next_active = *signals.stream_paused.read();
    match invoke_camera(host, |c| -> Result<_, nativeview_abi::NvModStatus> {
        c.set_active(sid, next_active)?;
        Ok(c.get_video_effects(sid).ok())
    }) {
        Some(Ok(fx_opt)) => {
            if let Some(fx) = fx_opt { let _ = signals.video_effects.try_write().map(|mut w| *w = fx); }
            let _ = signals.stream_paused.try_write().map(|mut w| *w = !next_active);
            let next_state = if next_active { CameraSessionState::Active } else { CameraSessionState::Ready };
            let _ = signals.session_state.try_write().map(|mut w| *w = next_state);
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
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
    sid: u32,
    pending_msg: String,
    format_result: impl FnOnce(Result<&nativeview_camera::CapturedPhoto, nativeview_abi::NvModStatus>) -> String
        + Send
        + 'static,
    start: impl FnOnce(
        &DirectCameraClient,
        u32,
        Box<dyn FnOnce(Result<nativeview_camera::CapturedPhoto, nativeview_abi::NvModStatus>) + Send>,
    ) -> Option<u64>,
) {
    let _ = signals.photo_summary.try_write().map(|mut w| *w = pending_msg);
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
                        if signals.photo_summary.try_write().map(|mut w| *w = summary).is_err() {
                            release_web_url(&photo.file_path);
                            return;
                        }
                        swap_blob_slot(&life_cb.last_photo_url, Some(photo.file_path));
                    }
                    Err(err) => {
                        if still_current {
                            let msg = format_result(Err(err));
                            let _ = signals.photo_summary.try_write().map(|mut w| *w = msg);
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
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
) {
    let sid = *signals.session_id.read();
    if sid == 0 {
        let _ = signals
            .photo_summary
            .try_write()
            .map(|mut w| *w = "Photo: start camera first".to_owned());
        return;
    }
    let fmt = *signals.photo_format.read();
    let opts = PhotoCaptureOptions {
        flash: *signals.photo_flash.read(),
        quality: *signals.photo_quality.read(),
        enable_hdr: *signals.recording_hdr.read(),
        enable_shutter_sound: true,
        output_path: next_photo_output_path(fmt),
        format: fmt,
        preserve_exif: *signals.preserve_exif.read(),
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
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
) {
    let sid = *signals.session_id.read();
    if sid == 0 {
        let _ = signals
            .photo_summary
            .try_write()
            .map(|mut w| *w = "Snapshot: start camera first".to_owned());
        return;
    }
    let fmt = match *signals.photo_format.read() {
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
        format!("Snapshot: grabbing {} preview frame…", photo_format_label(fmt)),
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
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
) {
    let sid = *signals.session_id.read();
    if sid == 0 {
        let _ = signals
            .recording_summary
            .try_write()
            .map(|mut w| *w = "Video: start camera first".to_owned());
        return;
    }
    if *signals.is_recording.read() || *signals.recording_starting.read() {
        return;
    }
    let _ = signals
        .recording_starting
        .try_write()
        .map(|mut w| *w = true);
    let opts = RecordingOptions {
        output_path: next_video_output_path(),
        enable_audio: *signals.recording_audio.read(),
        max_duration_ms: 120_000,
        max_file_size_bytes: 0,
        video_bitrate_bps: 4_000_000,
    };
    let _ = signals
        .recording_summary
        .try_write()
        .map(|mut w| *w = "Video: starting recording…".to_owned());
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
                let _ = signals
                    .recording_starting
                    .try_write()
                    .map(|mut w| *w = false);
                match res {
                    Ok(()) => {
                        let _ = signals.is_recording.try_write().map(|mut w| *w = true);
                        let _ = signals.recording_paused.try_write().map(|mut w| *w = false);
                        let _ = signals.recording_summary.try_write().map(|mut w| {
                            *w = format!("Recording active · session #{sid}");
                        });
                    }
                    Err(err) => {
                        let _ = signals.recording_summary.try_write().map(|mut w| {
                            *w = format!("Start recording failed: {err:?}");
                        });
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
            let _ = signals
                .recording_starting
                .try_write()
                .map(|mut w| *w = false);
        }
    }
}

pub fn trigger_toggle_pause_recording(host: &DirectHostHandle, mut signals: CameraDemoSignals) {
    let sid = *signals.session_id.read();
    if sid == 0 || !*signals.is_recording.read() {
        return;
    }
    let currently_paused = *signals.recording_paused.read();
    let res = invoke_camera(host, |c| {
        if currently_paused {
            c.resume_recording(sid)
        } else {
            c.pause_recording(sid)
        }
    });
    match res {
        Some(Ok(())) => {
            let _ = signals
                .recording_paused
                .try_write()
                .map(|mut w| *w = !currently_paused);
            let _ = signals.recording_summary.try_write().map(|mut w| {
                *w = if currently_paused {
                    format!("Recording resumed · session #{sid}")
                } else {
                    format!("Recording paused · session #{sid}")
                };
            });
        }
        Some(Err(err)) => {
            let _ = signals.recording_summary.try_write().map(|mut w| {
                *w = format!("Pause/resume recording failed: {err:?}");
            });
        }
        None => {}
    }
}

pub fn trigger_stop_recording(
    host: &DirectHostHandle,
    mut signals: CameraDemoSignals,
    life: &CameraLifetime,
) {
    let sid = *signals.session_id.read();
    if sid == 0 || !*signals.is_recording.read() || *signals.recording_stopping.read() {
        return;
    }
    let _ = signals
        .recording_stopping
        .try_write()
        .map(|mut w| *w = true);
    let _ = signals
        .recording_summary
        .try_write()
        .map(|mut w| *w = "Video: finalizing recording…".to_owned());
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
                let _ = signals
                    .recording_stopping
                    .try_write()
                    .map(|mut w| *w = false);
                let _ = signals.is_recording.try_write().map(|mut w| *w = false);
                let _ = signals.recording_paused.try_write().map(|mut w| *w = false);
                match res {
                    Ok(video) => {
                        let summary = format_recorded_video(&video);
                        if signals
                            .recording_summary
                            .try_write()
                            .map(|mut w| *w = summary)
                            .is_err()
                        {
                            release_web_url(&video.file_path);
                            return;
                        }
                        swap_blob_slot(&life_cb.last_video_url, Some(video.file_path));
                    }
                    Err(err) => {
                        let _ = signals.recording_summary.try_write().map(|mut w| {
                            *w = format!("Stop recording failed: {err:?}");
                        });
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
            let _ = signals
                .recording_stopping
                .try_write()
                .map(|mut w| *w = false);
        }
    }
}
