//! Session, capture, L4 pro optics, preview presentation, and hardware inventory cards.

use dioxus_signals::{ReadableExt, WritableExt};
use nve_camera::{CameraWhiteBalanceMode, DirectCameraClient};
use nve_dioxus::prelude::*;
use nve_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator,
};

use crate::actions::{
    open_camera_session, stop_camera_session, switch_camera_device, toggle_stream_active,
    trigger_start_recording, trigger_stop_recording, trigger_take_photo,
    trigger_toggle_pause_recording,
};
use crate::state::{
    cycle_in_ring, flash_label, invoke_camera, orientation_label, photo_format_label, torch_label,
    CameraDemoSignals, CameraLifetime, FLASH_RING, MIRROR_RING, ORIENTATION_RING,
    PHOTO_FORMAT_RING, RESIZE_RING, TORCH_RING,
};

fn run_session_control(
    host: &DirectHostHandle,
    mut signals: CameraDemoSignals,
    label: &str,
    op: impl FnOnce(&DirectCameraClient, u32) -> Result<(), nve_abi::NveModStatus>,
) -> bool {
    let sid = *signals.session_id.read();
    if sid == 0 {
        signals.set_status(format!("{label}: start camera first"));
        return false;
    }
    match invoke_camera(host, |client| op(client, sid)) {
        Some(Ok(())) => {
            signals.set_status(format!("{label} applied"));
            true
        }
        Some(Err(err)) => {
            signals.set_status(format!("{label} failed: {err:?}"));
            false
        }
        None => {
            signals.set_status("Direct camera host unavailable");
            false
        }
    }
}

