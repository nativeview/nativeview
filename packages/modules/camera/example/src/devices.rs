//! Host capabilities summary and discovered camera device inventory card.

use dioxus_signals::ReadableExt;
use nativeview_dioxus::prelude::*;
use nativeview_ui::{use_theme, Badge, BadgeVariant, Card, CardVariant, Separator};

use crate::state::{format_shutter_ns, lens_label, position_label, CameraDemoSignals};

#[component]
pub fn CapabilitiesAndDevicesCard(signals: CameraDemoSignals) -> Element {
    let theme = use_theme();
    let caps = *signals.capabilities.read();
    let devs = signals.devices.read().clone();
    let selected_idx = *signals.selected_device_idx.read();

    let cap_badges: Vec<(&'static str, bool)> = match caps {
        Some(c) => vec![
            ("Camera", c.has_camera),
            ("Photo", c.supports_photo),
            ("Video", c.supports_video_recording),
            ("Torch", c.supports_torch),
            ("HDR", c.supports_hdr),
            ("RAW", c.supports_raw),
            ("Multi-Cam", c.supports_multi_cam),
        ],
        None => Vec::new(),
    };
    let max_sessions = caps.map_or(0, |c| c.max_concurrent_sessions);

    rsx! {
        Card {
            test_id: Some("cam-caps-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(14.0),
            gap: Some(10.0),

            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
                text {
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.heading.size)
                        .line_height_ratio(theme.typography.heading.line_height)
                        .font_weight(700)
                        .color(theme.text.primary),
                    "Host Capabilities & Discovered Devices"
                }
                Badge {
                    test_id: Some("cam-max-sessions-badge".to_owned()),
                    label: format!("max_sessions={max_sessions}"),
                    variant: BadgeVariant::Neutral,
                }
            }

            if cap_badges.is_empty() {
                text {
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .color(theme.text.tertiary),
                    "Camera capability service unavailable on this host."
                }
            } else {
                view {
                    nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                    for (name, enabled) in cap_badges {
                        Badge {
                            key: "{name}",
                            label: if enabled { format!("{name}: yes") } else { format!("{name}: no") },
                            variant: if enabled { BadgeVariant::Success } else { BadgeVariant::Neutral },
                        }
                    }
                }
            }

            Separator {}

            if devs.is_empty() {
                text {
                    test_id: "cam-devices-empty",
                    nv_style: TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .color(theme.text.tertiary),
                    "0 camera devices reported."
                }
            } else {
                view {
                    nv_style: TypedStyle::new().flex_col().gap(8.0),
                    for (idx, dev) in devs.iter().enumerate() {
                        {
                            let is_selected = idx == (selected_idx % devs.len());
                            let zoom_range = format!("{:.1}x–{:.1}x", dev.min_zoom, dev.max_zoom);
                            let iso_range = format!(
                                "ISO {:.0}–{:.0} · exp {}–{}",
                                dev.min_iso,
                                dev.max_iso,
                                format_shutter_ns(dev.min_exposure_duration_ns),
                                format_shutter_ns(dev.max_exposure_duration_ns),
                            );
                            rsx! {
                                view {
                                    key: "{dev.id}",
                                    test_id: format!("cam-device-row-{idx}"),
                                    nv_style: TypedStyle::new()
                                        .flex_col()
                                        .gap(4.0)
                                        .padding(10.0)
                                        .radius(8.0)
                                        .bg(if is_selected { theme.surface.raised } else { theme.surface.base })
                                        .border(1.0, if is_selected { theme.status.accent.solid } else { theme.border.default }),
                                    view {
                                        nv_style: TypedStyle::new()
                                            .flex_row()
                                            .flex_wrap(FlexWrap::Wrap)
                                            .align_items(FlexAlign::Center)
                                            .justify_content(FlexJustify::SpaceBetween)
                                            .gap(6.0),
                                        text {
                                            nv_style: TypedStyle::new()
                                                .font_size(theme.typography.ui.size)
                                                .line_height_ratio(theme.typography.ui.line_height)
                                                .font_weight(600)
                                                .color(theme.text.primary),
                                            "{dev.name} ({position_label(dev.position)} · {lens_label(dev.lens_kind)})"
                                        }
                                        view {
                                            nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(4.0),
                                            if is_selected {
                                                Badge { label: "Selected", variant: BadgeVariant::Accent }
                                            }
                                            if dev.supports_raw {
                                                Badge { label: "RAW", variant: BadgeVariant::Success }
                                            }
                                            if dev.supports_manual_3a {
                                                Badge { label: "3A", variant: BadgeVariant::Success }
                                            }
                                            if dev.supports_wb_gains {
                                                Badge { label: "WB", variant: BadgeVariant::Success }
                                            }
                                        }
                                    }
                                    text {
                                        nv_style: TypedStyle::new()
                                            .font_size(theme.typography.caption.size)
                                            .line_height_ratio(theme.typography.caption.line_height)
                                            .color(theme.text.secondary),
                                        "Zoom {zoom_range} · {iso_range}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
