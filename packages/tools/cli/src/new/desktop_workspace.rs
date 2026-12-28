//! `desktop-workspace` starter template: multi-pane desktop workspace with sidebar,
//! command palette, keyboard shortcuts, theme polarity switching, and native window chrome.

use super::{render_web_index_html, TemplateContext, TemplateFile};

pub(super) fn render(ctx: &TemplateContext) -> Vec<TemplateFile> {
    let name = ctx.name;
    let lib_name = &ctx.lib_name;
    let app_id = &ctx.app_id;
    let sdk_req = &ctx.sdk_req;
    let cache_section = &ctx.cache_section;

    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib_name}"
crate-type = ["cdylib", "rlib"]

[features]
web = ["nativeview/web", "dep:wasm-bindgen"]

[dependencies]
nativeview = {{ version = "{sdk_req}", default-features = false, features = ["core", "ui"] }}
wasm-bindgen = {{ version = "0.2", optional = true }}
"#
    );

    let nv_toml = format!(
        r#"[app]
name = "{name}"
id = "{app_id}"
width = 1280
height = 820
multi_scene = true

[app.shell]
macos = "macos"
linux = "gtk"
windows = "windows"

[apple]
min_macos = "13.0"

[web]
root = "web"
index = "index.html"
"#
    );

    let lib_rs = r#"use nativeview::prelude::*;
use nativeview::reactive::LocalSignal;

#[derive(Clone, Copy, PartialEq, Eq)]
struct WorkspaceRecord {
    id: &'static str,
    section: &'static str,
    title: &'static str,
    owner: &'static str,
    status: &'static str,
    summary: &'static str,
}

const RECORDS: &[WorkspaceRecord] = &[
    WorkspaceRecord {
        id: "rec-release",
        section: "inbox",
        title: "Prepare quarterly release notes",
        owner: "Release Engineering",
        status: "In review",
        summary: "Verify changelog entries, desktop signing certificates, and migration notes.",
    },
    WorkspaceRecord {
        id: "rec-sync",
        section: "inbox",
        title: "Audit offline cache eviction rules",
        owner: "Storage Team",
        status: "Ready",
        summary: "Confirm local snapshots trim cleanly under low-disk thresholds.",
    },
    WorkspaceRecord {
        id: "rec-shortcuts",
        section: "projects",
        title: "Desktop keyboard navigation pass",
        owner: "Core UI",
        status: "Active",
        summary: "Ensure command palette, split divider, and sidebar focus remain keyboard-accessible.",
    },
    WorkspaceRecord {
        id: "rec-theme",
        section: "settings",
        title: "Theme polarity and contrast verification",
        owner: "Design Systems",
        status: "Verified",
        summary: "Validate system, light, and dark theme polarity across every pane.",
    },
];

fn next_theme_mode(current: ThemeMode) -> ThemeMode {
    match current {
        ThemeMode::System => ThemeMode::Light,
        ThemeMode::Light => ThemeMode::Dark,
        ThemeMode::Dark => ThemeMode::System,
    }
}

fn theme_mode_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "System",
        ThemeMode::Light => "Light",
        ThemeMode::Dark => "Dark",
    }
}

fn command_items() -> Vec<CommandItem> {
    vec![
        CommandItem::new("nav:inbox", "Go to Inbox")
            .with_category("Navigation"),
        CommandItem::new("nav:projects", "Go to Projects")
            .with_category("Navigation"),
        CommandItem::new("nav:settings", "Go to Settings")
            .with_category("Navigation"),
        CommandItem::new("view:sidebar", "Toggle Sidebar")
            .with_category("View")
            .with_shortcut("Cmd/Ctrl+B"),
        CommandItem::new("theme:cycle", "Cycle Theme Polarity")
            .with_category("Appearance")
            .with_shortcut("Cmd/Ctrl+Shift+D"),
    ]
}

#[component]
pub fn App() -> impl View {
    let theme_mode = LocalSignal::new(ThemeMode::System);

    view! {
        UiProvider(mode: move || theme_mode.get()) {
            ShortcutProvider {
                WorkspaceShell(theme_mode: theme_mode)
            }
        }
    }
}

