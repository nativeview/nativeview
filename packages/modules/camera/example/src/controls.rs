//! Session, photo, video, and availability-gated capture quality/format controls.

use dioxus_core::EventHandler;
use dioxus_signals::{ReadableExt, WritableExt};
use nativeview_dioxus::prelude::*;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
    Separator, Tooltip, TooltipTrigger,
};

use crate::actions::{
    open_camera_session, stop_camera_session, switch_camera_device, toggle_stream_active,
    trigger_start_recording, trigger_stop_recording, trigger_take_photo, trigger_take_snapshot,
    trigger_toggle_pause_recording,
};
use crate::capture_options::{
    active_format, available_max_photo_dims, available_photo_formats, available_stream_format_ids,
    format_option_label, hdr_availability, max_photo_dims_availability, max_photo_dims_label,
    photo_format_availability, photo_quality_availability, photo_quality_label,
    prioritization_availability, prioritization_label, reconfigure_active_session,
    stream_format_availability, SessionSelectionSnapshot, PHOTO_QUALITY_RING, PRIORITIZATION_RING,
};
pub use crate::optics_controls::ProOpticsAndPreviewControls;
use crate::state::{
    cycle_in_ring, flash_label, photo_format_label, CameraDemoSignals, CameraLifetime, FLASH_RING,
};

#[component]
fn GatedActionButton(
    test_id: String,
    variant: ButtonVariant,
    label: String,
    unavailable_reason: Option<String>,
    on_press: EventHandler<()>,
) -> Element {
    if let Some(reason) = unavailable_reason {
        let tip_id = format!("{test_id}-tooltip");
        rsx! {
            Tooltip {
                test_id: Some(tip_id),
                content: reason.clone(),
                trigger: TooltipTrigger::Wrapper,
                Button {
                    test_id: Some(test_id),
                    variant,
                    size: ButtonSize::Sm,
                    disabled: true,
                    accessibility_hint: Some(reason),
                    text { "{label}" }
                }
            }
        }
    } else {
        rsx! {
            Button {
                test_id: Some(test_id),
                variant,
                size: ButtonSize::Sm,
                on_press: move |()| on_press.call(()),
                text { "{label}" }
            }
        }
    }
}

