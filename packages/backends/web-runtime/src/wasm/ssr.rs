//! Browser `wasm32` `SsrRenderResult` bundle returned to browser JS / E2E harnesses.

use wasm_bindgen::prelude::*;

/// Binary `wasm_bindgen` SSR bundle returned to browser JS / E2E harnesses.
#[wasm_bindgen]
pub struct SsrRenderResult {
    base_css: String,
    style_css: String,
    rule_hashes_csv: String,
    rule_count: usize,
    html: String,
    root_hash_hex: String,
}

impl SsrRenderResult {
    pub fn from_output(ssr: nve_backend_web::SsrOutput) -> Self {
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

#[wasm_bindgen]
impl SsrRenderResult {
    #[wasm_bindgen(getter)]
    pub fn base_css(&self) -> String {
        self.base_css.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn style_css(&self) -> String {
        self.style_css.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn rule_hashes_csv(&self) -> String {
        self.rule_hashes_csv.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn rule_count(&self) -> usize {
        self.rule_count
    }

    #[wasm_bindgen(getter)]
    pub fn html(&self) -> String {
        self.html.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn root_hash_hex(&self) -> String {
        self.root_hash_hex.clone()
    }
}
