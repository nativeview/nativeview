//! Interactive `view!` UI exercising `DirectSecureStoreClient` (`0x0012`).

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_host, DirectHostHandle};
use nativeview_reactive::LocalSignal;
use nativeview_secure_store::{DirectSecureStoreClient, SecureStoreBackend as _};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, View};

use crate::state::{
    format_secret_preview, SecureStoreReadout, ACCOUNT_PRESETS, SECRET_PRESETS,
};

fn resolve_client(host: &DirectHostHandle) -> Option<DirectSecureStoreClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` remains valid until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectSecureStoreClient::from_env(env, Arc::clone(host.local_async())) }
}

/// Root `view!` showcase exercising `DirectSecureStoreClient::{set, get, delete}` and
/// `SecureStoreRules` key validation with masked/revealed UTF-8 and binary inspection.
#[component]
pub fn SecureStoreShowcaseApp() -> impl View {
    let host = use_direct_host();
    let account_idx = LocalSignal::new(0usize);
    let payload_idx = LocalSignal::new(0usize);
    let readout = LocalSignal::new(SecureStoreReadout::default());

    let account_buttons: Vec<AnyView> = ACCOUNT_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if account_idx.get() == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| account_idx.set(idx),
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let payload_buttons: Vec<AnyView> = SECRET_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if payload_idx.get() == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| payload_idx.set(idx),
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let host_set = host.clone();
    let host_get = host.clone();
    let host_delete = host;
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "secure-store-showcase-root",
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
                            "Secure Store Showcase",
                            test_id: "secure-store-title",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(18.0).color(t.text.primary)
                            },
                        )
                        Text(
                            "Direct-FFI SecureStoreSpec (0x0012) + SecureStoreRules + UTF-8/binary secrets",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(12.0).color(t.text.secondary)
                            },
                        )
                    }
                    Badge(
                        test_id: "secure-store-status-badge",
                        variant: move || {
                            readout.with(|r| {
                                if r.last_error.is_some() {
                                    BadgeVariant::Danger
                                } else if r.last_value.is_some() {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Neutral
                                }
                            })
                        },
                        label: move || {
                            readout.with(|r| {
                                if let Some(err) = &r.last_error {
                                    format!("Error: {err}")
                                } else if r.last_value.is_some() {
                                    "Secret Loaded".to_owned()
                                } else {
                                    "Idle / Absent".to_owned()
                                }
                            })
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
                        "1. Select Credential Key (service / account)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {account_buttons}
                    }
                    Text(
                        move || {
                            let p = ACCOUNT_PRESETS[account_idx.get()];
                            format!("Key: ({:?}, {:?}) — {}", p.service, p.account, p.summary)
                        },
                        test_id: "secure-store-selected-key",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.primary)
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
                        "2. Select Secret Payload & Run Direct-FFI Actions",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {payload_buttons}
                    }
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        Button(
                            test_id: "action-set",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                let key = ACCOUNT_PRESETS[account_idx.get()];
                                let payload = SECRET_PRESETS[payload_idx.get()];
                                let Some(client) = resolve_client(&host_set) else {
                                    readout.with_mut(|r| {
                                        r.last_action = "set failed".to_owned();
                                        r.last_error = Some("SecureStore host not bound".to_owned());
                                    });
                                    return;
                                };
                                match client.set(key.service, key.account, payload.bytes) {
                                    Ok(()) => readout.with_mut(|r| {
                                        r.writes_count = r.writes_count.saturating_add(1);
                                        r.last_action = format!(
                                            "Stored {} bytes under ({}, {})",
                                            payload.bytes.len(),
                                            key.service,
                                            key.account
                                        );
                                        r.last_error = None;
                                    }),
                                    Err(status) => readout.with_mut(|r| {
                                        r.last_action = format!("set rejected: {status:?}");
                                        r.last_error = Some(format!("{status:?}"));
                                    }),
                                }
                            },
                        ) {
                            Text("Set Secret")
                        }
                        Button(
                            test_id: "action-get",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let key = ACCOUNT_PRESETS[account_idx.get()];
                                let Some(client) = resolve_client(&host_get) else {
                                    readout.with_mut(|r| {
                                        r.last_action = "get failed".to_owned();
                                        r.last_error = Some("SecureStore host not bound".to_owned());
                                    });
                                    return;
                                };
                                match client.get(key.service, key.account) {
                                    Ok(Some(bytes)) => readout.with_mut(|r| {
                                        r.last_action = format!(
                                            "Loaded {} bytes for ({}, {})",
                                            bytes.len(),
                                            key.service,
                                            key.account
                                        );
                                        r.last_value = Some(bytes);
                                        r.last_error = None;
                                    }),
                                    Ok(None) => readout.with_mut(|r| {
                                        r.last_action = format!(
                                            "No entry stored for ({}, {})",
                                            key.service, key.account
                                        );
                                        r.last_value = None;
                                        r.last_error = None;
                                    }),
                                    Err(status) => readout.with_mut(|r| {
                                        r.last_action = format!("get rejected: {status:?}");
                                        r.last_value = None;
                                        r.last_error = Some(format!("{status:?}"));
                                    }),
                                }
                            },
                        ) {
                            Text("Get Secret")
                        }
                        Button(
                            test_id: "action-delete",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Destructive,
                            on_press: move |()| {
                                let key = ACCOUNT_PRESETS[account_idx.get()];
                                let Some(client) = resolve_client(&host_delete) else {
                                    readout.with_mut(|r| {
                                        r.last_action = "delete failed".to_owned();
                                        r.last_error = Some("SecureStore host not bound".to_owned());
                                    });
                                    return;
                                };
                                match client.delete(key.service, key.account) {
                                    Ok(existed) => readout.with_mut(|r| {
                                        if existed {
                                            r.deletes_count = r.deletes_count.saturating_add(1);
                                        }
                                        r.last_action = if existed {
                                            format!("Deleted ({}, {})", key.service, key.account)
                                        } else {
                                            format!(
                                                "Delete no-op: ({}, {}) absent",
                                                key.service, key.account
                                            )
                                        };
                                        r.last_value = None;
                                        r.last_error = None;
                                    }),
                                    Err(status) => readout.with_mut(|r| {
                                        r.last_action = format!("delete rejected: {status:?}");
                                        r.last_error = Some(format!("{status:?}"));
                                    }),
                                }
                            },
                        ) {
                            Text("Delete Secret")
                        }
                        Button(
                            test_id: "action-toggle-reveal",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                readout.with_mut(|r| {
                                    r.reveal_secret = !r.reveal_secret;
                                });
                            },
                        ) {
                            Text(move || {
                                if readout.with(|r| r.reveal_secret) {
                                    "Mask Value".to_owned()
                                } else {
                                    "Reveal Value".to_owned()
                                }
                            })
                        }
                    }
                }

                Node(
                    test_id: "secure-store-inspector",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .bg(t.surface.sunken)
                            .radius(12.0)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        move || readout.with(|r| format!("Status: {}", r.last_action)),
                        test_id: "secure-store-last-action",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || {
                            readout.with(|r| {
                                format!(
                                    "Value: {}",
                                    format_secret_preview(r.last_value.as_deref(), r.reveal_secret)
                                )
                            })
                        },
                        test_id: "secure-store-value-readout",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.link)
                        },
                    )
                    Text(
                        move || {
                            readout.with(|r| {
                                format!(
                                    "Writes: {} | Deletes: {} | Error: {}",
                                    r.writes_count,
                                    r.deletes_count,
                                    r.last_error.as_deref().unwrap_or("none")
                                )
                            })
                        },
                        test_id: "secure-store-counters",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                }
            }
        }
    }
}
