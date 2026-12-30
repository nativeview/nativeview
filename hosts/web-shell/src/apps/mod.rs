//! Optional workspace demo app plugins registered into [`crate::registry`].

#[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
pub mod issues;
#[cfg(feature = "app-kitchen-sink")]
pub mod kitchen_sink;
#[cfg(feature = "app-studio")]
pub mod studio;

#[cfg(all(test, any(feature = "app-studio", feature = "app-kitchen-sink")))]
mod settings_tests;

use crate::registry::WebAppDescriptor;

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
mod module;

#[cfg(all(target_arch = "wasm32", any(feature = "app-studio", feature = "app-kitchen-sink")))]
macro_rules! export_wasm_app_aliases {
    ($slug:literal, $start:ident, $start_s:ident) => {
        pub mod wasm_exports {
            use wasm_bindgen::prelude::*;
            use crate::wasm_shell::{start_web_app, start_web_app_on_surface, WebAppController};
            #[wasm_bindgen] pub fn $start(m: &str, w: Option<String>) -> Result<WebAppController, JsValue> { start_web_app($slug, m, w) }
            #[wasm_bindgen] pub fn $start_s(s: u32, m: &str, w: Option<String>) -> Result<WebAppController, JsValue> { start_web_app_on_surface($slug, s, m, w) }
        }
    };
}

#[cfg(all(target_arch = "wasm32", any(feature = "app-studio", feature = "app-kitchen-sink")))]
pub(crate) use export_wasm_app_aliases;

pub(crate) fn builtin_descriptors() -> Vec<WebAppDescriptor> {
    vec![
        #[cfg(feature = "app-studio")]
        studio::descriptor(),
        #[cfg(feature = "app-kitchen-sink")]
        kitchen_sink::descriptor(),
        #[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
        issues::descriptor(),
    ]
}
