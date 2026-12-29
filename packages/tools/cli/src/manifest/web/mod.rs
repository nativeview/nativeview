//! Declarative `[web]` and `[web.extension]` sections of `nativeview.toml`.

mod images;
mod pwa;
#[cfg(test)]
mod tests;

pub use images::WebImagesSection;
pub use pwa::{
    infer_pwa_icon_mime, WebPwaDisplay, WebPwaIcon, WebPwaSection, WebPwaServiceWorker,
};

use nativeview_web_delivery::boot_plan::PreconnectOrigin;
use nativeview_web_pack::dictionary::DEFAULT_DICTIONARY_HISTORY_LIMIT;
use nativeview_web_delivery::font::{
    DEFAULT_FONT_STYLE, DEFAULT_FONT_WEIGHT, DEFAULT_INLINE_FONT_MAX_BYTES, FontDisplay,
};
use nativeview_web_pack::hosting::HostingAdapter;
use nativeview_web_pack::wasm_opt::WasmDebugInfo;
use serde::Deserialize;

use super::validate::{validate_non_empty_label, validate_rel_asset_path, validate_rel_path_inner};
use super::ManifestError;

/// Web compilation engine (`wasm` default | `dual` | `js`).
///
/// - `wasm`: standard LLVM `wasm32-unknown-unknown` + `wasm-bindgen` bundle.
/// - `dual`: standard WASM bundle plus zero-WASM `rustc-codegen-js` fallback (`shim.<h>.js` +
///   `<lib>.fallback.<h>.js`), booted through a tiny wrapper that fetches 0 bytes of fallback JS
///   on WASM-capable browsers and automatically switches to JS when `WebAssembly` is unavailable.
/// - `js`: zero-WASM `rustc-codegen-js` bundle only (skips `wasm-bindgen` and `wasm-opt`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WebEngine {
    /// Standard LLVM `wasm32-unknown-unknown` + `wasm-bindgen` bundle.
    #[default]
    Wasm,
    /// Standard WASM bundle plus zero-WASM `rustc-codegen-js` fallback for Safari Lockdown Mode.
    Dual,
    /// Zero-WASM `rustc-codegen-js` bundle only (skips `wasm-bindgen` and `wasm-opt`).
    Js,
}

impl WebEngine {
    /// Parses a `[web].engine` or `--web-engine` value (`wasm`, `dual`, `js`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("wasm") {
            Ok(Self::Wasm)
        } else if trimmed.eq_ignore_ascii_case("dual") {
            Ok(Self::Dual)
        } else if trimmed.eq_ignore_ascii_case("js") {
            Ok(Self::Js)
        } else {
            Err(format!(
                "invalid web engine '{trimmed}' (expected one of: wasm, dual, js)"
            ))
        }
    }

    /// Canonical lowercase CLI/manifest spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wasm => "wasm",
            Self::Dual => "dual",
            Self::Js => "js",
        }
    }
}

/// Controls size-optimized `std` (`-Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size`
/// for WASM and `std/optimize_for_size` for `rustc-codegen-js`) on release web builds.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BuildStdMode {
    /// Automatically enable on release builds when nightly + `rust-src` are available; fall back
    /// cleanly to prebuilt `std` on stable toolchains or when `rust-src` is missing.
    #[default]
    Auto,
    /// Require size-optimized `std` on release builds (error if `-Zbuild-std` is unavailable).
    On,
    /// Disable size-optimized `std` (always use prebuilt `std` / default sysroot features).
    Off,
}

impl BuildStdMode {
    /// Canonical lowercase spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "on",
            Self::Off => "off",
        }
    }

    /// Whether `rustc-codegen-js` sysroot builds should enable `std/optimize_for_size`.
    #[must_use]
    pub const fn resolve_js_std(self, release: bool) -> bool {
        release && !matches!(self, Self::Off)
    }
}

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

