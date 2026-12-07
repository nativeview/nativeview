//! Interactive `view!` UI for the standalone `nativeview-linking` showcase.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_host, DirectHostHandle};
use nativeview_linking::{DirectLinkingClient, Link, LinkingBackend as _};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, table_effect, view, AnyView, View};

use crate::state::{
    contract_validation_label, LinkingReadout, REL_OPTIONS, TARGET_OPTIONS, URL_PRESETS,
};

fn resolve_linking_client(host: &DirectHostHandle) -> Option<DirectLinkingClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays live until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectLinkingClient::from_env(env, Arc::clone(host.local_async())) }
}

/// Root interactive `view!` component exercising `DirectLinkingClient` (`can_open_url`,
/// `open_url`, `take_pending_url`), single-source URL validation, and live `nv.link` (`Link`)
/// sparse table mutations across Skia desktop and Web (`LinkWebSystem`).
#[component]
pub fn LinkingShowcaseApp() -> impl View {
    let host = use_direct_host();
    let preset_idx = LocalSignal::new(0usize);
    let target_idx = LocalSignal::new(0usize);
    let rel_idx = LocalSignal::new(0usize);
    let readout = LocalSignal::new(LinkingReadout::default());

    let link_modifier = table_effect(
        move || (preset_idx.get(), target_idx.get(), rel_idx.get()),
        move |tx, node, &(idx, t_idx, r_idx)| {
            let preset = URL_PRESETS[idx];
            tx.edit::<Link>(node)
                .href(preset.url)
                .target(TARGET_OPTIONS[t_idx].target)
                .rel(REL_OPTIONS[r_idx].rel);
        },
    );

    let preset_buttons: Vec<AnyView> = URL_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if preset_idx.get() == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| preset_idx.set(idx),
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let target_buttons: Vec<AnyView> = TARGET_OPTIONS
        .iter()
        .enumerate()
        .map(|(idx, choice)| {
            AnyView::new(view! {
                Button(
                    test_id: choice.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if target_idx.get() == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| target_idx.set(idx),
                ) {
                    Text(choice.label)
                }
            })
        })
        .collect();

    let rel_buttons: Vec<AnyView> = REL_OPTIONS
        .iter()
        .enumerate()
        .map(|(idx, choice)| {
            AnyView::new(view! {
                Button(
                    test_id: choice.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if rel_idx.get() == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| rel_idx.set(idx),
                ) {
                    Text(choice.label)
                }
            })
        })
        .collect();

    let host_check = host.clone();
    let host_open = host.clone();
    let host_drain = host;
    let theme = ThemeConfig::new(AppBrand::Docs).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "linking-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(760.0)
                        .padding(18.0)
                        .gap(14.0)
                        .bg(t.surface.base)
                        .radius(14.0)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::col().gap(4.0)) {
                        Text(
                            "Deep Linking & nv.link Showcase",
                            test_id: "linking-title",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(18.0).color(t.text.primary)
                            },
                        )
                        Text(
                            "Direct-FFI LinkingSpec (0x0013) + single-source URL validation + nv.link anchor table",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(12.0).color(t.text.secondary)
                            },
                        )
                    }
                    Badge(
                        test_id: "linking-validation-badge",
                        variant: move || {
                            let url = URL_PRESETS[preset_idx.get()].url;
                            match contract_validation_label(url) {
                                "Safe External URL" => BadgeVariant::Success,
                                "Valid App Deep Link" => BadgeVariant::Accent,
                                _ => BadgeVariant::Danger,
                            }
                        },
                        label: move || contract_validation_label(URL_PRESETS[preset_idx.get()].url).to_owned(),
                    )
                }

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(10.0)
                            .bg(t.surface.raised)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        "1. Select URL Scenario",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {preset_buttons}
                    }
                    Text(
                        move || URL_PRESETS[preset_idx.get()].url.to_owned(),
                        test_id: "linking-selected-url",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || URL_PRESETS[preset_idx.get()].summary.to_owned(),
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                }

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(10.0)
                            .bg(t.surface.raised)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        "2. Live Declarative nv.link Anchor (<a> on Web via LinkWebSystem)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {target_buttons}
                        {rel_buttons}
                    }
                    Node(
                        test_id: "linking-anchor-node",
                        with: link_modifier,
                        style: move || {
                            let t = use_theme();
                            TypedStyle::col()
                                .width_pct(100.0)
                                .padding(12.0)
                                .bg(t.surface.sunken)
                                .radius(10.0)
                                .border(1.0, t.border.focus)
                        },
                    ) {
                        Text(
                            move || {
                                let p = URL_PRESETS[preset_idx.get()];
                                format!(
                                    "Anchor: {}  [target={} rel={}]",
                                    p.url,
                                    TARGET_OPTIONS[target_idx.get()].label,
                                    REL_OPTIONS[rel_idx.get()].label
                                )
                            },
                            test_id: "linking-anchor-label",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(13.0).color(t.text.link)
                            },
                        )
                    }
                }

                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(10.0)
                            .bg(t.surface.raised)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        "3. Direct-FFI Linking Actions & Deep-Link Inbox",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        Button(
                            test_id: "btn-can-open",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let url = URL_PRESETS[preset_idx.get()].url;
                                let Some(client) = resolve_linking_client(&host_check) else {
                                    readout.with_mut(|r| {
                                        r.last_action = "can_open_url".to_owned();
                                        r.last_error = Some("Linking Direct-FFI host not bound".to_owned());
                                    });
                                    return;
                                };
                                match client.can_open_url(url) {
                                    Ok(allowed) => readout.with_mut(|r| {
                                        r.last_action = format!("can_open_url({url})");
                                        r.last_check = if allowed {
                                            "Allowed (true)".to_owned()
                                        } else {
                                            "Denied (false)".to_owned()
                                        };
                                        r.last_error = None;
                                    }),
                                    Err(status) => readout.with_mut(|r| {
                                        r.last_action = format!("can_open_url({url})");
                                        r.last_check = format!("Error ({status:?})");
                                        r.last_error = Some(format!("{status:?}"));
                                    }),
                                }
                            },
                        ) {
                            Text("Check can_open_url")
                        }
                        Button(
                            test_id: "btn-open-url",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                let url = URL_PRESETS[preset_idx.get()].url;
                                let Some(client) = resolve_linking_client(&host_open) else {
                                    readout.with_mut(|r| {
                                        r.last_action = "open_url".to_owned();
                                        r.last_error = Some("Linking Direct-FFI host not bound".to_owned());
                                    });
                                    return;
                                };
                                match client.open_url(url) {
                                    Ok(()) => readout.with_mut(|r| {
                                        r.opened_count = r.opened_count.saturating_add(1);
                                        r.last_action = format!("Opened: {url}");
                                        r.last_error = None;
                                    }),
                                    Err(status) => readout.with_mut(|r| {
                                        r.last_action = format!("Blocked open_url: {url}");
                                        r.last_error = Some(format!("{status:?}"));
                                    }),
                                }
                            },
                        ) {
                            Text("Open URL")
                        }
                        Button(
                            test_id: "btn-drain-pending",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                let Some(client) = resolve_linking_client(&host_drain) else {
                                    readout.with_mut(|r| {
                                        r.last_action = "take_pending_url".to_owned();
                                        r.last_error = Some("Linking Direct-FFI host not bound".to_owned());
                                    });
                                    return;
                                };
                                match client.take_pending_url() {
                                    Ok(Some(url)) => readout.with_mut(|r| {
                                        r.last_action = format!("Drained pending deep link: {url}");
                                        r.last_drained = Some(url);
                                        r.last_error = None;
                                    }),
                                    Ok(None) => readout.with_mut(|r| {
                                        r.last_action = "Pending deep-link queue empty".to_owned();
                                        r.last_drained = None;
                                        r.last_error = None;
                                    }),
                                    Err(status) => readout.with_mut(|r| {
                                        r.last_action = "take_pending_url failed".to_owned();
                                        r.last_error = Some(format!("{status:?}"));
                                    }),
                                }
                            },
                        ) {
                            Text("Drain Pending Deep Link")
                        }
                    }
                    Node(
                        style: move || {
                            let t = use_theme();
                            TypedStyle::col()
                                .width_pct(100.0)
                                .padding(10.0)
                                .gap(4.0)
                                .bg(t.surface.sunken)
                                .radius(8.0)
                                .border(1.0, t.border.default)
                        },
                    ) {
                        Text(
                            move || readout.with(|r| format!("Status: {}", r.last_action)),
                            test_id: "linking-last-action",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(12.0).color(t.text.primary)
                            },
                        )
                        Text(
                            move || {
                                readout.with(|r| {
                                    format!(
                                        "can_open_url: {} | Opened: {}",
                                        r.last_check, r.opened_count
                                    )
                                })
                            },
                            test_id: "linking-check-result",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(12.0).color(t.text.secondary)
                            },
                        )
                        Text(
                            move || {
                                readout.with(|r| match &r.last_drained {
                                    Some(url) => format!("Last drained deep link: {url}"),
                                    None => "Last drained deep link: (none)".to_owned(),
                                })
                            },
                            test_id: "linking-drained-url",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(12.0).color(t.text.secondary)
                            },
                        )
                        Text(
                            move || {
                                readout.with(|r| match &r.last_error {
                                    Some(err) => format!("Last error: {err}"),
                                    None => "Last error: none".to_owned(),
                                })
                            },
                            test_id: "linking-error-readout",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(12.0).color(t.status.danger.text)
                            },
                        )
                    }
                }
            }
        }
    }
}
