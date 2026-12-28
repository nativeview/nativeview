//! Interactive Camera preview, still-photo capture & video recording showcase card for Kitchen Sink.
//!
//! Dogfoods the split Camera architecture (`DirectCameraClient` for control plane +
//! `CameraPreviewTable` `"nv.camera.preview"` for presentation).

mod session;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overflow, OverflowWrap};
use nativeview_tables::FlexWrap;
use nativeview_ui::{use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, table_effect, view, AriaProps, View};

use self::session::{next_fit, next_mirror, CameraController};
use crate::sections::DemoStage;

#[component]
pub fn CameraShowcaseCard() -> impl View {
    let ctrl = CameraController::new(use_direct_host());
    let fit_mode = LocalSignal::new(CameraResizeMode::Cover);
    let mirror_mode = LocalSignal::new(CameraMirrorMode::Auto);

    let badge_sid_rx = ctrl.session_id_rx.clone();
    let badge_var_sid_rx = ctrl.session_id_rx.clone();
    let preview_sid_rx = ctrl.session_id_rx.clone();
    let overlay_sid_rx = ctrl.session_id_rx.clone();
    let overlay_rec_rx = ctrl.is_recording_rx.clone();

    let start_sid_rx = ctrl.session_id_rx.clone();
    let start_pend_rx = ctrl.pending_open_rx.clone();
    let stop_sid_rx = ctrl.session_id_rx.clone();
    let stop_pend_rx = ctrl.pending_open_rx.clone();
    let photo_sid_rx = ctrl.session_id_rx.clone();
    let rec_sid_rx = ctrl.session_id_rx.clone();
    let rec_starting_rx = ctrl.is_starting_recording_rx.clone();
    let rec_stopping_rx = ctrl.is_stopping_rx.clone();
    let rec_btn_var_rx = ctrl.is_recording_rx.clone();
    let rec_btn_lbl_rx = ctrl.is_recording_rx.clone();

    let status_text_rx = ctrl.status_text_rx.clone();
    let photo_status_rx = ctrl.photo_status_rx.clone();
    let record_status_rx = ctrl.record_status_rx.clone();

    let start_ctrl = ctrl.clone();
    let stop_ctrl = ctrl.clone();
    let photo_ctrl = ctrl.clone();
    let rec_ctrl = ctrl;

    view! {
        DemoStage(
            test_id: "ks-camera-card",
            title: "Live Camera Preview, Photo & Video",
            description: "Hardware preview surface with reactive fit/mirror controls, photo capture, and video recording.",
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
                    "Capture and recording controls enable automatically once the camera session is live.",
                    class: "text-xs text-muted-foreground",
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

            // Clipped rounded camera viewport with translucent NV badge composited above preview.
            Node(style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .position_relative()
                    .width_pct(100.0)
                    .height_px(240.0)
                    .radius(12.0)
                    .overflow(Overflow::Hidden)
                    .bg(theme.surface.sunken)
                    .border(1.0, theme.border.subtle)
            }) {
                Node(
                    test_id: "ks-camera-preview",
                    aria: AriaProps::new().label("Live camera video preview"),
                    with: table_effect(
                        move || (preview_sid_rx.get(), fit_mode.get(), mirror_mode.get()),
                        |tx, node, &(sid, fit, mirror)| {
                            tx.edit::<CameraPreviewTable>(node)
                                .session_id(nativeview_camera::CameraSessionId(sid))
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

            // Guarded interactive control bar
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    test_id: "ks-camera-start",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    disabled: move || {
                        start_sid_rx.get() != 0 || start_pend_rx.get().is_some()
                    },
                    on_press: move |()| start_ctrl.start(),
                ) {
                    Text("Start Camera")
                }
                Button(
                    test_id: "ks-camera-stop",
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Sm,
                    disabled: move || {
                        stop_sid_rx.get() == 0 && stop_pend_rx.get().is_none()
                    },
                    on_press: move |()| stop_ctrl.stop(),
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
                    disabled: move || photo_sid_rx.get() == 0,
                    on_press: move |()| photo_ctrl.take_photo(),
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
                    disabled: move || {
                        rec_sid_rx.get() == 0 || rec_starting_rx.get() || rec_stopping_rx.get()
                    },
                    on_press: move |()| rec_ctrl.toggle_recording(),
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