/// `[[web.fonts]]` entry in `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebFontSpec {
    /// CSS `font-family` name (e.g. `"Geist"`).
    pub family: String,
    /// Relative path to the font file (resolved against `[web].root`, falling back to crate root).
    pub path: String,
    /// CSS `font-weight` descriptor (default `"400"`).
    pub weight: String,
    /// CSS `font-style` descriptor (default `"normal"`).
    pub style: String,
    /// Whether this font is critical for first paint (default `false`).
    pub critical: bool,
    /// Optional explicit CSS `font-display` override.
    pub display: Option<FontDisplay>,
    /// Optional CSS `unicode-range` descriptor.
    pub unicode_range: Option<String>,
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
    /// Web compilation engine (`wasm` default, `dual` for Safari Lockdown Mode fallback, `js` only).
    pub engine: WebEngine,
    /// Size-optimized `std` (`optimize_for_size`) policy for release web builds (`auto` default).
    pub optimize_std: BuildStdMode,
    /// Optional brotli size budget in bytes for packed JS + WASM release output.
    pub brotli_budget_bytes: Option<u64>,
    /// Fail release web builds when `brotli_budget_bytes` is exceeded (default `false`).
    pub strict_budget: bool,
    /// Enable RFC 9842 `.dcb` Compression Dictionaries against prior release `.wasm` builds (default `true`).
    pub dictionaries: bool,
    /// Number of prior release `.wasm` binaries retained for `.dcb` delta generation (default `5`).
    pub dictionary_history: usize,
    /// Maximum raw byte size for inlining critical `.woff2` fonts into `<style data-nv-fonts>`
    /// (default `32768`; `0` disables inlining).
    pub inline_font_max_bytes: usize,
    /// Declared web font faces (`[[web.fonts]]`).
    pub fonts: Vec<WebFontSpec>,
    /// Optional third-party / API origins (`https://...`, `wss://...`) emitted as `rel=preconnect`
    /// in HTML `<head>` and RFC 8288 `Link` Early Hints headers.
    pub preconnect: Vec<String>,
    /// Optional browser extension (Manifest V3) configuration.
    pub extension: Option<WebExtensionSection>,
    /// Optional PWA manifest and origin-root Service Worker configuration (`[web.pwa]`).
    pub pwa: Option<WebPwaSection>,
    /// Optional build-time responsive image resizing & WebP/AVIF configuration (`[web.images]`).
    pub images: Option<WebImagesSection>,
    /// Controls DWARF preservation and optional `.wasm.map` emission during `wasm-opt`
    /// (`"strip"` default, `"dwarf"`, or `"source-map"` with optional `source_map_url`).
    pub wasm_debug: WasmDebugInfo,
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
            engine: WebEngine::Wasm,
            optimize_std: BuildStdMode::Auto,
            brotli_budget_bytes: None,
            strict_budget: false,
            dictionaries: true,
            dictionary_history: DEFAULT_DICTIONARY_HISTORY_LIMIT,
            inline_font_max_bytes: DEFAULT_INLINE_FONT_MAX_BYTES,
            fonts: Vec::new(),
            preconnect: Vec::new(),
            extension: None,
            pwa: None,
            images: None,
            wasm_debug: WasmDebugInfo::Strip,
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

const fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawWebFontSpec {
    family: String,
    path: String,
    weight: Option<String>,
    style: Option<String>,
    #[serde(default)]
    critical: bool,
    display: Option<String>,
    unicode_range: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawBuildStdValue {
    Bool(bool),
    Str(String),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawWebSection {
    root: Option<String>,
    index: Option<String>,
    adapter: Option<String>,
    engine: Option<String>,
    optimize_std: Option<RawBuildStdValue>,
    #[serde(alias = "budget", alias = "brotli_budget")]
    brotli_budget_bytes: Option<u64>,
    #[serde(default)]
    strict_budget: bool,
    #[serde(default = "default_true")]
    dictionaries: bool,
    dictionary_history: Option<usize>,
    inline_font_max_bytes: Option<usize>,
    #[serde(default)]
    fonts: Vec<RawWebFontSpec>,
    #[serde(default)]
    preconnect: Vec<String>,
    extension: Option<RawWebExtensionSection>,
    pwa: Option<pwa::RawWebPwaSection>,
    service_worker: Option<pwa::RawWebPwaServiceWorker>,
    images: Option<images::RawWebImagesSection>,
    wasm_debug: Option<String>,
    source_map_url: Option<String>,
}

impl Default for RawWebSection {
    fn default() -> Self {
        Self {
            root: None,
            index: None,
            adapter: None,
            engine: None,
            optimize_std: None,
            brotli_budget_bytes: None,
            strict_budget: false,
            dictionaries: true,
            dictionary_history: None,
            inline_font_max_bytes: None,
            fonts: Vec::new(),
            preconnect: Vec::new(),
            extension: None,
            pwa: None,
            service_worker: None,
            images: None,
            wasm_debug: None,
            source_map_url: None,
        }
    }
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
    let engine = match raw.engine.as_deref() {
        Some(v) => WebEngine::parse(v).map_err(|reason| ManifestError::InvalidField {
            field: "web.engine",
            reason,
        })?,
        None => WebEngine::Wasm,
    };
    let optimize_std = match raw.optimize_std {
        None => BuildStdMode::Auto,
        Some(RawBuildStdValue::Bool(true)) => BuildStdMode::On,
        Some(RawBuildStdValue::Bool(false)) => BuildStdMode::Off,
        Some(RawBuildStdValue::Str(s)) => match s.trim() {
            "auto" => BuildStdMode::Auto,
            "on" => BuildStdMode::On,
            "off" => BuildStdMode::Off,
            other => {
                return Err(ManifestError::InvalidField {
                    field: "web.optimize_std",
                    reason: format!(
                        "invalid value '{other}' (expected \"auto\", \"on\", \"off\", true, or false)"
                    ),
                });
            }
        },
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

    let inline_font_max_bytes = raw
        .inline_font_max_bytes
        .unwrap_or(DEFAULT_INLINE_FONT_MAX_BYTES);
    let mut fonts = Vec::with_capacity(raw.fonts.len());
    for raw_font in raw.fonts {
        let family = validate_non_empty_label("web.fonts.family", &raw_font.family)?;
        let path = validate_rel_asset_path("web.fonts.path", &raw_font.path)?;
        let weight = match raw_font.weight.as_deref() {
            Some(v) => validate_non_empty_label("web.fonts.weight", v)?,
            None => DEFAULT_FONT_WEIGHT.to_owned(),
        };
        let style = match raw_font.style.as_deref() {
            Some(v) => validate_non_empty_label("web.fonts.style", v)?,
            None => DEFAULT_FONT_STYLE.to_owned(),
        };
        let display = raw_font
            .display
            .as_deref()
            .map(|v| {
                FontDisplay::parse(v).map_err(|reason| ManifestError::InvalidField {
                    field: "web.fonts.display",
                    reason,
                })
            })
            .transpose()?;
        let unicode_range = raw_font
            .unicode_range
            .as_deref()
            .map(|v| validate_non_empty_label("web.fonts.unicode_range", v))
            .transpose()?;
        fonts.push(WebFontSpec {
            family,
            path,
            weight,
            style,
            critical: raw_font.critical,
            display,
            unicode_range,
        });
    }

    let mut preconnect = Vec::with_capacity(raw.preconnect.len());
    for raw_origin in raw.preconnect {
        let Some(parsed) = PreconnectOrigin::from_url(&raw_origin, None) else {
            return Err(ManifestError::InvalidField {
                field: "web.preconnect",
                reason: format!(
                    "invalid preconnect URL '{raw_origin}' (expected absolute http/https/ws/wss origin)"
                ),
            });
        };
        if !preconnect.contains(&parsed.origin) {
            preconnect.push(parsed.origin);
        }
    }

    let wasm_debug = match raw.wasm_debug.as_deref() {
        Some(v) => {
            let trimmed = v.trim();
            if trimmed.eq_ignore_ascii_case("strip") || trimmed.eq_ignore_ascii_case("dwarf") {
                WasmDebugInfo::parse(trimmed, raw.source_map_url).map_err(|reason| {
                    ManifestError::InvalidField {
                        field: "web.source_map_url",
                        reason,
                    }
                })?
            } else if trimmed.eq_ignore_ascii_case("source-map")
                || trimmed.eq_ignore_ascii_case("sourcemap")
            {
                WasmDebugInfo::parse(trimmed, raw.source_map_url).map_err(|reason| {
                    ManifestError::InvalidField {
                        field: "web.source_map_url",
                        reason,
                    }
                })?
            } else {
                WasmDebugInfo::parse(trimmed, raw.source_map_url).map_err(|reason| {
                    ManifestError::InvalidField {
                        field: "web.wasm_debug",
                        reason,
                    }
                })?
            }
        }
        None if raw.source_map_url.is_some() => WasmDebugInfo::parse(
            "source-map",
            raw.source_map_url,
        )
        .map_err(|reason| ManifestError::InvalidField {
            field: "web.source_map_url",
            reason,
        })?,
        None => WasmDebugInfo::Strip,
    };

    let pwa = pwa::parse_web_pwa_section(raw.pwa, raw.service_worker)?;
    let images = images::parse_web_images_section(raw.images)?;

    Ok(WebSection {
        root,
        index,
        adapter,
        engine,
        optimize_std,
        brotli_budget_bytes: raw.brotli_budget_bytes,
        strict_budget: raw.strict_budget,
        dictionaries: raw.dictionaries,
        dictionary_history,
        inline_font_max_bytes,
        fonts,
        preconnect,
        extension,
        pwa,
        images,
        wasm_debug,
    })
}
