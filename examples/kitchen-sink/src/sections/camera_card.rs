//! Interactive Camera preview, still-photo capture & video recording showcase card for Kitchen Sink.
//!
//! Dogfoods the split Camera architecture (`DirectCameraClient` over `NV_IFACE_DIRECT_HOST = 6`
//! for control plane + `CameraPreviewTable` `"nv.camera.preview"` for presentation).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use dioxus_signals::{ReadableExt, Signal, SyncStorage, WritableExt};
use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_camera::{
    CameraFlashMode, CameraLensKind, CameraMirrorMode, CameraOrientationLock,
    CameraPhotoQualityPrioritization, CameraPosition, CameraPreviewTable, CameraResizeMode,
    CameraSessionConfig, CameraStabilizationMode, CameraTorchMode, DirectCameraClient,
    PhotoCaptureFormat, PhotoCaptureOptions, RecordingOptions, EVENT_RECORDING_PROGRESS,
    NV_MOD_CAMERA_SERVICE_ID,
};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{table_attr_fn, use_direct_session_event};
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
};

fn use_sync_signal<T: Send + Sync + 'static>(
    init: impl FnOnce() -> T,
) -> Signal<T, SyncStorage> {
    dioxus_core::use_hook(|| Signal::<T, SyncStorage>::new_maybe_sync(init()))
}

fn next_fit(mode: CameraResizeMode) -> CameraResizeMode {
    match mode {
        CameraResizeMode::Cover => CameraResizeMode::Contain,
        CameraResizeMode::Contain => CameraResizeMode::Fill,
        CameraResizeMode::Fill => CameraResizeMode::Cover,
    }
}

fn next_mirror(mode: CameraMirrorMode) -> CameraMirrorMode {
    match mode {
        CameraMirrorMode::Auto => CameraMirrorMode::Always,
        CameraMirrorMode::Always => CameraMirrorMode::Never,
        CameraMirrorMode::Never => CameraMirrorMode::Auto,
    }
}

fn revoke_blob_url(url: &str) {
    #[cfg(feature = "web")]
    nativeview_camera_web::revoke_object_url(url);
    #[cfg(not(feature = "web"))]
    let _ = url;
}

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

