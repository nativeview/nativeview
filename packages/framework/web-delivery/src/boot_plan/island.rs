//! Document hydration modes ([`WebHydrationMode`]) and first-class island preload descriptors
//! ([`IslandAssetSpec`]) for [`crate::boot_plan::WebBootPlan`].

use serde::{Deserialize, Serialize};

use crate::manifest::{
    AssetManifest, contains_header_control_chars, format_link_target_uri, format_modulepreload_tag,
    format_wasm_preload_tag,
};

/// Controls which JS/WASM assets a [`crate::boot_plan::WebBootPlan`] preloads for an HTML document.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WebHydrationMode {
    /// Default: preload the parent app [`AssetManifest`] (if configured) plus any registered
    /// [`IslandAssetSpec`] entries.
    #[default]
    Full,
    /// Standalone islands-only document: skip the parent app [`AssetManifest`] and preload only
    /// registered [`IslandAssetSpec`] entries (JS `modulepreload` + `.wasm` `preload`).
    IslandsOnly,
    /// Pure static HTML document: skip both parent app [`AssetManifest`] and registered islands
    /// (emit only `preconnect`, `favicon`, and `speculation`).
    Static,
}

/// Preload specification for a single mounted WASM/ESM island bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandAssetSpec {
    /// Relative slash-separated path to the island's ES module entry
    /// (e.g. `"examples/_islands/studio/dist/nativeview_web_shell.abc123.js"`).
    pub js_path: String,
    /// Optional relative slash-separated path to the island's `.wasm` binary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm_path: Option<String>,
    /// Optional Subresource Integrity digest (`sha384-...`) for `js_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub js_integrity: Option<String>,
    /// Optional Subresource Integrity digest (`sha384-...`) for `wasm_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm_integrity: Option<String>,
}

impl IslandAssetSpec {
    /// Creates an [`IslandAssetSpec`] for an island's ES module entry path.
    #[must_use]
    pub fn new(js_path: impl Into<String>) -> Self {
        Self {
            js_path: js_path.into(),
            wasm_path: None,
            js_integrity: None,
            wasm_integrity: None,
        }
    }

    /// Creates an [`IslandAssetSpec`] from a packed [`AssetManifest`], carrying its entry JS,
    /// optional `.wasm` binary, and any SRI integrity digests.
    #[must_use]
    pub fn from_manifest(manifest: &AssetManifest) -> Self {
        Self {
            js_path: manifest.entry.path.clone(),
            wasm_path: manifest.wasm.as_ref().map(|w| w.path.clone()),
            js_integrity: manifest.entry.integrity.clone(),
            wasm_integrity: manifest.wasm.as_ref().and_then(|w| w.integrity.clone()),
        }
    }

    /// Sets the island's `.wasm` binary path.
    #[must_use]
    pub fn with_wasm(mut self, wasm_path: impl Into<String>) -> Self {
        let raw = wasm_path.into();
        let trimmed = raw.trim();
        self.wasm_path = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    /// Sets the optional SRI integrity digest (`sha384-...`) for `js_path`.
    #[must_use]
    pub fn with_js_integrity(mut self, integrity: impl Into<String>) -> Self {
        let raw = integrity.into();
        let trimmed = raw.trim();
        self.js_integrity = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    /// Sets the optional SRI integrity digest (`sha384-...`) for `wasm_path`.
    #[must_use]
    pub fn with_wasm_integrity(mut self, integrity: impl Into<String>) -> Self {
        let raw = integrity.into();
        let trimmed = raw.trim();
        self.wasm_integrity = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    /// Returns `(raw_href, escaped_href, link_tag_html)` entries for this island's JS and optional
    /// `.wasm` assets under `base_path`, skipping blank or control-character paths.
    pub(crate) fn head_preload_entries(&self, base_path: &str) -> Vec<(String, String, String)> {
        let mut entries = Vec::with_capacity(1 + usize::from(self.wasm_path.is_some()));
        let js = self.js_path.trim();
        if !js.is_empty() && !contains_header_control_chars(js) {
            entries.push(format_modulepreload_tag(
                base_path,
                js,
                self.js_integrity.as_deref(),
            ));
        }
        if let Some(wasm) = self
            .wasm_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !contains_header_control_chars(s))
        {
            entries.push(format_wasm_preload_tag(
                base_path,
                wasm,
                self.wasm_integrity.as_deref(),
            ));
        }
        entries
    }

    /// Returns RFC 8288 `Link` header entries for this island's JS and optional `.wasm` assets.
    pub(crate) fn early_hints_link_entries(&self, base_path: &str) -> Vec<String> {
        let mut entries = Vec::with_capacity(1 + usize::from(self.wasm_path.is_some()));
        let js = self.js_path.trim();
        if !js.is_empty()
            && let Some(uri) = format_link_target_uri(base_path, js)
        {
            entries.push(format!("<{uri}>; rel=modulepreload; crossorigin"));
        }
        if let Some(wasm) = self
            .wasm_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Some(uri) = format_link_target_uri(base_path, wasm)
        {
            entries.push(format!("<{uri}>; rel=preload; as=fetch; crossorigin"));
        }
        entries
    }
}
