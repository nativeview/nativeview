//! Session, photo, video, and availability-gated capture quality/format controls.

use std::borrow::Cow;

use nativeview_app::use_direct_host;
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, OverflowWrap};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Separator, Tooltip,
    TooltipTrigger, use_theme,
};
use nativeview_view::{OptTextProp, Prop, Show, TextProp, View, component, view};

use crate::actions::{
    open_camera_session, stop_camera_session, switch_camera_device, toggle_stream_active,
    trigger_start_recording, trigger_stop_recording, trigger_take_photo, trigger_take_snapshot,
    trigger_toggle_pause_recording,
};
use crate::capture_options::{
    PHOTO_QUALITY_RING, PRIORITIZATION_RING, SessionSelectionSnapshot, active_format,
    available_max_photo_dims, available_photo_formats, available_stream_format_ids,
    format_option_label, hdr_availability, max_photo_dims_availability, max_photo_dims_label,
    photo_format_availability, photo_quality_availability, photo_quality_label,
    prioritization_availability, prioritization_label, reconfigure_active_session,
    stream_format_availability,
};
use crate::format::{FLASH_RING, cycle_in_ring, flash_label, photo_format_label};
pub use crate::optics_controls::ProOpticsAndPreviewControls;
use crate::state::{CameraDemoSignals, CameraLifetime};

#[component]
fn GatedActionButton(
    test_id: String,
    variant: Prop<ButtonVariant>,
    label: TextProp,
    unavailable_reason: OptTextProp,
    #[prop(into)] on_press: Callback<()>,
) -> impl View {
    let variant = variant.into_copy();
    let label = label.into_copy();
    let reason = unavailable_reason.into_copy();
    let tid_disabled = test_id.clone();
    let tid_enabled = test_id;

    Show::new(
        move || reason.get().is_some(),
        move || {
            let tip_id = format!("{tid_disabled}-tooltip");
            let btn_id = tid_disabled.clone();
            let reason_txt = move || reason.get().unwrap_or(Cow::Borrowed(""));
            let hint_txt = move || reason.get();
            view! {
                Tooltip(
                    test_id: tip_id,
                    content: reason_txt,
                    trigger: TooltipTrigger::Wrapper,
                ) {
                    Button(
                        test_id: btn_id,
                        variant: variant,
                        size: ButtonSize::Sm,
                        disabled: true,
                        accessibility_hint: hint_txt,
                    ) {
                        Text(move || label.get())
                    }
                }
            }
        },
    )
    .fallback(move || {
        let btn_id = tid_enabled.clone();
        view! {
            Button(
                test_id: btn_id,
                variant: variant,
                size: ButtonSize::Sm,
                on_press: move |()| {
                    let _ = on_press.try_call(());
                },
            ) {
                Text(move || label.get())
            }
        }
    })
}