#[component]
pub fn CameraShowcaseCard() -> Element {
    let theme = use_theme();
    let direct_host = use_direct_host();

    let session_id = use_sync_signal(|| 0u32);
    let pending_open_req = use_sync_signal(|| None::<u64>);
    let is_stopping = use_sync_signal(|| false);
    let mounted = dioxus_core::use_hook(|| Arc::new(AtomicBool::new(true)));
    let open_epoch = dioxus_core::use_hook(|| Arc::new(AtomicU64::new(0)));
    let last_photo_url = dioxus_core::use_hook(|| Arc::new(Mutex::new(None::<String>)));
    let last_video_url = dioxus_core::use_hook(|| Arc::new(Mutex::new(None::<String>)));

    let mut fit_mode = use_signal(|| CameraResizeMode::Cover);
    let mut mirror_mode = use_signal(|| CameraMirrorMode::Auto);
    let is_recording = use_sync_signal(|| false);
    let status_text = use_sync_signal(|| "Idle · click Start Camera to open a live stream".to_owned());
    let photo_status = use_sync_signal(|| "Photo: none captured yet".to_owned());
    let record_status = use_sync_signal(|| "Recording: idle".to_owned());

    let cur_sid = *session_id.read();

    // Live recording progress telemetry filtered strictly to this card's active session_id
    // (two mounted CameraShowcaseCards never cross-talk).
    let mut progress_rec_status = record_status;
    use_direct_session_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_RECORDING_PROGRESS,
        Some(cur_sid).filter(|&s| s != 0),
        move |payload| {
            if let Ok(ev) = nativeview_camera::decode_camera_recording_progress(payload) {
                let _ = progress_rec_status.try_write().map(|mut w| {
                    *w = format!(
                        "Recording live · session={} · {}ms · {} B",
                        ev.session_id, ev.duration_ms, ev.bytes_written
                    );
                });
            }
        },
    );

    // Ensure any pending open, open camera stream, and retained blob: URLs are released on unmount.
    let drop_host = direct_host.clone();
    let drop_mounted = Arc::clone(&mounted);
    let drop_epoch = Arc::clone(&open_epoch);
    let drop_photo_url = Arc::clone(&last_photo_url);
    let drop_video_url = Arc::clone(&last_video_url);
    dioxus_core::use_drop(move || {
        drop_mounted.store(false, Ordering::Release);
        drop_epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(req_id) = pending_open_req.try_read().ok().and_then(|g| *g) {
            let _ = with_camera_client(&drop_host, |c| c.cancel(req_id));
        }
        let sid = session_id.try_read().map_or(0, |g| *g);
        if sid != 0 {
            let _ = with_camera_client(&drop_host, |c| {
                let _ = c.close_session(sid);
            });
        }
        replace_tracked_url(&drop_photo_url, None);
        replace_tracked_url(&drop_video_url, None);
    });
    let cur_fit = fit_mode();
    let cur_mirror = mirror_mode();
    let cur_recording = *is_recording.read();
    let cur_status = status_text.read().clone();
    let cur_photo = photo_status.read().clone();
    let cur_record = record_status.read().clone();

    let preview_table = table_attr_fn(move |tx, node| {
        tx.edit::<CameraPreviewTable>(node)
            .session_id(cur_sid)
            .fit(cur_fit)
            .mirror(cur_mirror)
            .orientation_lock(CameraOrientationLock::Auto);
    });

    let overlay_label = if cur_sid != 0 {
        if cur_recording {
            format!("REC · #{} · {} · {}", cur_sid, cur_fit.as_str(), cur_mirror.as_str())
        } else {
            format!("LIVE · #{} · {} · {}", cur_sid, cur_fit.as_str(), cur_mirror.as_str())
        }
    } else {
        format!("IDLE · {} · {}", cur_fit.as_str(), cur_mirror.as_str())
    };

    let start_host = direct_host.clone();
    let stop_host = direct_host.clone();
    let photo_host = direct_host.clone();
    let rec_host = direct_host;

    let start_mounted = Arc::clone(&mounted);
    let start_epoch = Arc::clone(&open_epoch);
    let stop_epoch = Arc::clone(&open_epoch);
    let photo_mounted = Arc::clone(&mounted);
    let photo_url_slot = Arc::clone(&last_photo_url);
    let rec_mounted = Arc::clone(&mounted);
    let video_url_slot = Arc::clone(&last_video_url);

    let text_primary = theme.text.primary;
    let text_muted = theme.text.tertiary;
    let ui_sz = theme.typography.ui.size;
    let ui_lh = theme.typography.ui.line_height;
    let cap_sz = theme.typography.caption.size;
    let cap_lh = theme.typography.caption.line_height;

    rsx! {
        Card {
            test_id: Some("ks-camera-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(16.0),
            gap: Some(12.0),

            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
                text {
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.title.size)
                        .line_height_ratio(theme.typography.title.line_height)
                        .font_weight(700)
                        .color(text_primary),
                    "Live Camera Preview, Photo & Video"
                }
                Badge {
                    label: if cur_sid != 0 { format!("Session #{cur_sid}") } else { "Stopped".to_owned() },
                    variant: if cur_sid != 0 { BadgeVariant::Success } else { BadgeVariant::Neutral },
                }
            }

            // Clipped rounded camera viewport with translucent NV badge composited above <video>.
            view {
                nv_style: TypedStyle::new()
                    .position_relative()
                    .width_pct(100.0)
                    .height_px(240.0)
                    .radius(12.0)
                    .overflow(Overflow::Hidden)
                    .bg(ColorRgba::rgba(14, 18, 26, 255))
                    .border(1.0, theme.border.default),
                view {
                    test_id: "ks-camera-preview",
                    accessibility_label: "Live camera video preview",
                    nv_table: preview_table,
                    nv_style: TypedStyle::new().width_pct(100.0).height_pct(100.0),
                }
                view {
                    test_id: "ks-camera-overlay-badge",
                    nv_style: TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(10.0)
                        .inset_left_px(10.0)
                        .z_index(2)
                        .padding_xy(10.0, 5.0)
                        .radius(999.0)
                        .bg(ColorRgba::rgba(12, 16, 24, 196))
                        .border(1.0, ColorRgba::rgba(255, 255, 255, 56)),
                    text {
                        nv_style: TypedStyle::new()
                            .font_size(cap_sz)
                            .line_height_ratio(cap_lh)
                            .font_weight(700)
                            .color(ColorRgba::WHITE),
                        "{overlay_label}"
                    }
                }
            }

            // Interactive control bar
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("ks-camera-start".to_owned()),
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        if *session_id.read() != 0 || pending_open_req.read().is_some() {
                            return;
                        }
                        let my_epoch = start_epoch.fetch_add(1, Ordering::AcqRel) + 1;
                        let mut st_sig = status_text;
                        let mut sid_sig = session_id;
                        let mut pend_sig = pending_open_req;
                        let cb_mounted = Arc::clone(&start_mounted);
                        let cb_epoch = Arc::clone(&start_epoch);
                        let _ = st_sig.try_write().map(|mut w| *w = "Opening camera session...".to_owned());
                        let started = start_host.peek_env().and_then(|env| {
                            let local_async = Arc::clone(start_host.local_async());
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
                                photo_quality_prioritization:
                                    CameraPhotoQualityPrioritization::Balanced,
                                max_photo_dimensions: None,
                            };
                            Some(client.open_session(
                                cfg,
                                Box::new(move |res| {
                                    let _ = pend_sig.try_write().map(|mut w| *w = None);
                                    let still_active = cb_mounted.load(Ordering::Acquire)
                                        && cb_epoch.load(Ordering::Acquire) == my_epoch;
                                    match res {
                                        Ok(id) => {
                                            if !still_active
                                                || sid_sig.try_write().map(|mut w| *w = id).is_err()
                                            {
                                                // SAFETY: `env` resolves through generation-safe target lookup;
                                                // returns `None` if host already dropped.
                                                if let Some(c) = unsafe {
                                                    DirectCameraClient::from_env(env, cb_async)
                                                } {
                                                    let _ = c.close_session(id);
                                                }
                                                return;
                                            }
                                            let _ = st_sig.try_write().map(|mut w| {
                                                *w = format!("Active · session={id}");
                                            });
                                        }
                                        Err(err) => {
                                            if still_active {
                                                let _ = st_sig.try_write().map(|mut w| {
                                                    *w = format!("Open failed: {err:?}");
                                                });
                                            }
                                        }
                                    }
                                }),
                            ))
                        });
                        match started {
                            Some(Some(req_id)) => {
                                if start_epoch.load(Ordering::Acquire) == my_epoch
                                    && *session_id.read() == 0
                                {
                                    let _ = pend_sig.try_write().map(|mut w| *w = Some(req_id));
                                }
                            }
                            Some(None) => {}
                            None => {
                                let _ = st_sig.try_write().map(|mut w| {
                                    *w = "Direct camera host unavailable".to_owned();
                                });
                            }
                        }
                    },
                    text { "Start Camera" }
                }
                Button {
                    test_id: Some("ks-camera-stop".to_owned()),
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        stop_epoch.fetch_add(1, Ordering::AcqRel);
                        let mut pend_sig = pending_open_req;
                        if let Some(req_id) = pend_sig.try_write().ok().and_then(|mut w| w.take()) {
                            let _ = with_camera_client(&stop_host, |c| c.cancel(req_id));
                        }
                        let sid = *session_id.read();
                        let mut st_sig = status_text;
                        let mut sid_sig = session_id;
                        let mut rec_sig = is_recording;
                        let mut stopping_sig = is_stopping;
                        if sid != 0 {
                            let _ = with_camera_client(&stop_host, |c| c.close_session(sid));
                        }
                        let _ = sid_sig.try_write().map(|mut w| *w = 0);
                        let _ = rec_sig.try_write().map(|mut w| *w = false);
                        let _ = stopping_sig.try_write().map(|mut w| *w = false);
                        let _ = st_sig.try_write().map(|mut w| *w = "Stopped · stream released".to_owned());
                    },
                    text { "Stop Camera" }
                }
                Button {
                    test_id: Some("ks-camera-fit".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| fit_mode.set(next_fit(fit_mode())),
                    text { "Fit: {cur_fit.as_str()}" }
                }
                Button {
                    test_id: Some("ks-camera-mirror".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| mirror_mode.set(next_mirror(mirror_mode())),
                    text { "Mirror: {cur_mirror.as_str()}" }
                }
                Button {
                    test_id: Some("ks-camera-photo".to_owned()),
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let sid = *session_id.read();
                        let mut p_sig = photo_status;
                        if sid == 0 {
                            let _ = p_sig.try_write().map(|mut w| *w = "Photo: start camera first".to_owned());
                            return;
                        }
                        let cb_mounted = Arc::clone(&photo_mounted);
                        let cb_url_slot = Arc::clone(&photo_url_slot);
                        let _ = p_sig.try_write().map(|mut w| *w = "Photo: capturing...".to_owned());
                        let _ = with_camera_client(&photo_host, |client| {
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
                                        if p_sig.try_write().map(|mut w| *w = label).is_err() {
                                            revoke_blob_url(&url);
                                            return;
                                        }
                                        replace_tracked_url(&cb_url_slot, Some(url));
                                    }
                                    Err(err) => {
                                        let _ = p_sig.try_write().map(|mut w| {
                                            *w = format!("Photo failed: {err:?}");
                                        });
                                    }
                                }),
                            );
                        });
                    },
                    text { "Take Photo" }
                }
                Button {
                    test_id: Some("ks-camera-record".to_owned()),
                    variant: if cur_recording { ButtonVariant::Destructive } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let sid = *session_id.read();
                        let mut r_sig = record_status;
                        let mut rec_flag = is_recording;
                        let mut stopping_sig = is_stopping;
                        if sid == 0 {
                            let _ = r_sig.try_write().map(|mut w| *w = "Recording: start camera first".to_owned());
                            return;
                        }
                        if *rec_flag.read() {
                            if *stopping_sig.read() {
                                return;
                            }
                            let _ = stopping_sig.try_write().map(|mut w| *w = true);
                            let _ = r_sig.try_write().map(|mut w| *w = "Recording: stopping...".to_owned());
                            let cb_mounted = Arc::clone(&rec_mounted);
                            let cb_url_slot = Arc::clone(&video_url_slot);
                            let started = with_camera_client(&rec_host, |client| {
                                let _ = client.stop_recording(
                                    sid,
                                    Box::new(move |res| {
                                        let _ = stopping_sig.try_write().map(|mut w| *w = false);
                                        let _ = rec_flag.try_write().map(|mut w| *w = false);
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
                                                if r_sig.try_write().map(|mut w| *w = label).is_err() {
                                                    revoke_blob_url(&url);
                                                    return;
                                                }
                                                replace_tracked_url(&cb_url_slot, Some(url));
                                            }
                                            Err(err) => {
                                                let _ = r_sig.try_write().map(|mut w| {
                                                    *w = format!("Stop recording failed: {err:?}");
                                                });
                                            }
                                        }
                                    }),
                                );
                            });
                            if started.is_none() {
                                let _ = stopping_sig.try_write().map(|mut w| *w = false);
                            }
                        } else {
                            let _ = with_camera_client(&rec_host, |client| {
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
                                    Box::new(move |res| match res {
                                        Ok(()) => {
                                            let _ = rec_flag.try_write().map(|mut w| *w = true);
                                            let _ = r_sig.try_write().map(|mut w| {
                                                *w = format!("Recording active · session={sid}");
                                            });
                                        }
                                        Err(err) => {
                                            let _ = r_sig.try_write().map(|mut w| {
                                                *w = format!("Start recording failed: {err:?}");
                                            });
                                        }
                                    }),
                                );
                            });
                        }
                    },
                    text {
                        if cur_recording { "Stop Recording" } else { "Record Video" }
                    }
                }
            }

            // Live telemetry readouts (break-word safe for 390px mobile viewports)
            view {
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .gap(4.0),
                text {
                    test_id: "ks-camera-status",
                    nv_style: TypedStyle::new()
                        .font_size(ui_sz)
                        .line_height_ratio(ui_lh)
                        .color(text_muted)
                        .min_width_px(0.0)
                        .overflow_wrap(OverflowWrap::BreakWord),
                    "{cur_status}"
                }
                text {
                    test_id: "ks-camera-photo-status",
                    nv_style: TypedStyle::new()
                        .font_size(cap_sz)
                        .line_height_ratio(cap_lh)
                        .color(text_muted)
                        .min_width_px(0.0)
                        .overflow_wrap(OverflowWrap::Anywhere),
                    "{cur_photo}"
                }
                text {
                    test_id: "ks-camera-record-status",
                    nv_style: TypedStyle::new()
                        .font_size(cap_sz)
                        .line_height_ratio(cap_lh)
                        .color(text_muted)
                        .min_width_px(0.0)
                        .overflow_wrap(OverflowWrap::Anywhere),
                    "{cur_record}"
                }
            }
        }
    }
}
