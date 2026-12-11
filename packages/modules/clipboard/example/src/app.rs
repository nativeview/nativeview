//! Interactive `view!` UI for the standalone `nativeview-clipboard` showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_clipboard::spec::ClipboardBackend as _;
use nativeview_clipboard::DirectClipboardClient;
use nativeview_reactive::{LocalSignal, SharedSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, View};

use crate::actions::{
    apply_sync_snapshot, probe_formats, record_status_error, record_unbound,
    trigger_read_rich_async, trigger_read_text_async,
};
use crate::state::{
    format_counter_payload, ClipboardSnapshot, CLIPBOARD_RICH_PRESETS, CLIPBOARD_TEXT_PRESETS,
    PROBED_CLIPBOARD_FORMATS,
};

/// Root interactive `view!` component exercising `DirectClipboardClient` plain text, rich
/// multi-format payloads, async reads, format probing, and clipboard clear across Skia and Web.
#[component]
pub fn ClipboardShowcaseApp() -> impl View {
    let host = use_direct_host();
    let shared_snap = SharedSignal::new(ClipboardSnapshot::default());
    let snap = shared_snap.subscribe();
    let counter = LocalSignal::new(0u32);

    let text_preset_buttons: Vec<AnyView> = CLIPBOARD_TEXT_PRESETS
        .into_iter()
        .map(|preset| {
            let host = host.clone();
            let snap = snap.clone();
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| {
                        let Some(client) = host.client::<DirectClipboardClient>() else {
                            record_unbound(&snap, "Write Text");
                            return;
                        };
                        match client.write_text(preset.text) {
                            Ok(()) => apply_sync_snapshot(&client, &snap, "Wrote Text", false),
                            Err(err) => record_status_error(&snap, "Write Text", err),
                        }
                    },
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let rich_preset_buttons: Vec<AnyView> = CLIPBOARD_RICH_PRESETS
        .into_iter()
        .map(|preset| {
            let host = host.clone();
            let snap = snap.clone();
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Primary,
                    on_press: move |()| {
                        let Some(client) = host.client::<DirectClipboardClient>() else {
                            record_unbound(&snap, "Write Rich");
                            return;
                        };
                        match client.write_rich(preset.to_payload()) {
                            Ok(()) => apply_sync_snapshot(&client, &snap, "Wrote Rich", true),
                            Err(err) => record_status_error(&snap, "Write Rich", err),
                        }
                    },
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let format_badges: Vec<AnyView> = PROBED_CLIPBOARD_FORMATS
        .into_iter()
        .map(|(fmt, test_id, label)| {
            let snap_variant = snap.clone();
            let snap_label = snap.clone();
            AnyView::new(view! {
                Badge(
                    test_id: test_id,
                    variant: move || {
                        if snap_variant.with(|s| s.formats.contains(fmt)) {
                            BadgeVariant::Success
                        } else {
                            BadgeVariant::Neutral
                        }
                    },
                    label: move || {
                        let present = snap_label.with(|s| s.formats.contains(fmt));
                        if present {
                            format!("{label}: yes")
                        } else {
                            format!("{label}: no")
                        }
                    },
                )
            })
        })
        .collect();

    let host_counter = host.clone();
    let snap_counter = snap.clone();
    let host_read_text = host.clone();
    let snap_read_text = snap.clone();
    let host_read_rich = host.clone();
    let snap_read_rich = snap.clone();
    let host_read_async = host.clone();
    let snap_read_async = snap.clone();
    let shared_read_async = shared_snap.clone();
    let host_rich_async = host.clone();
    let snap_rich_async = snap.clone();
    let shared_rich_async = shared_snap.clone();
    let host_probe = host.clone();
    let snap_probe = snap.clone();
    let host_clear = host.clone();
    let snap_clear = snap.clone();

    let snap_has_text_var = snap.clone();
    let snap_has_text_lbl = snap.clone();
    let snap_formats_lbl = snap.clone();
    let snap_op_var = snap.clone();
    let snap_op_lbl = snap.clone();
    let snap_plain = snap.clone();
    let snap_html = snap.clone();
    let snap_rtf = snap.clone();
    let snap_err = snap.clone();

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "clipboard-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(740.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Clipboard Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-has-text",
                            variant: move || {
                                if snap_has_text_var.with(|s| s.has_text) {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || {
                                if snap_has_text_lbl.with(|s| s.has_text) {
                                    "Has Text".to_owned()
                                } else {
                                    "Empty".to_owned()
                                }
                            },
                        )
                        Badge(
                            test_id: "badge-formats",
                            variant: BadgeVariant::Accent,
                            label: move || snap_formats_lbl.with(|s| s.formats.summary()),
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || {
                                if snap_op_var.with(|s| s.last_error.is_some()) {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || snap_op_lbl.with(|s| s.last_op.clone()),
                        )
                    }
                }

                Text(
                    "Direct-FFI nativeview-clipboard (0x0010): plain UTF-8 text, rich HTML/RTF payloads, format probing, async browser reads, and clear.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Write Plain Text & Counter Payload",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        {text_preset_buttons}
                        Button(
                            test_id: "action-write-counter",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                let next = counter.peek().saturating_add(1);
                                let payload = format_counter_payload(next);
                                let Some(client) = host_counter.client::<DirectClipboardClient>() else {
                                    record_unbound(&snap_counter, "Write Counter");
                                    return;
                                };
                                match client.write_text(&payload) {
                                    Ok(()) => {
                                        counter.set(next);
                                        apply_sync_snapshot(
                                            &client,
                                            &snap_counter,
                                            "Wrote Counter",
                                            false,
                                        );
                                    }
                                    Err(err) => {
                                        record_status_error(&snap_counter, "Write Counter", err);
                                    }
                                }
                            },
                        ) {
                            Text(move || format!("Write Counter #{}", counter.get().saturating_add(1)))
                        }
                    }
                }

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Rich Multi-Format & Clipboard Operations",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        {rich_preset_buttons}
                        Button(
                            test_id: "action-read-text",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let Some(client) = host_read_text.client::<DirectClipboardClient>() else {
                                    record_unbound(&snap_read_text, "Read Text");
                                    return;
                                };
                                apply_sync_snapshot(&client, &snap_read_text, "Read Text", false);
                            },
                        ) {
                            Text("Read Text")
                        }
                        Button(
                            test_id: "action-read-rich",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let Some(client) = host_read_rich.client::<DirectClipboardClient>() else {
                                    record_unbound(&snap_read_rich, "Read Rich");
                                    return;
                                };
                                apply_sync_snapshot(&client, &snap_read_rich, "Read Rich", true);
                            },
                        ) {
                            Text("Read Rich")
                        }
                        Button(
                            test_id: "action-read-async",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                trigger_read_text_async(
                                    &host_read_async,
                                    &snap_read_async,
                                    &shared_read_async,
                                );
                            },
                        ) {
                            Text("Read Async")
                        }
                        Button(
                            test_id: "action-read-rich-async",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                trigger_read_rich_async(
                                    &host_rich_async,
                                    &snap_rich_async,
                                    &shared_rich_async,
                                );
                            },
                        ) {
                            Text("Read Rich Async")
                        }
                        Button(
                            test_id: "action-probe-formats",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| {
                                let Some(client) = host_probe.client::<DirectClipboardClient>() else {
                                    record_unbound(&snap_probe, "Probe");
                                    return;
                                };
                                let (has_text, formats) = probe_formats(&client);
                                snap_probe.with_mut(|cur| {
                                    cur.has_text = has_text;
                                    cur.formats = formats;
                                    cur.last_op = "Probed Formats".to_owned();
                                    cur.last_error = None;
                                });
                            },
                        ) {
                            Text("Probe Formats")
                        }
                        Button(
                            test_id: "action-clear",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Destructive,
                            on_press: move |()| {
                                let Some(client) = host_clear.client::<DirectClipboardClient>() else {
                                    record_unbound(&snap_clear, "Clear");
                                    return;
                                };
                                match client.clear() {
                                    Ok(()) => {
                                        let (has_text, formats) = probe_formats(&client);
                                        snap_clear.set(ClipboardSnapshot {
                                            has_text,
                                            plain_text: None,
                                            html: None,
                                            rtf: None,
                                            formats,
                                            last_op: "Cleared".to_owned(),
                                            last_error: None,
                                        });
                                    }
                                    Err(err) => record_status_error(&snap_clear, "Clear", err),
                                }
                            },
                        ) {
                            Text("Clear Clipboard")
                        }
                    }
                }

                Node(
                    test_id: "clipboard-inspector-card",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .align(FlexAlign::Center)
                            .justify(FlexJustify::SpaceBetween)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Text(
                            "Live Clipboard Read-Back",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.primary)
                                    .font_size(14.0)
                            },
                        )
                        Node(
                            style: TypedStyle::row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        ) {
                            {format_badges}
                        }
                    }

                    Text(
                        move || {
                            snap_plain.with(|s| match s.plain_text.as_deref() {
                                Some(t) if !t.is_empty() => format!("Plain: {t}"),
                                _ => "Plain: (empty)".to_owned(),
                            })
                        },
                        test_id: "clipboard-plain-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Text(
                        move || {
                            snap_html.with(|s| match s.html.as_deref() {
                                Some(h) if !h.is_empty() => format!("HTML: {h}"),
                                _ => "HTML: (none)".to_owned(),
                            })
                        },
                        test_id: "clipboard-html-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            snap_rtf.with(|s| match s.rtf.as_deref() {
                                Some(r) if !r.is_empty() => format!("RTF: {r}"),
                                _ => "RTF: (none)".to_owned(),
                            })
                        },
                        test_id: "clipboard-rtf-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            snap_err.with(|s| match s.last_error.as_deref() {
                                Some(err) => format!("Status: {err}"),
                                None => "Status: OK".to_owned(),
                            })
                        },
                        test_id: "clipboard-status-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(11.0)
                        },
                    )
                }
            }
        }
    }
}
