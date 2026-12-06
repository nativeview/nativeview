//! L4 pro optics (zoom, ramp, torch, exposure, white balance, 3A lock, focus) and preview controls.

use nativeview_app::{DirectHostHandle, use_direct_host};
use nativeview_camera::{CameraTorchMode, CameraWhiteBalanceMode, DirectCameraClient};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator, use_theme};
use nativeview_view::{AnyView, View, component, view};

use crate::format::{
    MIRROR_RING, ORIENTATION_RING, RESIZE_RING, SAMPLING_RING, TORCH_RING, cycle_in_ring,
    orientation_label, sampling_label, torch_label,
};
use crate::state::{CameraDemoSignals, invoke_camera};

fn run_session_control(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    label: &str,
    op: impl FnOnce(&DirectCameraClient, u32) -> Result<(), nativeview_abi::NvModStatus>,
) -> bool {
    let sid = signals.session_id.peek();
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
pub fn ProOpticsAndPreviewControls(signals: CameraDemoSignals) -> impl View {
    let host = use_direct_host();

    let zoom_buttons: Vec<AnyView> = [
        ("cam-zoom-1x", 1.0f32, "1.0x"),
        ("cam-zoom-15x", 1.5f32, "1.5x"),
        ("cam-zoom-2x", 2.0f32, "2.0x"),
        ("cam-zoom-3x", 3.0f32, "3.0x"),
    ]
    .into_iter()
    .map(|(id, factor, label)| {
        let h = host.clone();
        let s_var = signals.clone();
        let s_cb = signals.clone();
        AnyView::new(view! {
            Button(
                test_id: id,
                variant: move || {
                    if (s_var.zoom_factor.get() - factor).abs() < 0.05 {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Outline
                    }
                },
                size: ButtonSize::Sm,
                on_press: move |()| {
                    if run_session_control(
                        &h,
                        &s_cb,
                        &format!("Zoom {label}"),
                        |c, sid| c.set_zoom(sid, factor),
                    ) {
                        s_cb.zoom_factor.set(factor);
                        s_cb.zoom_ramping.set(false);
                    }
                },
            ) {
                Text(label)
            }
        })
    })
    .collect();

    let ev_buttons: Vec<AnyView> = [
        ("cam-ev-neg", -1.0f32, "EV -1.0"),
        ("cam-ev-zero", 0.0f32, "EV 0.0"),
        ("cam-ev-pos", 1.0f32, "EV +1.0"),
    ]
    .into_iter()
    .map(|(id, ev, label)| {
        let h = host.clone();
        let s_var = signals.clone();
        let s_cb = signals.clone();
        AnyView::new(view! {
            Button(
                test_id: id,
                variant: move || {
                    if (s_var.exposure_ev.get() - ev).abs() < 0.05 {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Outline
                    }
                },
                size: ButtonSize::Sm,
                on_press: move |()| {
                    if run_session_control(&h, &s_cb, label, |c, sid| {
                        c.set_exposure_bias(sid, ev)
                    }) {
                        s_cb.exposure_ev.set(ev);
                    }
                },
            ) {
                Text(label)
            }
        })
    })
    .collect();

    let wb_buttons: Vec<AnyView> = [
        (
            "cam-wb-auto",
            CameraWhiteBalanceMode::Auto,
            5500.0f32,
            "WB: Auto",
        ),
        (
            "cam-wb-daylight",
            CameraWhiteBalanceMode::Manual,
            5600.0f32,
            "Daylight 5600K",
        ),
        (
            "cam-wb-tungsten",
            CameraWhiteBalanceMode::Manual,
            3200.0f32,
            "Tungsten 3200K",
        ),
        (
            "cam-wb-locked",
            CameraWhiteBalanceMode::Locked,
            5500.0f32,
            "WB: Locked",
        ),
    ]
    .into_iter()
    .map(|(id, mode, temp_k, label)| {
        let h = host.clone();
        let s_var = signals.clone();
        let s_cb = signals.clone();
        AnyView::new(view! {
            Button(
                test_id: id,
                variant: move || {
                    if s_var.wb_label.with(|cur| cur == label) {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Outline
                    }
                },
                size: ButtonSize::Sm,
                on_press: move |()| {
                    if run_session_control(&h, &s_cb, label, |c, sid| {
                        c.set_white_balance(sid, mode, temp_k, 0.0)
                    }) {
                        s_cb.wb_mode.set(mode);
                        s_cb.wb_label.set(label.to_owned());
                    }
                },
            ) {
                Text(label)
            }
        })
    })
    .collect();

    let h_ramp = host.clone();
    let h_cancel = host.clone();
    let h_torch = host.clone();
    let h_iso200 = host.clone();
    let h_iso800 = host.clone();
    let h_3a = host.clone();
    let h_focus = host;

    let s_ramp_var = signals.clone();
    let s_ramp_cb = signals.clone();
    let s_cancel = signals.clone();
    let s_torch_var = signals.clone();
    let s_torch_cb = signals.clone();
    let s_torch_lbl = signals.clone();
    let s_iso200 = signals.clone();
    let s_iso800 = signals.clone();
    let s_3a_var = signals.clone();
    let s_3a_cb = signals.clone();
    let s_3a_lbl = signals.clone();
    let s_focus = signals.clone();
    let s_fit_cb = signals.clone();
    let s_fit_lbl = signals.clone();
    let s_mirror_cb = signals.clone();
    let s_mirror_lbl = signals.clone();
    let s_orient_cb = signals.clone();
    let s_orient_lbl = signals.clone();
    let s_sampling_cb = signals.clone();
    let s_sampling_lbl = signals;

    view! {
        Card(
            test_id: "cam-pro-card",
            variant: CardVariant::Outlined,
            padding: 14.0,
            gap: 12.0,
        ) {
            Text(
                "L4 Pro Optics & Preview Presentation",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.heading.size)
                        .line_height_ratio(theme.typography.heading.line_height)
                        .font_weight(700)
                        .color(theme.text.primary)
                },
            )

            // Zoom presets + smooth ramp
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                {zoom_buttons}
                Button(
                    test_id: "cam-zoom-ramp",
                    variant: move || {
                        if s_ramp_var.zoom_ramping.get() {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        if run_session_control(
                            &h_ramp,
                            &s_ramp_cb,
                            "Zoom ramp 1x->2x",
                            |c, sid| c.ramp_zoom(sid, 2.0, 2.0),
                        ) {
                            s_ramp_cb.zoom_factor.set(2.0);
                            s_ramp_cb.zoom_ramping.set(true);
                        }
                    },
                ) {
                    Text("Ramp 1x→2x")
                }
                Button(
                    test_id: "cam-zoom-cancel",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        if run_session_control(
                            &h_cancel,
                            &s_cancel,
                            "Cancel zoom ramp",
                            |c, sid| c.cancel_zoom_ramp(sid),
                        ) {
                            s_cancel.zoom_ramping.set(false);
                        }
                    },
                ) {
                    Text("Cancel Ramp")
                }
            }

            Separator()

            // 3A, torch, EV bias, manual exposure & white balance
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    test_id: "cam-btn-torch",
                    variant: move || {
                        if s_torch_var.torch_mode.get() != CameraTorchMode::Off {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = cycle_in_ring(s_torch_cb.torch_mode.peek(), &TORCH_RING);
                        if run_session_control(
                            &h_torch,
                            &s_torch_cb,
                            &format!("Torch {}", torch_label(next)),
                            |c, sid| c.set_torch(sid, next),
                        ) {
                            s_torch_cb.torch_mode.set(next);
                        }
                    },
                ) {
                    Text(move || format!("Torch: {}", torch_label(s_torch_lbl.torch_mode.get())))
                }
                {ev_buttons}
                Button(
                    test_id: "cam-exp-iso200",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let _ = run_session_control(
                            &h_iso200,
                            &s_iso200,
                            "Manual ISO 200 · 1/120s",
                            |c, sid| c.set_manual_exposure(sid, 200.0, 8_333_333),
                        );
                    },
                ) {
                    Text("ISO 200 · 1/120s")
                }
                Button(
                    test_id: "cam-exp-iso800",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let _ = run_session_control(
                            &h_iso800,
                            &s_iso800,
                            "Manual ISO 800 · 1/60s",
                            |c, sid| c.set_manual_exposure(sid, 800.0, 16_666_667),
                        );
                    },
                ) {
                    Text("ISO 800 · 1/60s")
                }
            }

            // White balance, 3A lock, focus center
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                {wb_buttons}
                Button(
                    test_id: "cam-btn-3a-lock",
                    variant: move || {
                        if s_3a_var.locked_3a.get() {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = !s_3a_cb.locked_3a.peek();
                        if run_session_control(
                            &h_3a,
                            &s_3a_cb,
                            if next { "3A Lock On" } else { "3A Lock Off" },
                            |c, sid| c.set_3a_lock(sid, next, next, next),
                        ) {
                            s_3a_cb.locked_3a.set(next);
                        }
                    },
                ) {
                    Text(move || {
                        if s_3a_lbl.locked_3a.get() {
                            "3A Lock: Locked"
                        } else {
                            "3A Lock: Unlocked"
                        }
                    })
                }
                Button(
                    test_id: "cam-btn-focus",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let _ = run_session_control(
                            &h_focus,
                            &s_focus,
                            "Focus Center (0.5, 0.5)",
                            |c, sid| c.focus_point(sid, 0.5, 0.5),
                        );
                    },
                ) {
                    Text("Focus Center")
                }
            }

            Separator()

            // Preview presentation table controls
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    test_id: "cam-btn-fit",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = cycle_in_ring(s_fit_cb.fit_mode.peek(), &RESIZE_RING);
                        s_fit_cb.fit_mode.set(next);
                    },
                ) {
                    Text(move || format!("Fit: {}", s_fit_lbl.fit_mode.get().as_str()))
                }
                Button(
                    test_id: "cam-btn-mirror",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = cycle_in_ring(s_mirror_cb.mirror_mode.peek(), &MIRROR_RING);
                        s_mirror_cb.mirror_mode.set(next);
                    },
                ) {
                    Text(move || format!("Mirror: {}", s_mirror_lbl.mirror_mode.get().as_str()))
                }
                Button(
                    test_id: "cam-btn-orientation",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next =
                            cycle_in_ring(s_orient_cb.orientation_lock.peek(), &ORIENTATION_RING);
                        s_orient_cb.orientation_lock.set(next);
                    },
                ) {
                    Text(move || {
                        format!(
                            "Orientation: {}",
                            orientation_label(s_orient_lbl.orientation_lock.get())
                        )
                    })
                }
                Button(
                    test_id: "cam-btn-sampling",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = cycle_in_ring(s_sampling_cb.sampling_mode.peek(), &SAMPLING_RING);
                        s_sampling_cb.sampling_mode.set(next);
                    },
                ) {
                    Text(move || {
                        format!(
                            "Sampling: {}",
                            sampling_label(s_sampling_lbl.sampling_mode.get())
                        )
                    })
                }
            }
        }
    }
}
