//! Host capabilities summary and discovered camera device inventory card.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{Badge, BadgeVariant, Card, CardVariant, Separator, use_theme};
use nativeview_view::{For, Show, View, component, view};

use crate::format::{format_shutter_ns, lens_label, position_label};
use crate::state::CameraDemoSignals;

#[component]
pub fn CapabilitiesAndDevicesCard(signals: CameraDemoSignals) -> impl View {
    let s_max = signals.clone();
    let s_caps_when = signals.clone();
    let s_caps_list = signals.clone();
    let s_devs_when = signals.clone();
    let s_devs_list = signals.clone();
    let s_devs_sel = signals;

    let caps_section = Show::new(
        move || s_caps_when.capabilities.get().is_none(),
        move || {
            view! {
                Text(
                    "Camera capability service unavailable on this host.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                    },
                )
            }
        },
    )
    .fallback(move || {
        let s_list = s_caps_list.clone();
        let badges = For::new(
            move || match s_list.capabilities.get() {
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
            },
            |&(name, _)| name,
            move |item| {
                view! {
                    Badge(
                        label: move || {
                            let (name, enabled) = item.get();
                            if enabled {
                                format!("{name}: yes")
                            } else {
                                format!("{name}: no")
                            }
                        },
                        variant: move || {
                            if item.get().1 {
                                BadgeVariant::Success
                            } else {
                                BadgeVariant::Neutral
                            }
                        },
                    )
                }
            },
        );
        view! {
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                {badges}
            }
        }
    });

    let devices_section = Show::new(
        move || s_devs_when.devices.read().is_empty(),
        move || {
            view! {
                Text(
                    "0 camera devices reported.",
                    test_id: "cam-devices-empty",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.tertiary)
                    },
                )
            }
        },
    )
    .fallback(move || {
        let s_list = s_devs_list.clone();
        let s_sel = s_devs_sel.clone();
        let rows = For::new(
            move || {
                let devs = s_list.devices.get();
                let len = devs.len().max(1);
                devs.into_iter()
                    .enumerate()
                    .map(|(idx, dev)| (idx, len, dev))
                    .collect::<Vec<_>>()
            },
            |(_, _, dev)| dev.id.clone(),
            move |item| {
                let s_row_style = s_sel.clone();
                let s_row_badge = s_sel.clone();
                let selected_badge = Show::new(
                    move || {
                        let (idx, len, _) = item.get();
                        idx == (s_row_badge.selected_device_idx.get() % len)
                    },
                    move || view! { Badge(label: "Selected", variant: BadgeVariant::Accent) },
                );
                let raw_badge = Show::new(
                    move || item.get().2.supports_raw,
                    move || view! { Badge(label: "RAW", variant: BadgeVariant::Success) },
                );
                let a3_badge = Show::new(
                    move || item.get().2.supports_manual_3a,
                    move || view! { Badge(label: "3A", variant: BadgeVariant::Success) },
                );
                let wb_badge = Show::new(
                    move || item.get().2.supports_wb_gains,
                    move || view! { Badge(label: "WB", variant: BadgeVariant::Success) },
                );

                view! {
                    Node(
                        test_id: move || Some(format!("cam-device-row-{}", item.get().0)),
                        style: move || {
                            let theme = use_theme();
                            let (idx, len, _) = item.get();
                            let is_selected = idx == (s_row_style.selected_device_idx.get() % len);
                            TypedStyle::new()
                                .flex_col()
                                .gap(4.0)
                                .padding(10.0)
                                .radius(8.0)
                                .bg(if is_selected {
                                    theme.surface.raised
                                } else {
                                    theme.surface.base
                                })
                                .border(
                                    1.0,
                                    if is_selected {
                                        theme.status.accent.solid
                                    } else {
                                        theme.border.default
                                    },
                                )
                        },
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(6.0),
                        ) {
                            Text(
                                move || {
                                    let (_, _, dev) = item.get();
                                    format!(
                                        "{} ({} · {})",
                                        dev.name,
                                        position_label(dev.position),
                                        lens_label(dev.lens_kind)
                                    )
                                },
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .line_height_ratio(theme.typography.ui.line_height)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                },
                            )
                            Node(
                                style: TypedStyle::new()
                                    .flex_row()
                                    .flex_wrap(FlexWrap::Wrap)
                                    .gap(4.0),
                            ) {
                                {selected_badge}
                                {raw_badge}
                                {a3_badge}
                                {wb_badge}
                            }
                        }
                        Text(
                            move || {
                                let (_, _, dev) = item.get();
                                let zoom_range =
                                    format!("{:.1}x–{:.1}x", dev.min_zoom, dev.max_zoom);
                                let iso_range = format!(
                                    "ISO {:.0}–{:.0} · exp {}–{}",
                                    dev.min_iso,
                                    dev.max_iso,
                                    format_shutter_ns(dev.min_exposure_duration_ns),
                                    format_shutter_ns(dev.max_exposure_duration_ns),
                                );
                                format!("Zoom {zoom_range} · {iso_range}")
                            },
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .line_height_ratio(theme.typography.caption.line_height)
                                    .color(theme.text.secondary)
                            },
                        )
                    }
                }
            },
        );
        view! {
            Node(style: TypedStyle::new().flex_col().gap(8.0)) {
                {rows}
            }
        }
    });

    view! {
        Card(
            test_id: "cam-caps-card",
            variant: CardVariant::Outlined,
            padding: 14.0,
            gap: 10.0,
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
                    "Host Capabilities & Discovered Devices",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.heading.size)
                            .line_height_ratio(theme.typography.heading.line_height)
                            .font_weight(700)
                            .color(theme.text.primary)
                    },
                )
                Badge(
                    test_id: "cam-max-sessions-badge",
                    label: move || {
                        let max_sessions = s_max
                            .capabilities
                            .get()
                            .map_or(0, |c| c.max_concurrent_sessions);
                        format!("max_sessions={max_sessions}")
                    },
                    variant: BadgeVariant::Neutral,
                )
            }

            {caps_section}

            {Separator::builder()}

            {devices_section}
        }
    }
}