#[component]
pub fn SessionAndCaptureControls(signals: CameraDemoSignals, life: CameraLifetime) -> Element {
    let theme = use_theme();
    let host = use_direct_host();

    let cur_sid = *signals.session_id.read();
    let paused = *signals.stream_paused.read();
    let recording = *signals.is_recording.read();
    let rec_paused = *signals.recording_paused.read();
    let hdr_on = *signals.recording_hdr.read();
    let audio_on = *signals.recording_audio.read();
    let fmt = *signals.photo_format.read();
    let flash = *signals.photo_flash.read();
    let exif_on = *signals.preserve_exif.read();
    let photo_text = signals.photo_summary.read().clone();
    let rec_text = signals.recording_summary.read().clone();

    let h_start = host.clone();
    let h_pause = host.clone();
    let h_stop = host.clone();
    let h_switch = host.clone();
    let h_photo = host.clone();
    let h_rec = host.clone();
    let h_rec_pause = host.clone();
    let h_rec_stop = host;

    let l_start = life.clone();
    let l_stop = life.clone();
    let l_switch = life.clone();
    let l_photo = life.clone();
    let l_rec = life.clone();
    let l_rec_stop = life;

    let mut sig_fmt = signals;
    let mut sig_flash = signals;
    let mut sig_exif = signals;
    let mut sig_hdr = signals;
    let mut sig_audio = signals;

    rsx! {
        Card {
            test_id: Some("cam-session-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(14.0),
            gap: Some(12.0),

            text {
                nve_style: TypedStyle::new()
                    .font_size(theme.typography.heading.size)
                    .line_height_ratio(theme.typography.heading.line_height)
                    .font_weight(700)
                    .color(theme.text.primary),
                "Session, Photo & Video Capture"
            }

            // Session lifecycle & device switcher
            view {
                nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-start".to_owned()),
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |_| open_camera_session(&h_start, signals, &l_start),
                    text { "Start Camera" }
                }
                Button {
                    test_id: Some("cam-btn-pause-stream".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| toggle_stream_active(&h_pause, signals),
                    text { if paused { "Resume Stream" } else { "Pause Stream" } }
                }
                Button {
                    test_id: Some("cam-btn-stop".to_owned()),
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Sm,
                    on_press: move |_| stop_camera_session(&h_stop, signals, &l_stop),
                    text { "Stop Camera" }
                }
                Button {
                    test_id: Some("cam-btn-switch".to_owned()),
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |_| switch_camera_device(&h_switch, signals, &l_switch),
                    text { "Switch Camera" }
                }
            }

            Separator {}

            // Still photo controls
            view {
                nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-photo".to_owned()),
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |_| trigger_take_photo(&h_photo, signals, &l_photo),
                    text { "Take Photo" }
                }
                Button {
                    test_id: Some("cam-btn-photo-format".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = cycle_in_ring(*sig_fmt.photo_format.read(), &PHOTO_FORMAT_RING);
                        let _ = sig_fmt.photo_format.try_write().map(|mut w| *w = next);
                    },
                    text { "Format: {photo_format_label(fmt)}" }
                }
                Button {
                    test_id: Some("cam-btn-flash".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = cycle_in_ring(*sig_flash.photo_flash.read(), &FLASH_RING);
                        let _ = sig_flash.photo_flash.try_write().map(|mut w| *w = next);
                    },
                    text { "Flash: {flash_label(flash)}" }
                }
                Button {
                    test_id: Some("cam-btn-exif".to_owned()),
                    variant: if exif_on { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = !*sig_exif.preserve_exif.read();
                        let _ = sig_exif.preserve_exif.try_write().map(|mut w| *w = next);
                    },
                    text { if exif_on { "Preserve EXIF: On" } else { "Preserve EXIF: Off" } }
                }
            }

            text {
                test_id: "cam-photo-readout",
                nve_style: TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .line_height_ratio(theme.typography.caption.line_height)
                    .color(theme.text.secondary)
                    .min_width_px(0.0)
                    .overflow_wrap(OverflowWrap::Anywhere),
                "{photo_text}"
            }

            Separator {}

            // Video recording controls
            view {
                nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-rec-start".to_owned()),
                    variant: if recording { ButtonVariant::Secondary } else { ButtonVariant::Primary },
                    size: ButtonSize::Sm,
                    on_press: move |_| trigger_start_recording(&h_rec, signals, &l_rec),
                    text { if recording { "Recording…" } else { "Record" } }
                }
                Button {
                    test_id: Some("cam-btn-rec-pause".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| trigger_toggle_pause_recording(&h_rec_pause, signals),
                    text { if rec_paused { "Resume Rec" } else { "Pause Rec" } }
                }
                Button {
                    test_id: Some("cam-btn-rec-stop".to_owned()),
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Sm,
                    on_press: move |_| trigger_stop_recording(&h_rec_stop, signals, &l_rec_stop),
                    text { "Stop Rec" }
                }
                Button {
                    test_id: Some("cam-btn-toggle-hdr".to_owned()),
                    variant: if hdr_on { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = !*sig_hdr.recording_hdr.read();
                        let _ = sig_hdr.recording_hdr.try_write().map(|mut w| *w = next);
                    },
                    text { if hdr_on { "HDR: On" } else { "HDR: Off" } }
                }
                Button {
                    test_id: Some("cam-btn-toggle-audio".to_owned()),
                    variant: if audio_on { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = !*sig_audio.recording_audio.read();
                        let _ = sig_audio.recording_audio.try_write().map(|mut w| *w = next);
                    },
                    text { if audio_on { "Audio: On" } else { "Audio: Off" } }
                }
                Badge {
                    label: if cur_sid != 0 { format!("Session #{cur_sid}") } else { "No Session".to_owned() },
                    variant: if cur_sid != 0 { BadgeVariant::Success } else { BadgeVariant::Neutral },
                }
            }

            text {
                test_id: "cam-record-readout",
                nve_style: TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .line_height_ratio(theme.typography.caption.line_height)
                    .color(theme.text.secondary)
                    .min_width_px(0.0)
                    .overflow_wrap(OverflowWrap::Anywhere),
                "{rec_text}"
            }
        }
    }
}

