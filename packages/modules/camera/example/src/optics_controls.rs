//! L4 pro optics (zoom, ramp, torch, exposure, white balance, 3A lock, focus) and preview controls.

use dioxus_signals::{ReadableExt, WritableExt};
use nativeview_camera::{CameraWhiteBalanceMode, DirectCameraClient};
use nativeview_dioxus::prelude::*;
use nativeview_ui::{
    use_theme, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator,
};

use crate::state::{
    cycle_in_ring, invoke_camera, orientation_label, sampling_label, torch_label,
    CameraDemoSignals, MIRROR_RING, ORIENTATION_RING, RESIZE_RING, SAMPLING_RING, TORCH_RING,
};

fn run_session_control(
    host: &DirectHostHandle,
    mut signals: CameraDemoSignals,
    label: &str,
    op: impl FnOnce(&DirectCameraClient, u32) -> Result<(), nativeview_abi::NvModStatus>,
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
    let sampling = *signals.sampling_mode.read();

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
    let mut sig_sampling = signals;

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
                nv_style: TypedStyle::new()
                    .font_size(theme.typography.heading.size)
                    .line_height_ratio(theme.typography.heading.line_height)
                    .font_weight(700)
                    .color(theme.text.primary),
                "L4 Pro Optics & Preview Presentation"
            }

            // Zoom presets + smooth ramp
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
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
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-torch".to_owned()),
                    variant: if torch != nativeview_camera::CameraTorchMode::Off { ButtonVariant::Primary } else { ButtonVariant::Outline },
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
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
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
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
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
                Button {
                    test_id: Some("cam-btn-sampling".to_owned()),
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |_| {
                        let next = cycle_in_ring(*sig_sampling.sampling_mode.read(), &SAMPLING_RING);
                        let _ = sig_sampling.sampling_mode.try_write().map(|mut w| *w = next);
                    },
                    text { "Sampling: {sampling_label(sampling)}" }
                }
            }
        }
    }
}