#[component]
pub fn SessionAndCaptureControls(signals: CameraDemoSignals, life: CameraLifetime) -> Element {
    let theme = use_theme();
    let host = use_direct_host();

    let caps = *signals.capabilities.read();
    let active_dev = signals.active_device();
    let has_devices = !signals.devices.read().is_empty();
    let formats = signals.formats.read().clone();
    let selected_fmt_id = *signals.selected_format_id.read();
    let selected_max_dims = *signals.selected_max_photo_dims.read();
    let prio = *signals.photo_quality_prioritization.read();
    let photo_quality = *signals.photo_quality.read();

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

    let current_fmt = active_format(&formats, selected_fmt_id);
    let stream_fmt_ids = available_stream_format_ids(&formats);
    let max_dims_ring = available_max_photo_dims(current_fmt);
    let photo_fmt_ring = available_photo_formats(caps.as_ref(), active_dev.as_ref());

    let stream_fmt_label = format!("Stream: {}", format_option_label(&formats, selected_fmt_id));
    let max_dims_label = format!(
        "Max Photo: {}",
        max_photo_dims_label(selected_max_dims, current_fmt)
    );
    let prio_label = format!("Prioritization: {}", prioritization_label(prio));
    let quality_label = format!("Quality: {}", photo_quality_label(photo_quality));
    let photo_fmt_label = format!("Photo Format: {}", photo_format_label(fmt));
    let hdr_label = if hdr_on { "HDR: On" } else { "HDR: Off" }.to_owned();

    let stream_fmt_err = stream_format_availability(&formats, recording)
        .err()
        .map(str::to_owned);
    let max_dims_err = max_photo_dims_availability(caps.as_ref(), current_fmt, recording)
        .err()
        .map(str::to_owned);
    let prio_err = prioritization_availability(caps.as_ref(), has_devices, recording)
        .err()
        .map(str::to_owned);
    let quality_err = photo_quality_availability(caps.as_ref(), fmt)
        .err()
        .map(str::to_owned);
    let photo_fmt_err = photo_format_availability(caps.as_ref(), &photo_fmt_ring)
        .err()
        .map(str::to_owned);
    let hdr_err = hdr_availability(caps.as_ref(), &formats, recording)
        .err()
        .map(str::to_owned);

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

    let mut sig_stream_fmt = signals;
    let mut sig_max_dims = signals;
    let mut sig_prio = signals;
    let mut sig_quality = signals;
    let mut sig_fmt = signals;
    let mut sig_flash = signals;
    let mut sig_exif = signals;
    let mut sig_hdr = signals;
    let mut sig_audio = signals;

    let formats_for_stream_cb = formats.clone();
    let formats_for_hdr_cb = formats.clone();

    rsx! {
        Card {
            test_id: Some("cam-session-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(14.0),
            gap: Some(12.0),

            text {
                nv_style: TypedStyle::new()
                    .font_size(theme.typography.heading.size)
                    .line_height_ratio(theme.typography.heading.line_height)
                    .font_weight(700)
                    .color(theme.text.primary),
                "Session, Photo & Video Capture"
            }

            // Session lifecycle & device switcher
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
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

            // Session-level format, max photo dimensions & prioritization (availability-gated)
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                GatedActionButton {
                    test_id: "cam-btn-stream-format".to_owned(),
                    variant: if selected_fmt_id.is_some() { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                    label: stream_fmt_label,
                    unavailable_reason: stream_fmt_err,
                    on_press: move |()| {
                        let prev = SessionSelectionSnapshot::capture(sig_stream_fmt);
                        let next = cycle_in_ring(*sig_stream_fmt.selected_format_id.read(), &stream_fmt_ids);
                        let _ = sig_stream_fmt.selected_format_id.try_write().map(|mut w| *w = next);
                        let next_fmt = active_format(&formats_for_stream_cb, next);
                        let cur_dim = *sig_stream_fmt.selected_max_photo_dims.read();
                        if let Some(dim) = cur_dim
                            && !next_fmt.is_some_and(|f| f.supported_photo_dimensions.contains(&dim))
                        {
                            let _ = sig_stream_fmt
                                .selected_max_photo_dims
                                .try_write()
                                .map(|mut w| *w = None);
                        }
                        let lbl = format_option_label(&formats_for_stream_cb, next);
                        reconfigure_active_session(
                            &h_stream_fmt,
                            sig_stream_fmt,
                            &l_stream_fmt,
                            prev,
                            format!("Stream format → {lbl}"),
                        );
                    },
                }
                GatedActionButton {
                    test_id: "cam-btn-max-photo-dims".to_owned(),
                    variant: if selected_max_dims.is_some() { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                    label: max_dims_label,
                    unavailable_reason: max_dims_err,
                    on_press: move |()| {
                        let prev = SessionSelectionSnapshot::capture(sig_max_dims);
                        let next = cycle_in_ring(*sig_max_dims.selected_max_photo_dims.read(), &max_dims_ring);
                        let _ = sig_max_dims.selected_max_photo_dims.try_write().map(|mut w| *w = next);
                        let lbl = next.map_or_else(
                            || "Auto".to_owned(),
                            |d| format!("{}x{}", d.width, d.height),
                        );
                        reconfigure_active_session(
                            &h_max_dims,
                            sig_max_dims,
                            &l_max_dims,
                            prev,
                            format!("Max photo dims → {lbl}"),
                        );
                    },
                }
                GatedActionButton {
                    test_id: "cam-btn-photo-prio".to_owned(),
                    variant: ButtonVariant::Outline,
                    label: prio_label,
                    unavailable_reason: prio_err,
                    on_press: move |()| {
                        let prev = SessionSelectionSnapshot::capture(sig_prio);
                        let next = cycle_in_ring(
                            *sig_prio.photo_quality_prioritization.read(),
                            &PRIORITIZATION_RING,
                        );
                        let _ = sig_prio
                            .photo_quality_prioritization
                            .try_write()
                            .map(|mut w| *w = next);
                        reconfigure_active_session(
                            &h_prio,
                            sig_prio,
                            &l_prio,
                            prev,
                            format!("Prioritization → {}", prioritization_label(next)),
                        );
                    },
                }
            }

            Separator {}

            // Still photo controls
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Button {
                    test_id: Some("cam-btn-photo".to_owned()),
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |_| trigger_take_photo(&h_photo, signals, &l_photo),
                    text { "Take Photo" }
                }
                Button {
                    test_id: Some("cam-btn-snapshot".to_owned()),
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |_| trigger_take_snapshot(&h_snap, signals, &l_snap),
                    text { "Quick Snapshot" }
                }
                GatedActionButton {
                    test_id: "cam-btn-photo-format".to_owned(),
                    variant: ButtonVariant::Outline,
                    label: photo_fmt_label,
                    unavailable_reason: photo_fmt_err,
                    on_press: move |()| {
                        if !photo_fmt_ring.is_empty() {
                            let next = cycle_in_ring(*sig_fmt.photo_format.read(), &photo_fmt_ring);
                            let _ = sig_fmt.photo_format.try_write().map(|mut w| *w = next);
                        }
                    },
                }
                GatedActionButton {
                    test_id: "cam-btn-photo-quality".to_owned(),
                    variant: ButtonVariant::Outline,
                    label: quality_label,
                    unavailable_reason: quality_err,
                    on_press: move |()| {
                        let next = cycle_in_ring(*sig_quality.photo_quality.read(), &PHOTO_QUALITY_RING);
                        let _ = sig_quality.photo_quality.try_write().map(|mut w| *w = next);
                    },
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
                nv_style: TypedStyle::new()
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
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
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
                GatedActionButton {
                    test_id: "cam-btn-toggle-hdr".to_owned(),
                    variant: if hdr_on { ButtonVariant::Secondary } else { ButtonVariant::Outline },
                    label: hdr_label,
                    unavailable_reason: hdr_err,
                    on_press: move |()| {
                        let prev = SessionSelectionSnapshot::capture(sig_hdr);
                        let next = !*sig_hdr.recording_hdr.read();
                        let _ = sig_hdr.recording_hdr.try_write().map(|mut w| *w = next);
                        let cur_fid = *sig_hdr.selected_format_id.read();
                        if next
                            && let Some(fid) = cur_fid
                            && let Some(cur_f) = formats_for_hdr_cb.iter().find(|f| f.format_id == fid)
                            && !cur_f.supports_video_hdr
                            && !cur_f.supports_photo_hdr
                        {
                            let _ = sig_hdr
                                .selected_format_id
                                .try_write()
                                .map(|mut w| *w = None);
                            let auto_fmt = active_format(&formats_for_hdr_cb, None);
                            let cur_dim = *sig_hdr.selected_max_photo_dims.read();
                            if let Some(dim) = cur_dim
                                && !auto_fmt.is_some_and(|f| f.supported_photo_dimensions.contains(&dim))
                            {
                                let _ = sig_hdr
                                    .selected_max_photo_dims
                                    .try_write()
                                    .map(|mut w| *w = None);
                            }
                        }
                        reconfigure_active_session(
                            &h_hdr,
                            sig_hdr,
                            &l_hdr,
                            prev,
                            if next { "HDR → On" } else { "HDR → Off" }.to_owned(),
                        );
                    },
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
                nv_style: TypedStyle::new()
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