#[component]
pub fn ProOpticsAndPreviewControls(signals: CameraDemoSignals) -> Element {
    let theme = use_theme();
    let host = use_direct_host();

    let zoom = *signals.zoom_factor.read();
    let ramping = *signals.zoom_ramping.read();
    let torch = *signals.torch_mode.read();
    let ev_bias = *signals.exposure_ev.read();
    let wb_label = signals.wb_label.read().clone();
    let locked_3a = *signals.locked_3a.read();
    let fit = *signals.fit_mode.read();
    let mirror = *signals.mirror_mode.read();
    let orient = *signals.orientation_lock.read();

    let mut sig_zoom = signals;
    let mut sig_ramp = signals;
    let mut sig_cancel = signals;
    let mut sig_torch = signals;
    let mut sig_ev = signals;
    let mut sig_wb = signals;
    let mut sig_3a = signals;
    let mut sig_fit = signals;
    let mut sig_mirror = signals;
    let mut sig_orient = signals;

    let h_z1 = host.clone();
    let h_z15 = host.clone();
    let h_z2 = host.clone();
    let h_z3 = host.clone();
    let h_ramp = host.clone();
    let h_cancel = host.clone();
    let h_torch = host.clone();
    let h_ev_neg = host.clone();
    let h_ev_zero = host.clone();
    let h_ev_pos = host.clone();
    let h_iso200 = host.clone();
    let h_iso800 = host.clone();
    let h_wb_auto = host.clone();
    let h_wb_day = host.clone();
    let h_wb_tung = host.clone();
    let h_wb_lock = host.clone();
    let h_3a = host.clone();
    let h_focus = host;

    rsx! {
        Card {
            test_id: Some("cam-pro-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(14.0),
            gap: Some(12.0),

            text {
                nve_style: TypedStyle::new()
                    .font_size(theme.typography.heading.size)
                    .line_height_ratio(theme.typography.heading.line_height)
                    .font_weight(700)
                    .color(theme.text.primary),
                "L4 Pro Optics & Preview Presentation"
            }

            // Zoom presets + smooth ramp
            view {
                nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                for (id, factor, label) in [
                    ("cam-zoom-1x", 1.0f32, "1.0x"),
                    ("cam-zoom-15x", 1.5f32, "1.5x"),
                    ("cam-zoom-2x", 2.0f32, "2.0x"),
                    ("cam-zoom-3x", 3.0f32, "3.0x"),
                ] {
                    {
                        let h = match id {
                            "cam-zoom-1x" => h_z1.clone(),
                            "cam-zoom-15x" => h_z15.clone(),
                            "cam-zoom-2x" => h_z2.clone(),
                            _ => h_z3.clone(),
                        };
                        let active = (zoom - factor).abs() < 0.05;
                        rsx! {
                            Button {
                                key: "{id}",
                                test_id: Some(id.to_owned()),
                                variant: if active { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Sm,
                                on_press: move |_| {
                                    if run_session_control(&h, sig_zoom, &format!("Zoom {label}"), |c, sid| c.set_zoom(sid, factor)) {
                                        let _ = sig_zoom.zoom_factor.try_write().map(|mut w| *w = factor);
                                        let _ = sig_zoom.zoom_ramping.try_write().map(|mut w| *w = false);
                                    }
                                },
                                text { "{label}" }
                            }
                        }
                    }
                }
                Button {
                    test_id: Some("cam-zoom-ramp".to_owned()),
                    variant: if ramping { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        if run_session_control(&h_ramp, sig_ramp, "Zoom ramp 1x->2x", |c, sid| c.ramp_zoom(sid, 2.0, 2.0)) {
                            let _ = sig_ramp.zoom_factor.try_write().map(|mut w| *w = 2.0);
                            let _ = sig_ramp.zoom_ramping.try_write().map(|mut w| *w = true);
                        }
                    },
                    text { "Ramp 1x→2x" }
                }
                Button {
                    test_id: Some("cam-zoom-cancel".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        if run_session_control(&h_cancel, sig_cancel, "Cancel zoom ramp", |c, sid| c.cancel_zoom_ramp(sid)) {
                            let _ = sig_cancel.zoom_ramping.try_write().map(|mut w| *w = false);
                        }
                    },
                    text { "Cancel Ramp" }
                }
            }

            Separator {}

            // 3A, torch, EV bias, manual exposure & white balance
            view {
                nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-torch".to_owned()),
                    variant: if torch != nve_camera::CameraTorchMode::Off { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = cycle_in_ring(*sig_torch.torch_mode.read(), &TORCH_RING);
                        if run_session_control(&h_torch, sig_torch, &format!("Torch {}", torch_label(next)), |c, sid| c.set_torch(sid, next)) {
                            let _ = sig_torch.torch_mode.try_write().map(|mut w| *w = next);
                        }
                    },
                    text { "Torch: {torch_label(torch)}" }
                }
                for (id, ev, label) in [
                    ("cam-ev-neg", -1.0f32, "EV -1.0"),
                    ("cam-ev-zero", 0.0f32, "EV 0.0"),
                    ("cam-ev-pos", 1.0f32, "EV +1.0"),
                ] {
                    {
                        let h = match id {
                            "cam-ev-neg" => h_ev_neg.clone(),
                            "cam-ev-zero" => h_ev_zero.clone(),
                            _ => h_ev_pos.clone(),
                        };
                        let active = (ev_bias - ev).abs() < 0.05;
                        rsx! {
                            Button {
                                key: "{id}",
                                test_id: Some(id.to_owned()),
                                variant: if active { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                                size: ButtonSize::Sm,
                                on_press: move |_| {
                                    if run_session_control(&h, sig_ev, label, |c, sid| c.set_exposure_bias(sid, ev)) {
                                        let _ = sig_ev.exposure_ev.try_write().map(|mut w| *w = ev);
                                    }
                                },
                                text { "{label}" }
                            }
                        }
                    }
                }
                Button {
                    test_id: Some("cam-exp-iso200".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let _ = run_session_control(&h_iso200, signals, "Manual ISO 200 · 1/120s", |c, sid| {
                            c.set_manual_exposure(sid, 200.0, 8_333_333)
                        });
                    },
                    text { "ISO 200 · 1/120s" }
                }
                Button {
                    test_id: Some("cam-exp-iso800".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let _ = run_session_control(&h_iso800, signals, "Manual ISO 800 · 1/60s", |c, sid| {
                            c.set_manual_exposure(sid, 800.0, 16_666_667)
                        });
                    },
                    text { "ISO 800 · 1/60s" }
                }
            }

            // White balance, 3A lock, focus center
            view {
                nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                for (id, mode, temp_k, label) in [
                    ("cam-wb-auto", CameraWhiteBalanceMode::Auto, 5500.0f32, "WB: Auto"),
                    ("cam-wb-daylight", CameraWhiteBalanceMode::Manual, 5600.0f32, "Daylight 5600K"),
                    ("cam-wb-tungsten", CameraWhiteBalanceMode::Manual, 3200.0f32, "Tungsten 3200K"),
                    ("cam-wb-locked", CameraWhiteBalanceMode::Locked, 5500.0f32, "WB: Locked"),
                ] {
                    {
                        let h = match id {
                            "cam-wb-auto" => h_wb_auto.clone(),
                            "cam-wb-daylight" => h_wb_day.clone(),
                            "cam-wb-tungsten" => h_wb_tung.clone(),
                            _ => h_wb_lock.clone(),
                        };
                        let active = wb_label == label;
                        rsx! {
                            Button {
                                key: "{id}",
                                test_id: Some(id.to_owned()),
                                variant: if active { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                                size: ButtonSize::Sm,
                                on_press: move |_| {
                                    if run_session_control(&h, sig_wb, label, |c, sid| c.set_white_balance(sid, mode, temp_k, 0.0)) {
                                        let _ = sig_wb.wb_mode.try_write().map(|mut w| *w = mode);
                                        let _ = sig_wb.wb_label.try_write().map(|mut w| *w = label.to_owned());
                                    }
                                },
                                text { "{label}" }
                            }
                        }
                    }
                }
                Button {
                    test_id: Some("cam-btn-3a-lock".to_owned()),
                    variant: if locked_3a { ButtonVariant::Primary } else { ButtonVariant::Outline },
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = !*sig_3a.locked_3a.read();
                        if run_session_control(&h_3a, sig_3a, if next { "3A Lock On" } else { "3A Lock Off" }, |c, sid| {
                            c.set_3a_lock(sid, next, next, next)
                        }) {
                            let _ = sig_3a.locked_3a.try_write().map(|mut w| *w = next);
                        }
                    },
                    text { if locked_3a { "3A Lock: Locked" } else { "3A Lock: Unlocked" } }
                }
                Button {
                    test_id: Some("cam-btn-focus".to_owned()),
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let _ = run_session_control(&h_focus, signals, "Focus Center (0.5, 0.5)", |c, sid| {
                            c.focus_point(sid, 0.5, 0.5)
                        });
                    },
                    text { "Focus Center" }
                }
            }

            Separator {}

            // Preview presentation table controls
            view {
                nve_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-fit".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = cycle_in_ring(*sig_fit.fit_mode.read(), &RESIZE_RING);
                        let _ = sig_fit.fit_mode.try_write().map(|mut w| *w = next);
                    },
                    text { "Fit: {fit.as_str()}" }
                }
                Button {
                    test_id: Some("cam-btn-mirror".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = cycle_in_ring(*sig_mirror.mirror_mode.read(), &MIRROR_RING);
                        let _ = sig_mirror.mirror_mode.try_write().map(|mut w| *w = next);
                    },
                    text { "Mirror: {mirror.as_str()}" }
                }
                Button {
                    test_id: Some("cam-btn-orientation".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = cycle_in_ring(*sig_orient.orientation_lock.read(), &ORIENTATION_RING);
                        let _ = sig_orient.orientation_lock.try_write().map(|mut w| *w = next);
                    },
                    text { "Orientation: {orientation_label(orient)}" }
                }
            }
        }
    }
}
