//! Interactive Camera preview, still-photo capture & video recording showcase card for Kitchen Sink.
//!
//! Dogfoods the split Camera architecture (`DirectCameraClient` over `NV_IFACE_DIRECT_HOST = 6`
//! for control plane + `CameraPreviewTable` `"nv.camera.preview"` for presentation).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_host, use_direct_session_event, DirectHostHandle};
use nativeview_camera::{
    CameraFlashMode, CameraLensKind, CameraMirrorMode, CameraOrientationLock,
    CameraPhotoQualityPrioritization, CameraPosition, CameraPreviewTable, CameraResizeMode,
    CameraSessionConfig, CameraStabilizationMode, CameraTorchMode, DirectCameraClient,
    PhotoCaptureFormat, PhotoCaptureOptions, RecordingOptions, EVENT_RECORDING_PROGRESS,
    NV_MOD_CAMERA_SERVICE_ID,
};
use nativeview_reactive::{on_cleanup, use_shared_signal, LocalSignal, SharedSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overflow, OverflowWrap};
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
};
use nativeview_view::{component, table_effect, view, AriaProps, View};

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

#[component]
pub fn CameraShowcaseCard() -> impl View {
    let direct_host = use_direct_host();

    let session_id = SharedSignal::new(0u32);
    let session_id_rx = use_shared_signal(&session_id);
    let pending_open_req = SharedSignal::new(None::<u64>);
    let is_stopping = SharedSignal::new(false);
    let mounted = Arc::new(AtomicBool::new(true));
    let open_epoch = Arc::new(AtomicU64::new(0));
    let last_photo_url = Arc::new(Mutex::new(None::<String>));
    let last_video_url = Arc::new(Mutex::new(None::<String>));

    let fit_mode = LocalSignal::new(CameraResizeMode::Cover);
    let mirror_mode = LocalSignal::new(CameraMirrorMode::Auto);
    let is_recording = SharedSignal::new(false);
    let is_recording_rx = use_shared_signal(&is_recording);
    let status_text = SharedSignal::new("Idle · click Start Camera to open a live stream".to_owned());
    let status_text_rx = use_shared_signal(&status_text);
    let photo_status = SharedSignal::new("Photo: none captured yet".to_owned());
    let photo_status_rx = use_shared_signal(&photo_status);
    let record_status = SharedSignal::new("Recording: idle".to_owned());
    let record_status_rx = use_shared_signal(&record_status);

    // Live recording progress telemetry filtered strictly to this card's active session_id
    // (two mounted CameraShowcaseCards never cross-talk).
    let progress_rec_status = record_status.clone();
    let progress_sid_rx = session_id_rx.clone();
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

    // Ensure any pending open, open camera stream, and retained blob: URLs are released on unmount.
    let drop_host = direct_host.clone();
    let drop_mounted = Arc::clone(&mounted);
    let drop_epoch = Arc::clone(&open_epoch);
    let drop_photo_url = Arc::clone(&last_photo_url);
    let drop_video_url = Arc::clone(&last_video_url);
    let drop_pending = pending_open_req.clone();
    let drop_sid = session_id.clone();
    on_cleanup(move || {
        drop_mounted.store(false, Ordering::Release);
        drop_epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(req_id) = drop_pending.get() {
            let _ = with_camera_client(&drop_host, |c| c.cancel(req_id));
        }
        let sid = drop_sid.get();
        if sid != 0 {
            let _ = with_camera_client(&drop_host, |c| {
                let _ = c.close_session(sid);
            });
        }
        replace_tracked_url(&drop_photo_url, None);
        replace_tracked_url(&drop_video_url, None);
    });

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

    let badge_sid_rx = session_id_rx.clone();
    let badge_var_sid_rx = session_id_rx.clone();
    let preview_sid_rx = session_id_rx.clone();
    let overlay_sid_rx = session_id_rx;
    let overlay_rec_rx = is_recording_rx.clone();
    let rec_btn_var_rx = is_recording_rx.clone();
    let rec_btn_lbl_rx = is_recording_rx;

    let start_sid = session_id.clone();
    let start_pend = pending_open_req.clone();
    let start_status = status_text.clone();

    let stop_sid = session_id.clone();
    let stop_pend = pending_open_req;
    let stop_status = status_text;
    let stop_rec = is_recording.clone();
    let stop_stopping = is_stopping.clone();

    let photo_sid = session_id.clone();
    let photo_st = photo_status;

    let rec_sid = session_id;
    let rec_st = record_status;
    let rec_flag_outer = is_recording;
    let rec_stopping_outer = is_stopping;

    view! {
        Card(
            test_id: "ks-camera-card",
            variant: CardVariant::Outlined,
            padding: 16.0,
            gap: 12.0,
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Text(
                    "Live Camera Preview, Photo & Video",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.title.size)
                            .line_height_ratio(theme.typography.title.line_height)
                            .font_weight(700)
                            .color(theme.text.primary)
                    },
                )
                Badge(
                    label: move || {
                        let sid = badge_sid_rx.get();
                        if sid != 0 {
                            format!("Session #{sid}")
                        } else {
                            "Stopped".to_owned()
                        }
                    },
                    variant: move || {
                        if badge_var_sid_rx.get() != 0 {
                            BadgeVariant::Success
                        } else {
                            BadgeVariant::Neutral
                        }
                    },
                )
            }

            // Clipped rounded camera viewport with translucent NV badge composited above <video>.
            Node(style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .position_relative()
                    .width_pct(100.0)
                    .height_px(240.0)
                    .radius(12.0)
                    .overflow(Overflow::Hidden)
                    .bg(theme.surface.sunken)
                    .border(1.0, theme.border.default)
            }) {
                Node(
                    test_id: "ks-camera-preview",
                    aria: AriaProps::new().label("Live camera video preview"),
                    with: table_effect(
                        move || (preview_sid_rx.get(), fit_mode.get(), mirror_mode.get()),
                        |tx, node, &(sid, fit, mirror)| {
                            tx.edit::<CameraPreviewTable>(node)
                                .session_id(sid)
                                .fit(fit)
                                .mirror(mirror)
                                .orientation_lock(CameraOrientationLock::Auto);
                        },
                    ),
                    style: TypedStyle::new().width_pct(100.0).height_pct(100.0),
                )
                Node(
                    test_id: "ks-camera-overlay-badge",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .position_absolute()
                            .inset_top_px(10.0)
                            .inset_left_px(10.0)
                            .z_index(2)
                            .padding_xy(10.0, 5.0)
                            .radius(999.0)
                            .bg(theme.surface.overlay)
                            .border(1.0, theme.border.subtle)
                    },
                ) {
                    Text(
                        move || {
                            let cur_sid = overlay_sid_rx.get();
                            let cur_rec = overlay_rec_rx.get();
                            let cur_fit = fit_mode.get();
                            let cur_mirror = mirror_mode.get();
                            if cur_sid != 0 {
                                if cur_rec {
                                    format!(
                                        "REC · #{} · {} · {}",
                                        cur_sid,
                                        cur_fit.as_str(),
                                        cur_mirror.as_str()
                                    )
                                } else {
                                    format!(
                                        "LIVE · #{} · {} · {}",
                                        cur_sid,
                                        cur_fit.as_str(),
                                        cur_mirror.as_str()
                                    )
                                }
                            } else {
                                format!("IDLE · {} · {}", cur_fit.as_str(), cur_mirror.as_str())
                            }
                        },
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .line_height_ratio(theme.typography.caption.line_height)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                }
            }

            // Interactive control bar
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    test_id: "ks-camera-start",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        if start_sid.get() != 0 || start_pend.get().is_some() {
                            return;
                        }
                        let my_epoch = start_epoch.fetch_add(1, Ordering::AcqRel) + 1;
                        let st_sig = start_status.clone();
                        let sid_sig = start_sid.clone();
                        let pend_sig = start_pend.clone();
                        let cb_mounted = Arc::clone(&start_mounted);
                        let cb_epoch = Arc::clone(&start_epoch);
                        st_sig.set("Opening camera session...".to_owned());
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
                                                // SAFETY: `env` resolves through generation-safe target lookup;
                                                // returns `None` if host already dropped.
                                                if let Some(c) = unsafe {
                                                    DirectCameraClient::from_env(env, cb_async)
                                                } {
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
                                if start_epoch.load(Ordering::Acquire) == my_epoch
                                    && start_sid.get() == 0
                                {
                                    pend_sig.set(Some(req_id));
                                }
                            }
                            Some(None) => {}
                            None => {
                                st_sig.set("Direct camera host unavailable".to_owned());
                            }
                        }
                    },
                ) {
                    Text("Start Camera")
                }
                Button(
                    test_id: "ks-camera-stop",
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        stop_epoch.fetch_add(1, Ordering::AcqRel);
                        let req_id = stop_pend.with_mut(|slot| slot.take());
                        if let Some(req_id) = req_id {
                            let _ = with_camera_client(&stop_host, |c| c.cancel(req_id));
                        }
                        let sid = stop_sid.get();
                        if sid != 0 {
                            let _ = with_camera_client(&stop_host, |c| c.close_session(sid));
                        }
                        stop_sid.set(0);
                        stop_rec.set(false);
                        stop_stopping.set(false);
                        stop_status.set("Stopped · stream released".to_owned());
                    },
                ) {
                    Text("Stop Camera")
                }
                Button(
                    test_id: "ks-camera-fit",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| fit_mode.set(next_fit(fit_mode.peek())),
                ) {
                    Text(move || format!("Fit: {}", fit_mode.get().as_str()))
                }
                Button(
                    test_id: "ks-camera-mirror",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| mirror_mode.set(next_mirror(mirror_mode.peek())),
                ) {
                    Text(move || format!("Mirror: {}", mirror_mode.get().as_str()))
                }
                Button(
                    test_id: "ks-camera-photo",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let sid = photo_sid.get();
                        if sid == 0 {
                            photo_st.set("Photo: start camera first".to_owned());
                            return;
                        }
                        let cb_mounted = Arc::clone(&photo_mounted);
                        let cb_url_slot = Arc::clone(&photo_url_slot);
                        let p_sig = photo_st.clone();
                        p_sig.set("Photo: capturing...".to_owned());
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
                                        p_sig.set(label);
                                        replace_tracked_url(&cb_url_slot, Some(url));
                                    }
                                    Err(err) => {
                                        p_sig.set(format!("Photo failed: {err:?}"));
                                    }
                                }),
                            );
                        });
                    },
                ) {
                    Text("Take Photo")
                }
                Button(
                    test_id: "ks-camera-record",
                    variant: move || {
                        if rec_btn_var_rx.get() {
                            ButtonVariant::Destructive
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let sid = rec_sid.get();
                        if sid == 0 {
                            rec_st.set("Recording: start camera first".to_owned());
                            return;
                        }
                        if rec_flag_outer.get() {
                            if rec_stopping_outer.get() {
                                return;
                            }
                            rec_stopping_outer.set(true);
                            rec_st.set("Recording: stopping...".to_owned());
                            let cb_mounted = Arc::clone(&rec_mounted);
                            let cb_url_slot = Arc::clone(&video_url_slot);
                            let cb_stopping = rec_stopping_outer.clone();
                            let cb_rec_flag = rec_flag_outer.clone();
                            let cb_r_sig = rec_st.clone();
                            let started = with_camera_client(&rec_host, |client| {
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
                                                cb_r_sig.set(format!(
                                                    "Stop recording failed: {err:?}"
                                                ));
                                            }
                                        }
                                    }),
                                );
                            });
                            if started.is_none() {
                                rec_stopping_outer.set(false);
                            }
                        } else {
                            let cb_rec_flag = rec_flag_outer.clone();
                            let cb_r_sig = rec_st.clone();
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
                                            cb_rec_flag.set(true);
                                            cb_r_sig.set(format!("Recording active · session={sid}"));
                                        }
                                        Err(err) => {
                                            cb_r_sig.set(format!(
                                                "Start recording failed: {err:?}"
                                            ));
                                        }
                                    }),
                                );
                            });
                        }
                    },
                ) {
                    Text(move || {
                        if rec_btn_lbl_rx.get() {
                            "Stop Recording"
                        } else {
                            "Record Video"
                        }
                    })
                }
            }

            // Live telemetry readouts (break-word safe for 390px mobile viewports)
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .gap(4.0),
            ) {
                Text(
                    move || status_text_rx.get(),
                    test_id: "ks-camera-status",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .color(theme.text.tertiary)
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::BreakWord)
                    },
                )
                Text(
                    move || photo_status_rx.get(),
                    test_id: "ks-camera-photo-status",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::Anywhere)
                    },
                )
                Text(
                    move || record_status_rx.get(),
                    test_id: "ks-camera-record-status",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::Anywhere)
                    },
                )
            }
        }
    }
}
