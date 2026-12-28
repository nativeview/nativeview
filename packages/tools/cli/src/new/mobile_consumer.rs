//! `mobile-consumer` starter template: safe-area aware tabs and bottom sheet,
//! declarative haptics, multi-touch gestures, and iOS/Android manifest configuration.

use super::{render_web_index_html, TemplateContext, TemplateFile};

pub(super) fn render(ctx: &TemplateContext) -> Vec<TemplateFile> {
    let name = ctx.name;
    let lib_name = &ctx.lib_name;
    let app_id = &ctx.app_id;
    let url_scheme = &ctx.url_scheme;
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
nativeview-haptics = {{ version = "{sdk_req}", features = ["view"] }}
wasm-bindgen = {{ version = "0.2", optional = true }}
"#
    );

    let nv_toml = format!(
        r#"[app]
name = "{name}"
id = "{app_id}"
width = 430
height = 932
keyboard_mode = "resize"
url_schemes = ["{url_scheme}"]

[app.shell]
android = "view"

[apple]
min_ios = "17.0"
uses_non_exempt_encryption = false
url_schemes = ["{url_scheme}"]

[apple.usage_descriptions]
NSPhotoLibraryUsageDescription = "Attach photos to saved items."

[android]
min_sdk = 26
target_sdk = 35
abis = ["arm64-v8a"]
url_schemes = ["{url_scheme}"]
permissions = ["android.permission.INTERNET"]

[web]
root = "web"
index = "index.html"
"#
    );

    let lib_rs = r#"use nativeview::modules::gestures::view::NodeGestureExt;
use nativeview::prelude::*;
use nativeview_haptics::{ImpactStyle, NodeHapticExt, PressHaptic};

#[component]
pub fn App() -> impl View {
    view! {
        UiProvider(presentation: PresentationPolicy::ADAPTIVE) {
            MobileHome()
        }
    }
}

#[component]
fn FeaturedCard(
    saved_count: Signal<u32>,
    last_gesture: Signal<String>,
    sheet_open: Signal<bool>,
) -> impl View {
    Node::new()
        .test_id("featured-card")
        .style(move || {
            let theme = use_theme();
            TypedStyle::col()
                .width_pct(100.0)
                .padding(18.0)
                .gap(8.0)
                .radius(16.0)
                .bg(theme.surface.raised)
                .border(1.0, theme.border.subtle)
        })
        .haptic(PressHaptic::Impact(ImpactStyle::Light))
        .haptic_long_press(PressHaptic::Impact(ImpactStyle::Medium))
        .on_double_tap(move |_| {
            saved_count.update(|n| *n = n.saturating_add(1));
            last_gesture.set("Saved via double-tap".to_owned());
        })
        .on_long_press(move |_| {
            last_gesture.set("Quick actions opened via long-press".to_owned());
            sheet_open.set(true);
        })
        .child(view! {
            Text(
                "Featured Story",
                style: TypedStyle::new().font_size(18.0).font_weight(600),
            )
            Text(
                move || last_gesture.get(),
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new().font_size(13.0).color(theme.text.secondary)
                },
            )
        })
}

#[component]
fn MobileHome() -> impl View {
    let active_tab = Signal::new("discover".to_owned());
    let sheet_open = Signal::new(false);
    let saved_count = Signal::new(2u32);
    let last_gesture = Signal::new("Double-tap or long-press the card below".to_owned());

    view! {
        AppShell(
            safe_area: SafeAreaEdges::ALL,
            top: AnyView::new(view! {
                Navbar(
                    accessibility_label: "App header",
                    trailing: AnyView::new(view! {
                        Button(
                            test_id: "open-sheet-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| sheet_open.set(true),
                        ) {
                            Text("Actions")
                        }
                    }),
                ) {
                    Text("Explore", style: TypedStyle::new().font_size(17.0).font_weight(600))
                }
            }),
            bottom: AnyView::new(view! {
                SafeArea(edges: SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL) {
                    TabsRoot(
                        value: active_tab,
                        has_panels: false,
                        on_change: move |next: String| active_tab.set(next),
                    ) {
                        TabList(
                            accessibility_label: "Primary tabs",
                            gliding: true,
                            nv_style: TypedStyle::row()
                                .width_pct(100.0)
                                .justify(FlexJustify::SpaceAround)
                                .padding_xy(12.0, 8.0),
                        ) {
                            TabTrigger(value: "discover") { Text("Discover") }
                            TabTrigger(value: "saved") { Text("Saved") }
                            TabTrigger(value: "profile") { Text("Profile") }
                        }
                    }
                }
            }),
        ) {
            Col(nv_style: TypedStyle::col().width_pct(100.0).padding(16.0).gap(16.0)) {
                FeaturedCard(
                    saved_count: saved_count,
                    last_gesture: last_gesture,
                    sheet_open: sheet_open,
                )

                Card(nv_style: TypedStyle::col().width_pct(100.0).padding(16.0).gap(10.0)) {
                    CardHeader {
                        CardTitle {
                            Text(move || match active_tab.get().as_str() {
                                "saved" => format!("Saved items ({})", saved_count.get()),
                                "profile" => "Account and preferences".to_owned(),
                                _ => "Today's picks".to_owned(),
                            })
                        }
                        CardDescription {
                            Text("Safe-area insets keep navigation clear of notches and home indicators.")
                        }
                    }
                    CardFooter {
                        Button(
                            test_id: "save-item-btn",
                            variant: ButtonVariant::Primary,
                            on_press: move |()| saved_count.update(|n| *n = n.saturating_add(1)),
                        ) {
                            Text(move || format!("Bookmark ({})", saved_count.get()))
                        }
                    }
                }
            }
        }

        BottomSheet(
            open: sheet_open,
            detents: vec![SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
            initial_detent: 1,
            title: "Quick actions",
            safe_area: SafeAreaEdges::BOTTOM | SafeAreaEdges::HORIZONTAL,
            on_dismiss: move |()| sheet_open.set(false),
        ) {
            Col(nv_style: TypedStyle::col().width_pct(100.0).padding(16.0).gap(12.0)) {
                Text(
                    "Drag the handle or tap outside to dismiss.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new().font_size(14.0).color(theme.text.secondary)
                    },
                )
                Button(
                    variant: ButtonVariant::Primary,
                    on_press: move |()| {
                        saved_count.update(|n| *n = n.saturating_add(1));
                        sheet_open.set(false);
                    },
                ) {
                    Text("Add to saved collection")
                }
                Button(
                    variant: ButtonVariant::Outline,
                    on_press: move |()| sheet_open.set(false),
                ) {
                    Text("Close")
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

Mobile consumer starter scaffolded via `nv new app {name} --template mobile-consumer`.

Includes:
- Safe-area aware `AppShell`, top `Navbar`, bottom `TabsRoot`, and multi-detent `BottomSheet`
- Declarative tactile haptics (`nativeview-haptics`) and double-tap / long-press gestures
- Preconfigured `[apple]` and `[android]` sections in `nativeview.toml`

## Run

```bash
nv dev --web
nv build --target ios-sim
nv build --target android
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
