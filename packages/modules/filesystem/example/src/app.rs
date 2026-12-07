//! Interactive `view!` UI exercising `DirectFilesystemClient` (`0x0011`).

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_host, DirectHostHandle};
use nativeview_filesystem::{
    DirectFilesystemClient, FilesystemAsyncBackend as _, FilesystemBackend as _,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, View};

use crate::state::{
    default_save_options, FilesystemReadout, PATH_KIND_OPTIONS, PICKER_PRESETS,
};

fn resolve_client(host: &DirectHostHandle) -> Option<DirectFilesystemClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays valid until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectFilesystemClient::from_env(env, Arc::clone(host.local_async())) }
}

/// Root `view!` showcase exercising `DirectFilesystemClient::{standard_path, pick_files, save_file}`.
#[component]
pub fn FilesystemShowcaseApp() -> impl View {
    let host = use_direct_host();
    let path_idx = LocalSignal::new(0usize);
    let picker_idx = LocalSignal::new(0usize);
    let readout = LocalSignal::new(FilesystemReadout::default());

    let path_buttons: Vec<AnyView> = PATH_KIND_OPTIONS
        .iter()
        .enumerate()
        .map(|(idx, opt)| {
            AnyView::new(view! {
                Button(
                    test_id: opt.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if path_idx.get() == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| path_idx.set(idx),
                ) {
                    Text(opt.label)
                }
            })
        })
        .collect();

    let picker_buttons: Vec<AnyView> = PICKER_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if picker_idx.get() == idx {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| picker_idx.set(idx),
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let host_resolve = host.clone();
    let host_pick = host.clone();
    let host_save = host;
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "filesystem-showcase-root",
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
                            "Filesystem & File Picker Showcase",
                            test_id: "filesystem-title",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(18.0).color(t.text.primary)
                            },
                        )
                        Text(
                            "Direct-FFI FilesystemSpec (0x0011): StandardPathKind + async pick_files & save_file",
                            style: move || {
                                let t = use_theme();
                                TypedStyle::new().font_size(12.0).color(t.text.secondary)
                            },
                        )
                    }
                    Badge(
                        test_id: "filesystem-status-badge",
                        variant: move || {
                            readout.with(|r| {
                                if r.last_error.is_some() {
                                    BadgeVariant::Danger
                                } else if r.lookups_count > 0 || r.dialogs_count > 0 {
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
                                } else if r.lookups_count > 0 || r.dialogs_count > 0 {
                                    "Active".to_owned()
                                } else {
                                    "Ready".to_owned()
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
                        "1. Standard Platform Directories (standard_path)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {path_buttons}
                    }
                    Button(
                        test_id: "action-resolve-path",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        on_press: move |()| {
                            let opt = PATH_KIND_OPTIONS[path_idx.get()];
                            let Some(client) = resolve_client(&host_resolve) else {
                                readout.with_mut(|r| {
                                    r.last_action = "standard_path failed".to_owned();
                                    r.last_error = Some("Filesystem host not bound".to_owned());
                                });
                                return;
                            };
                            match client.standard_path(opt.kind) {
                                Ok(path) => readout.with_mut(|r| {
                                    r.lookups_count = r.lookups_count.saturating_add(1);
                                    r.last_action = format!("Resolved {} directory", opt.label);
                                    r.resolved_path = Some(path);
                                    r.last_error = None;
                                }),
                                Err(status) => readout.with_mut(|r| {
                                    r.last_action = format!("standard_path({}) failed", opt.label);
                                    r.resolved_path = None;
                                    r.last_error = Some(format!("{status:?}"));
                                }),
                            }
                        },
                    ) {
                        Text("Resolve Standard Path")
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
                        "2. Async File Open & Save Dialogs (pick_files / save_file)",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        {picker_buttons}
                    }
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                        Button(
                            test_id: "action-pick-files",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                let preset = PICKER_PRESETS[picker_idx.get()];
                                let Some(client) = resolve_client(&host_pick) else {
                                    readout.with_mut(|r| {
                                        r.last_action = "pick_files failed".to_owned();
                                        r.last_error = Some("Filesystem host not bound".to_owned());
                                    });
                                    return;
                                };
                                let _ = client.pick_files(
                                    preset.to_picker_options(),
                                    Box::new(move |res| match res {
                                        Ok(files) => readout.with_mut(|r| {
                                            r.dialogs_count = r.dialogs_count.saturating_add(1);
                                            r.last_action = format!(
                                                "Picked {} item(s) via {}",
                                                files.len(),
                                                preset.label
                                            );
                                            r.picked_files = files;
                                            r.last_error = None;
                                        }),
                                        Err(status) => readout.with_mut(|r| {
                                            r.last_action = format!("pick_files error: {status:?}");
                                            r.picked_files.clear();
                                            r.last_error = Some(format!("{status:?}"));
                                        }),
                                    }),
                                );
                            },
                        ) {
                            Text("Open File Picker")
                        }
                        Button(
                            test_id: "action-save-file",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let Some(client) = resolve_client(&host_save) else {
                                    readout.with_mut(|r| {
                                        r.last_action = "save_file failed".to_owned();
                                        r.last_error = Some("Filesystem host not bound".to_owned());
                                    });
                                    return;
                                };
                                let _ = client.save_file(
                                    default_save_options(),
                                    Box::new(move |res| match res {
                                        Ok(Some(path)) => readout.with_mut(|r| {
                                            r.dialogs_count = r.dialogs_count.saturating_add(1);
                                            r.last_action = format!("Saved target: {path}");
                                            r.saved_path = Some(path);
                                            r.last_error = None;
                                        }),
                                        Ok(None) => readout.with_mut(|r| {
                                            r.dialogs_count = r.dialogs_count.saturating_add(1);
                                            r.last_action = "Save dialog dismissed (None)".to_owned();
                                            r.saved_path = None;
                                            r.last_error = None;
                                        }),
                                        Err(status) => readout.with_mut(|r| {
                                            r.last_action = format!("save_file error: {status:?}");
                                            r.saved_path = None;
                                            r.last_error = Some(format!("{status:?}"));
                                        }),
                                    }),
                                );
                            },
                        ) {
                            Text("Open Save Dialog")
                        }
                    }
                }

                Node(
                    test_id: "filesystem-inspector",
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
                        test_id: "filesystem-last-action",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(13.0).color(t.text.primary)
                        },
                    )
                    Text(
                        move || {
                            readout.with(|r| {
                                format!(
                                    "Standard Path: {}",
                                    r.resolved_path.as_deref().unwrap_or("(none)")
                                )
                            })
                        },
                        test_id: "filesystem-resolved-path",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.link)
                        },
                    )
                    Text(
                        move || {
                            readout.with(|r| {
                                if r.picked_files.is_empty() {
                                    "Picked Files: (none)".to_owned()
                                } else {
                                    format!("Picked Files: {}", r.picked_files.join(", "))
                                }
                            })
                        },
                        test_id: "filesystem-picked-files",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().font_size(12.0).color(t.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            readout.with(|r| {
                                format!(
                                    "Save Path: {} | Lookups: {} | Dialogs: {} | Error: {}",
                                    r.saved_path.as_deref().unwrap_or("(none)"),
                                    r.lookups_count,
                                    r.dialogs_count,
                                    r.last_error.as_deref().unwrap_or("none")
                                )
                            })
                        },
                        test_id: "filesystem-save-summary",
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