#[component]
fn WorkspaceShell(theme_mode: LocalSignal<ThemeMode>) -> impl View {
    let section = Signal::new("inbox".to_owned());
    let selected_id = Signal::new(RECORDS[0].id.to_owned());
    let sidebar_mode = LocalSignal::new(SidebarMode::Expanded);
    let palette_open = Signal::new(false);

    let cmd_k = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
        .allow_in_text_input();
    let cmd_b = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyB);
    let cmd_shift_d =
        ShortcutSpec::physical(ModFlags::PRIMARY | ModFlags::SHIFT, PhysicalKeyCode::KeyD);

    use_shortcut(cmd_k, move || {
        palette_open.update(|open| *open = !*open);
    });
    use_shortcut(cmd_b, move || {
        sidebar_mode.with_mut(|mode| {
            *mode = match *mode {
                SidebarMode::Expanded => SidebarMode::Rail,
                SidebarMode::Rail | SidebarMode::Hidden => SidebarMode::Expanded,
            };
        });
    });
    use_shortcut(cmd_shift_d, move || {
        theme_mode.with_mut(|mode| *mode = next_theme_mode(*mode));
    });

    let active_section_sync = section;
    let on_command_select = move |cmd_id: String| {
        match cmd_id.as_str() {
            "nav:inbox" => active_section_sync.set("inbox".to_owned()),
            "nav:projects" => active_section_sync.set("projects".to_owned()),
            "nav:settings" => active_section_sync.set("settings".to_owned()),
            "view:sidebar" => sidebar_mode.with_mut(|mode| {
                *mode = match *mode {
                    SidebarMode::Expanded => SidebarMode::Rail,
                    SidebarMode::Rail | SidebarMode::Hidden => SidebarMode::Expanded,
                };
            }),
            "theme:cycle" => theme_mode.with_mut(|mode| *mode = next_theme_mode(*mode)),
            _ => {}
        }
        palette_open.set(false);
    };

    view! {
        SidebarLayout(
            active: section,
            on_active_change: move |next: Option<String>| {
                if let Some(value) = next {
                    section.set(value);
                }
            },
            mode: move || sidebar_mode.get(),
            on_mode_change: move |next: SidebarMode| sidebar_mode.set(next),
            sidebar: AnyView::new(view! {
                Sidebar(accessibility_label: "Workspace navigation") {
                    SidebarHeader {
                        Row(
                            nv_style: TypedStyle::row()
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::SpaceBetween)
                                .width_pct(100.0)
                                .padding_xy(8.0, 6.0),
                        ) {
                            Text(
                                "Workspace",
                                style: TypedStyle::new().font_size(14.0).font_weight(600),
                            )
                            Badge(label: "Desktop", variant: BadgeVariant::Neutral)
                        }
                    }
                    SidebarBody {
                        SidebarGroup {
                            SidebarGroupLabel(label: "Views")
                            SidebarItem(value: "inbox", label: "Inbox")
                            SidebarItem(value: "projects", label: "Projects")
                            SidebarItem(value: "settings", label: "Settings")
                        }
                    }
                    SidebarFooter {
                        Row(
                            nv_style: TypedStyle::row()
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::SpaceBetween)
                                .width_pct(100.0)
                                .padding_xy(8.0, 6.0),
                        ) {
                            Text(
                                move || format!("Theme: {}", theme_mode_label(theme_mode.get())),
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .color(theme.text.secondary)
                                },
                            )
                        }
                    }
                }
            }),
            content: AnyView::new(view! {
                SidebarContent {
                    Col(
                        nv_style: move || {
                            let theme = use_theme();
                            TypedStyle::col()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .bg(theme.surface.canvas)
                        },
                    ) {
                        Toolbar(
                            accessibility_label: "Window chrome toolbar",
                            nv_style: move || {
                                let theme = use_theme();
                                TypedStyle::row()
                                    .width_pct(100.0)
                                    .align(FlexAlign::Center)
                                    .justify(FlexJustify::SpaceBetween)
                                    .padding_xy(16.0, 10.0)
                                    .bg(theme.surface.base)
                                    .border_bottom_width(1.0)
                                    .border_bottom_color(theme.border.subtle)
                            },
                        ) {
                            Row(nv_style: TypedStyle::row().align(FlexAlign::Center).gap(10.0)) {
                                SidebarTrigger {}
                                Text(
                                    move || format!("Workspace / {}", section.get()),
                                    style: TypedStyle::new().font_size(14.0).font_weight(600),
                                )
                            }
                            Row(nv_style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                                Button(
                                    test_id: "open-command-palette",
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| palette_open.set(true),
                                ) {
                                    Row(nv_style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                                        Text("Commands")
                                        ShortcutHint(spec: cmd_k)
                                    }
                                }
                                Button(
                                    test_id: "cycle-theme-polarity",
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| {
                                        theme_mode.with_mut(|mode| *mode = next_theme_mode(*mode));
                                    },
                                ) {
                                    Text(move || format!("Theme: {}", theme_mode_label(theme_mode.get())))
                                }
                            }
                        }

                        Node(style: TypedStyle::col().flex_grow(1.0).width_pct(100.0)) {
                            SplitPane(
                                orientation: Orientation::Horizontal,
                                initial_ratio: 0.42,
                                snap_points: true,
                                accessibility_label: "Workspace list and detail split",
                                primary: AnyView::new(view! {
                                    RecordListPane(
                                        section: section,
                                        selected_id: selected_id,
                                    )
                                }),
                                secondary: AnyView::new(view! {
                                    RecordDetailPane(selected_id: selected_id)
                                }),
                            )
                        }
                    }
                }
            }),
        )

        CommandPalette(
            open: palette_open,
            items: command_items(),
            on_select: on_command_select,
            on_open_change: move |next: bool| palette_open.set(next),
            on_close: move |()| palette_open.set(false),
            placeholder: "Type a command...",
        )
    }
}