#[component]
pub fn SessionAndCaptureControls(signals: CameraDemoSignals, life: CameraLifetime) -> impl View {
    let host = use_direct_host();

    let h_start = host.clone();
    let h_pause = host.clone();
    let h_stop = host.clone();
    let h_switch = host.clone();
    let h_stream_fmt = host.clone();
    let h_max_dims = host.clone();
    let h_prio = host.clone();
    let h_photo = host.clone();
    let h_hdr = host.clone();
    let h_snap = host.clone();
    let h_rec = host.clone();
    let h_rec_pause = host.clone();
    let h_rec_stop = host;

    let l_start = life.clone();
    let l_stop = life.clone();
    let l_switch = life.clone();
    let l_stream_fmt = life.clone();
    let l_max_dims = life.clone();
    let l_prio = life.clone();
    let l_photo = life.clone();
    let l_hdr = life.clone();
    let l_snap = life.clone();
    let l_rec = life.clone();
    let l_rec_stop = life;

    let s_start = signals.clone();
    let s_pause_cb = signals.clone();
    let s_pause_lbl = signals.clone();
    let s_stop = signals.clone();
    let s_switch = signals.clone();

    let s_sf_var = signals.clone();
    let s_sf_lbl = signals.clone();
    let s_sf_err = signals.clone();
    let s_sf_cb = signals.clone();

    let s_md_var = signals.clone();
    let s_md_lbl = signals.clone();
    let s_md_err = signals.clone();
    let s_md_cb = signals.clone();

    let s_pr_lbl = signals.clone();
    let s_pr_err = signals.clone();
    let s_pr_cb = signals.clone();

    let s_photo_cb = signals.clone();
    let s_snap_cb = signals.clone();

    let s_pf_lbl = signals.clone();
    let s_pf_err = signals.clone();
    let s_pf_cb = signals.clone();

    let s_pq_lbl = signals.clone();
    let s_pq_err = signals.clone();
    let s_pq_cb = signals.clone();

    let s_fl_cb = signals.clone();
    let s_fl_lbl = signals.clone();

    let s_ex_var = signals.clone();
    let s_ex_cb = signals.clone();
    let s_ex_lbl = signals.clone();

    let s_photo_readout = signals.clone();

    let s_rec_var = signals.clone();
    let s_rec_cb = signals.clone();
    let s_rec_lbl = signals.clone();
    let s_rp_cb = signals.clone();
    let s_rp_lbl = signals.clone();
    let s_rs_cb = signals.clone();

    let s_hdr_var = signals.clone();
    let s_hdr_lbl = signals.clone();
    let s_hdr_err = signals.clone();
    let s_hdr_cb = signals.clone();

    let s_aud_var = signals.clone();
    let s_aud_cb = signals.clone();
    let s_aud_lbl = signals.clone();

    let s_sid_lbl = signals.clone();
    let s_sid_var = signals.clone();
    let s_rec_readout = signals;

    view! {
        Card(
            test_id: "cam-session-card",
            variant: CardVariant::Outlined,
            padding: 14.0,
            gap: 12.0,
        ) {
            Text(
                "Session, Photo & Video Capture",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.heading.size)
                        .line_height_ratio(theme.typography.heading.line_height)
                        .font_weight(700)
                        .color(theme.text.primary)
                },
            )

            // Session lifecycle & device switcher
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    test_id: "cam-btn-start",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| open_camera_session(&h_start, &s_start, &l_start),
                ) {
                    Text("Start Camera")
                }
                Button(
                    test_id: "cam-btn-pause-stream",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| toggle_stream_active(&h_pause, &s_pause_cb),
                ) {
                    Text(move || {
                        if s_pause_lbl.stream_paused.get() {
                            "Resume Stream"
                        } else {
                            "Pause Stream"
                        }
                    })
                }
                Button(
                    test_id: "cam-btn-stop",
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Sm,
                    on_press: move |()| stop_camera_session(&h_stop, &s_stop, &l_stop),
                ) {
                    Text("Stop Camera")
                }
                Button(
                    test_id: "cam-btn-switch",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| switch_camera_device(&h_switch, &s_switch, &l_switch),
                ) {
                    Text("Switch Camera")
                }
            }

            // Session-level format, max photo dimensions & prioritization (availability-gated)
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                GatedActionButton(
                    test_id: "cam-btn-stream-format".to_owned(),
                    variant: move || {
                        if s_sf_var.selected_format_id.get().is_some() {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    label: move || {
                        let formats = s_sf_lbl.formats.read();
                        let sel = s_sf_lbl.selected_format_id.get();
                        format!("Stream: {}", format_option_label(&formats, sel))
                    },
                    unavailable_reason: move || {
                        let formats = s_sf_err.formats.read();
                        let rec = s_sf_err.is_recording.get();
                        stream_format_availability(&formats, rec).err()
                    },
                    on_press: move |()| {
                        let prev = SessionSelectionSnapshot::capture(&s_sf_cb);
                        let formats = s_sf_cb.formats.peek();
                        let ring = available_stream_format_ids(&formats);
                        let next = cycle_in_ring(s_sf_cb.selected_format_id.peek(), &ring);
                        s_sf_cb.selected_format_id.set(next);
                        let next_fmt = active_format(&formats, next);
                        let cur_dim = s_sf_cb.selected_max_photo_dims.peek();
                        if let Some(dim) = cur_dim
                            && !next_fmt
                                .is_some_and(|f| f.supported_photo_dimensions.contains(&dim))
                        {
                            s_sf_cb.selected_max_photo_dims.set(None);
                        }
                        let lbl = format_option_label(&formats, next);
                        reconfigure_active_session(
                            &h_stream_fmt,
                            &s_sf_cb,
                            &l_stream_fmt,
                            prev,
                            format!("Stream format → {lbl}"),
                        );
                    },
                )
                GatedActionButton(
                    test_id: "cam-btn-max-photo-dims".to_owned(),
                    variant: move || {
                        if s_md_var.selected_max_photo_dims.get().is_some() {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    label: move || {
                        let formats = s_md_lbl.formats.read();
                        let sel_fmt = s_md_lbl.selected_format_id.get();
                        let cur_fmt = active_format(&formats, sel_fmt);
                        let sel_dims = s_md_lbl.selected_max_photo_dims.get();
                        format!("Max Photo: {}", max_photo_dims_label(sel_dims, cur_fmt))
                    },
                    unavailable_reason: move || {
                        let caps = s_md_err.capabilities.get();
                        let formats = s_md_err.formats.read();
                        let sel_fmt = s_md_err.selected_format_id.get();
                        let cur_fmt = active_format(&formats, sel_fmt);
                        let rec = s_md_err.is_recording.get();
                        max_photo_dims_availability(caps.as_ref(), cur_fmt, rec).err()
                    },
                    on_press: move |()| {
                        let prev = SessionSelectionSnapshot::capture(&s_md_cb);
                        let formats = s_md_cb.formats.peek();
                        let cur_fmt = active_format(&formats, s_md_cb.selected_format_id.peek());
                        let ring = available_max_photo_dims(cur_fmt);
                        let next = cycle_in_ring(s_md_cb.selected_max_photo_dims.peek(), &ring);
                        s_md_cb.selected_max_photo_dims.set(next);
                        let lbl = next.map_or_else(
                            || "Auto".to_owned(),
                            |d| format!("{}x{}", d.width, d.height),
                        );
                        reconfigure_active_session(
                            &h_max_dims,
                            &s_md_cb,
                            &l_max_dims,
                            prev,
                            format!("Max photo dims → {lbl}"),
                        );
                    },
                )
                GatedActionButton(
                    test_id: "cam-btn-photo-prio".to_owned(),
                    variant: ButtonVariant::Outline,
                    label: move || {
                        format!(
                            "Prioritization: {}",
                            prioritization_label(s_pr_lbl.photo_quality_prioritization.get())
                        )
                    },
                    unavailable_reason: move || {
                        let caps = s_pr_err.capabilities.get();
                        let has_devs = !s_pr_err.devices.read().is_empty();
                        let rec = s_pr_err.is_recording.get();
                        prioritization_availability(caps.as_ref(), has_devs, rec).err()
                    },
                    on_press: move |()| {
                        let prev = SessionSelectionSnapshot::capture(&s_pr_cb);
                        let next = cycle_in_ring(
                            s_pr_cb.photo_quality_prioritization.peek(),
                            &PRIORITIZATION_RING,
                        );
                        s_pr_cb.photo_quality_prioritization.set(next);
                        reconfigure_active_session(
                            &h_prio,
                            &s_pr_cb,
                            &l_prio,
                            prev,
                            format!("Prioritization → {}", prioritization_label(next)),
                        );
                    },
                )
            }

            Separator()

            // Still photo controls
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    test_id: "cam-btn-photo",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| trigger_take_photo(&h_photo, &s_photo_cb, &l_photo),
                ) {
                    Text("Take Photo")
                }
                Button(
                    test_id: "cam-btn-snapshot",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| trigger_take_snapshot(&h_snap, &s_snap_cb, &l_snap),
                ) {
                    Text("Quick Snapshot")
                }
                GatedActionButton(
                    test_id: "cam-btn-photo-format".to_owned(),
                    variant: ButtonVariant::Outline,
                    label: move || {
                        format!(
                            "Photo Format: {}",
                            photo_format_label(s_pf_lbl.photo_format.get())
                        )
                    },
                    unavailable_reason: move || {
                        let caps = s_pf_err.capabilities.get();
                        let dev = s_pf_err.active_device();
                        let ring = available_photo_formats(caps.as_ref(), dev.as_ref());
                        photo_format_availability(caps.as_ref(), &ring).err()
                    },
                    on_press: move |()| {
                        let caps = s_pf_cb.capabilities.peek();
                        let dev = s_pf_cb.writers().active_device();
                        let ring = available_photo_formats(caps.as_ref(), dev.as_ref());
                        if !ring.is_empty() {
                            let next = cycle_in_ring(s_pf_cb.photo_format.peek(), &ring);
                            s_pf_cb.photo_format.set(next);
                        }
                    },
                )
                GatedActionButton(
                    test_id: "cam-btn-photo-quality".to_owned(),
                    variant: ButtonVariant::Outline,
                    label: move || {
                        format!(
                            "Quality: {}",
                            photo_quality_label(s_pq_lbl.photo_quality.get())
                        )
                    },
                    unavailable_reason: move || {
                        let caps = s_pq_err.capabilities.get();
                        let fmt = s_pq_err.photo_format.get();
                        photo_quality_availability(caps.as_ref(), fmt).err()
                    },
                    on_press: move |()| {
                        let next =
                            cycle_in_ring(s_pq_cb.photo_quality.peek(), &PHOTO_QUALITY_RING);
                        s_pq_cb.photo_quality.set(next);
                    },
                )
                Button(
                    test_id: "cam-btn-flash",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = cycle_in_ring(s_fl_cb.photo_flash.peek(), &FLASH_RING);
                        s_fl_cb.photo_flash.set(next);
                    },
                ) {
                    Text(move || format!("Flash: {}", flash_label(s_fl_lbl.photo_flash.get())))
                }
                Button(
                    test_id: "cam-btn-exif",
                    variant: move || {
                        if s_ex_var.preserve_exif.get() {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = !s_ex_cb.preserve_exif.peek();
                        s_ex_cb.preserve_exif.set(next);
                    },
                ) {
                    Text(move || {
                        if s_ex_lbl.preserve_exif.get() {
                            "Preserve EXIF: On"
                        } else {
                            "Preserve EXIF: Off"
                        }
                    })
                }
            }

            Text(
                move || s_photo_readout.photo_summary.get(),
                test_id: "cam-photo-readout",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .color(theme.text.secondary)
                        .min_width_px(0.0)
                        .overflow_wrap(OverflowWrap::Anywhere)
                },
            )

            Separator()

            // Video recording controls
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    test_id: "cam-btn-rec-start",
                    variant: move || {
                        if s_rec_var.is_recording.get() {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Primary
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| trigger_start_recording(&h_rec, &s_rec_cb, &l_rec),
                ) {
                    Text(move || {
                        if s_rec_lbl.is_recording.get() {
                            "Recording…"
                        } else {
                            "Record"
                        }
                    })
                }
                Button(
                    test_id: "cam-btn-rec-pause",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| trigger_toggle_pause_recording(&h_rec_pause, &s_rp_cb),
                ) {
                    Text(move || {
                        if s_rp_lbl.recording_paused.get() {
                            "Resume Rec"
                        } else {
                            "Pause Rec"
                        }
                    })
                }
                Button(
                    test_id: "cam-btn-rec-stop",
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Sm,
                    on_press: move |()| trigger_stop_recording(&h_rec_stop, &s_rs_cb, &l_rec_stop),
                ) {
                    Text("Stop Rec")
                }
                GatedActionButton(
                    test_id: "cam-btn-toggle-hdr".to_owned(),
                    variant: move || {
                        if s_hdr_var.recording_hdr.get() {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    label: move || {
                        if s_hdr_lbl.recording_hdr.get() {
                            "HDR: On"
                        } else {
                            "HDR: Off"
                        }
                    },
                    unavailable_reason: move || {
                        let caps = s_hdr_err.capabilities.get();
                        let formats = s_hdr_err.formats.read();
                        let rec = s_hdr_err.is_recording.get();
                        hdr_availability(caps.as_ref(), &formats, rec).err()
                    },
                    on_press: move |()| {
                        let prev = SessionSelectionSnapshot::capture(&s_hdr_cb);
                        let next = !s_hdr_cb.recording_hdr.peek();
                        s_hdr_cb.recording_hdr.set(next);
                        let formats = s_hdr_cb.formats.peek();
                        let cur_fid = s_hdr_cb.selected_format_id.peek();
                        if next
                            && let Some(fid) = cur_fid
                            && let Some(cur_f) = formats.iter().find(|f| f.format_id == fid)
                            && !cur_f.supports_video_hdr
                            && !cur_f.supports_photo_hdr
                        {
                            s_hdr_cb.selected_format_id.set(None);
                            let auto_fmt = active_format(&formats, None);
                            let cur_dim = s_hdr_cb.selected_max_photo_dims.peek();
                            if let Some(dim) = cur_dim
                                && !auto_fmt
                                    .is_some_and(|f| f.supported_photo_dimensions.contains(&dim))
                            {
                                s_hdr_cb.selected_max_photo_dims.set(None);
                            }
                        }
                        reconfigure_active_session(
                            &h_hdr,
                            &s_hdr_cb,
                            &l_hdr,
                            prev,
                            if next { "HDR → On" } else { "HDR → Off" }.to_owned(),
                        );
                    },
                )
                Button(
                    test_id: "cam-btn-toggle-audio",
                    variant: move || {
                        if s_aud_var.recording_audio.get() {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = !s_aud_cb.recording_audio.peek();
                        s_aud_cb.recording_audio.set(next);
                    },
                ) {
                    Text(move || {
                        if s_aud_lbl.recording_audio.get() {
                            "Audio: On"
                        } else {
                            "Audio: Off"
                        }
                    })
                }
                Badge(
                    label: move || {
                        let cur_sid = s_sid_lbl.session_id.get();
                        if cur_sid != 0 {
                            format!("Session #{cur_sid}")
                        } else {
                            "No Session".to_owned()
                        }
                    },
                    variant: move || {
                        if s_sid_var.session_id.get() != 0 {
                            BadgeVariant::Success
                        } else {
                            BadgeVariant::Neutral
                        }
                    },
                )
            }

            Text(
                move || s_rec_readout.recording_summary.get(),
                test_id: "cam-record-readout",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .color(theme.text.secondary)
                        .min_width_px(0.0)
                        .overflow_wrap(OverflowWrap::Anywhere)
                },
            )
        }
    }
}
