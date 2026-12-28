//! Default minimal `basic` NativeView starter template.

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
width = 1024
height = 720

[web]
root = "web"
index = "index.html"
"#
    );

    let lib_rs = r#"use nativeview::prelude::*;

#[component]
pub fn App() -> impl View {
    let count = Signal::new(0i32);
    view! {
        Node(
            style: TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(24.0)
                .gap(16.0),
        ) {
            Text(
                "Hello from NativeView ({count})",
                style: TypedStyle::new().font_size(24.0),
            )
            Button(on_press: move |()| count.update(|n| *n += 1)) {
                Text("Increment")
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
    nativeview::backends::web_runtime::mount_reactive_app(App::new);
}
"#
    .to_owned();

    let readme = format!(
        r#"# {name}

Standalone NativeView application scaffolded via `nv new app {name}`.

## Run

```bash
nv dev --web
nv build --target web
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
