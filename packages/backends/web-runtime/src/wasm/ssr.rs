//! Browser `wasm32` `SsrRenderResult` bundle returned to browser JS / E2E harnesses.

#[cfg(feature = "wasm-bindgen-exports")]
use wasm_bindgen::prelude::*;

/// Binary SSR bundle returned to browser JS / E2E harnesses.
#[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen)]
pub struct SsrRenderResult {
    base_css: String,
    style_css: String,
    rule_hashes_csv: String,
    rule_count: usize,
    html: String,
    root_hash_hex: String,
}

impl SsrRenderResult {
    /// Takes the output of the server renderer.
    pub fn from_output(ssr: nativeview_backend_web::SsrOutput) -> Self {
        let rule_count = ssr.rule_hashes.len();
        let rule_hashes_csv = ssr.rule_hashes.join(",");
        Self {
            base_css: ssr.base_css.to_owned(),
            style_css: ssr.style_css,
            rule_hashes_csv,
            rule_count,
            html: ssr.html,
            root_hash_hex: format!("{:016x}", ssr.root_hash),
        }
    }
}

#[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen)]
impl SsrRenderResult {
    /// Styles that every page has.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn base_css(&self) -> String {
        self.base_css.clone()
    }

    /// Styles of this page.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn style_css(&self) -> String {
        self.style_css.clone()
    }

    /// Hashes of the rules in `style_css`, separated by commas.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn rule_hashes_csv(&self) -> String {
        self.rule_hashes_csv.clone()
    }

    /// How many rules `style_css` has.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn rule_count(&self) -> usize {
        self.rule_count
    }

    /// The markup.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn html(&self) -> String {
        self.html.clone()
    }

    /// Hash of the tree, which hydration compares.
    #[cfg_attr(feature = "wasm-bindgen-exports", wasm_bindgen(getter))]
    pub fn root_hash_hex(&self) -> String {
        self.root_hash_hex.clone()
    }
}