#[component]
fn RecordListPane(section: Signal<String>, selected_id: Signal<String>) -> impl View {
    let mut list = Node::new()
        .style(
            TypedStyle::col()
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(16.0)
                .gap(8.0),
        )
        .child(
            Text(move || format!("Section: {}", section.get())).style(move || {
                let theme = use_theme();
                TypedStyle::new().font_size(12.0).color(theme.text.secondary)
            }),
        );

    for record in RECORDS {
        let record = *record;
        list = list.child(view! {
            Button(
                variant: move || {
                    if selected_id.get() == record.id {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Ghost
                    }
                },
                on_press: move |()| selected_id.set(record.id.to_owned()),
                nv_style: TypedStyle::col()
                    .width_pct(100.0)
                    .align(FlexAlign::FlexStart)
                    .padding(12.0)
                    .gap(4.0),
            ) {
                Text(record.title, style: TypedStyle::new().font_size(14.0).font_weight(500))
                Text(
                    format!("{} · {}", record.owner, record.status),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new().font_size(12.0).color(theme.text.secondary)
                    },
                )
            }
        });
    }

    list
}

#[component]
fn RecordDetailPane(selected_id: Signal<String>) -> impl View {
    let active_record = move || {
        let id = selected_id.get();
        RECORDS
            .iter()
            .find(|rec| rec.id == id)
            .copied()
            .unwrap_or(RECORDS[0])
    };

    view! {
        Col(nv_style: TypedStyle::col().width_pct(100.0).height_pct(100.0).padding(24.0).gap(16.0)) {
            Card(nv_style: TypedStyle::col().width_pct(100.0).padding(20.0).gap(12.0)) {
                CardHeader {
                    CardTitle {
                        Text(move || active_record().title.to_owned())
                    }
                    CardDescription {
                        Text(move || {
                            let rec = active_record();
                            format!("Owner: {} · Status: {}", rec.owner, rec.status)
                        })
                    }
                }
                CardContent {
                    Text(move || active_record().summary.to_owned())
                }
            }
        }
    }
}

// The app's `nv_get_interface` export. Only a leaf package (no dependents, no `[[bin]]`) may
// export it; split the export into a cdylib-only crate before another crate depends on this one.
#[cfg(not(target_arch = "wasm32"))]
mod native_export {
    struct AppSpec;

    impl nativeview::app::ReactiveAppSpec for AppSpec {
        fn create_surface(surface_id: nativeview::abi::SurfaceId) -> super::ReactiveSurface {
            super::ReactiveSurface::new(surface_id, super::App::new)
        }
    }

    type NativeApp = nativeview::app::ReactiveSurfaceApp<AppSpec>;
    nativeview::engine::export_nv_app!(NativeApp);
}

#[cfg(all(feature = "web", target_arch = "wasm32"))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web_main() {
    let _ = nativeview::backends::web_runtime::mount_reactive_app_with(
        App::new,
        "nv-root",
        nativeview::web::register_default_web_systems,
    );
}
"#
    .to_owned();

    let readme = format!(
        r#"# {name}

Desktop workspace starter scaffolded via `nv new app {name} --template desktop-workspace`.

Includes:
- Collapsible `SidebarLayout` navigation rail and resizable `SplitPane` detail view
- `CommandPalette` bound to `Cmd/Ctrl+K`, sidebar toggle on `Cmd/Ctrl+B`, and theme polarity on `Cmd/Ctrl+Shift+D`
- Reactive `System` / `Light` / `Dark` theme polarity in `UiProvider`
- Native desktop window chrome settings in `nativeview.toml`

## Run

```bash
nv dev --skia
nv dev --web
nv build --target macos
```
{cache_section}"#
    );

    vec![
        TemplateFile {
            rel_path: "Cargo.toml",
            contents: cargo_toml,
        },
        TemplateFile {
            rel_path: "nativeview.toml",
            contents: nv_toml,
        },
        TemplateFile {
            rel_path: "src/lib.rs",
            contents: lib_rs,
        },
        TemplateFile {
            rel_path: "web/index.html",
            contents: render_web_index_html(ctx),
        },
        TemplateFile {
            rel_path: "README.md",
            contents: readme,
        },
    ]
}
