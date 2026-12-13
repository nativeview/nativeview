//! Declarative `[web]` and `[web.extension]` sections of `nativeview.toml`.

#[cfg(test)]
mod tests;

use nativeview_web_pack::dictionary::DEFAULT_DICTIONARY_HISTORY_LIMIT;
use nativeview_web_pack::hosting::HostingAdapter;
use serde::Deserialize;

use super::validate::{validate_non_empty_label, validate_rel_asset_path, validate_rel_path_inner};
use super::ManifestError;

/// `[web.extension]` section of `nativeview.toml` (Manifest V3 browser extension).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebExtensionSection {
    /// Optional extension name override for MV3 `manifest.json`.
    pub name: Option<String>,
    /// Relative path to the extension popup HTML page (default `"popup.html"`).
    pub popup: String,
    /// Relative path to the MV3 background service worker script (default `"background.js"`).
    pub service_worker: String,
    /// Additional static asset paths copied into the extension bundle.
    pub assets: Vec<String>,
}

impl Default for WebExtensionSection {
    fn default() -> Self {
        Self {
            name: None,
            popup: "popup.html".to_owned(),
            service_worker: "background.js".to_owned(),
            assets: Vec::new(),
        }
    }
}

/// `[web]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSection {
    /// Static web asset root directory (default `"web"`).
    pub root: String,
    /// Entry HTML filename inside `root` (default `"index.html"`).
    pub index: String,
    /// Hosting adapter (`static`, `cloudflare`, `netlify`, `vercel`, `server`).
    pub adapter: HostingAdapter,
    /// Optional brotli size budget in bytes for packed JS + WASM release output.
    pub brotli_budget_bytes: Option<u64>,
    /// Fail release web builds when `brotli_budget_bytes` is exceeded (default `false`).
    pub strict_budget: bool,
    /// Enable RFC 9842 `.dcb` Compression Dictionaries against prior release `.wasm` builds.
    pub dictionaries: bool,
    /// Number of prior release `.wasm` binaries retained for `.dcb` delta generation (default `5`).
    pub dictionary_history: usize,
    /// Optional browser extension (Manifest V3) configuration.
    pub extension: Option<WebExtensionSection>,
}

impl WebSection {
    /// Installed web app icons referenced by the web app manifest.
    pub const PWA_ICON_SIZES: [u32; 2] = [192, 512];
    /// Browser toolbar, extension manager and installation icons for Manifest V3.
    pub const EXTENSION_ICON_SIZES: [u32; 4] = [16, 32, 48, 128];

    /// Generated PNG filename relative to the manifest in each web package.
    #[must_use]
    pub fn icon_filename(side: u32) -> String {
        format!("nv-app-icon-{side}.png")
    }
}

impl Default for WebSection {
    fn default() -> Self {
        Self {
            root: "web".to_owned(),
            index: "index.html".to_owned(),
            adapter: HostingAdapter::Static,
            brotli_budget_bytes: None,
            strict_budget: false,
            dictionaries: false,
            dictionary_history: DEFAULT_DICTIONARY_HISTORY_LIMIT,
            extension: None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawWebExtensionSection {
    name: Option<String>,
    popup: Option<String>,
    service_worker: Option<String>,
    #[serde(default)]
    assets: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawWebSection {
    root: Option<String>,
    index: Option<String>,
    adapter: Option<String>,
    #[serde(alias = "budget", alias = "brotli_budget")]
    brotli_budget_bytes: Option<u64>,
    #[serde(default)]
    strict_budget: bool,
    #[serde(default)]
    dictionaries: bool,
    dictionary_history: Option<usize>,
    extension: Option<RawWebExtensionSection>,
}

pub(super) fn parse_web_section(raw: RawWebSection) -> Result<WebSection, ManifestError> {
    let root = match raw.root.as_deref() {
        Some(v) => validate_rel_path_inner("web.root", v, true)?,
        None => "web".to_owned(),
    };
    let index = match raw.index.as_deref() {
        Some(v) => validate_rel_asset_path("web.index", v)?,
        None => "index.html".to_owned(),
    };
    let adapter = match raw.adapter.as_deref() {
        Some(v) => HostingAdapter::parse(v).map_err(|reason| ManifestError::InvalidField {
            field: "web.adapter",
            reason,
        })?,
        None => HostingAdapter::Static,
    };
    if let Some(0) = raw.brotli_budget_bytes {
        return Err(ManifestError::InvalidField {
            field: "web.brotli_budget_bytes",
            reason: "must be >= 1".to_owned(),
        });
    }
    let dictionary_history = match raw.dictionary_history {
        Some(0) => {
            return Err(ManifestError::InvalidField {
                field: "web.dictionary_history",
                reason: "must be >= 1".to_owned(),
            });
        }
        Some(n) => n,
        None => DEFAULT_DICTIONARY_HISTORY_LIMIT,
    };
    let extension = match raw.extension {
        Some(ext) => {
            let ext_name = ext
                .name
                .as_deref()
                .map(|v| validate_non_empty_label("web.extension.name", v))
                .transpose()?;
            let popup = match ext.popup.as_deref() {
                Some(v) => validate_rel_asset_path("web.extension.popup", v)?,
                None => "popup.html".to_owned(),
            };
            let service_worker = match ext.service_worker.as_deref() {
                Some(v) => validate_rel_asset_path("web.extension.service_worker", v)?,
                None => "background.js".to_owned(),
            };
            let mut assets = Vec::with_capacity(ext.assets.len());
            for a in ext.assets {
                assets.push(validate_rel_asset_path("web.extension.assets", &a)?);
            }
            Some(WebExtensionSection {
                name: ext_name,
                popup,
                service_worker,
                assets,
            })
        }
        None => None,
    };

    Ok(WebSection {
        root,
        index,
        adapter,
        brotli_budget_bytes: raw.brotli_budget_bytes,
        strict_budget: raw.strict_budget,
        dictionaries: raw.dictionaries,
        dictionary_history,
        extension,
    })
}
