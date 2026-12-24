//! Browser mount: the workspace in the browser's history.

use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{mount_reactive_app_with, WebSurfaceController};
use wasm_bindgen::prelude::*;

fn register_web_systems(registry: &mut WebTableRegistry) {
    // Turns `Link`s into `<a href>`.
    nativeview_linking_web::register_linking_web_tables(registry);
    registry.register(nativeview_text_input_web::TextInputWebSystem::new());
}

/// Keeps the mounted workspace alive; dropping it unmounts the surface.
#[wasm_bindgen]
pub struct Workspace {
    controller: WebSurfaceController,
}

impl Drop for Workspace {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl Workspace {
    /// How often the shell, a project frame, a page and a pane were built.
    #[wasm_bindgen(js_name = builtViews)]
    pub fn built_views(&self) -> Vec<u32> {
        crate::app::built_views().to_vec()
    }
}

/// Mounts the workspace inside the DOM element `container_id`, below `base_path`.
#[wasm_bindgen]
pub fn mount(container_id: &str, base_path: String) -> Result<Workspace, JsValue> {
    std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&info.to_string().into())));
    let app = move || {
        let base_path = base_path.clone();
        crate::workspace(move |router| {
            #[allow(clippy::expect_used, reason = "a page always has a history")]
            router.with_browser_history(base_path).expect("browser history")
        })
    };
    let controller = mount_reactive_app_with(app, container_id, register_web_systems)?;
    Ok(Workspace { controller })
}
