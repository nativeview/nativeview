//! Default minimal `basic` NativeView starter template.

use super::{starter_files, TemplateContext, TemplateFile};

pub(super) fn render(ctx: &TemplateContext) -> Vec<TemplateFile> {
    let name = ctx.name;
    let app_id = &ctx.app_id;
    let cache_section = &ctx.cache_section;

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

    starter_files(ctx, nv_toml, lib_rs, readme)
}
