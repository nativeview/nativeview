//! Declarative `[ui]` and `[ui.registries]` sections of `nativeview.toml`
//! (`#[serde(deny_unknown_fields)]`) for `nv add` copy-in components, blocks, and external
//! registries.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{validate_non_empty_label, validate_rel_path_inner, ManifestError};

/// Default target directory where `nv add` writes copy-in components.
pub const DEFAULT_UI_DIR: &str = "src/ui";
/// Default design-system preset name for `nv add`.
pub const DEFAULT_UI_PRESET: &str = "precision";
/// Default headless primitives crate path imported by generated components.
pub const DEFAULT_UI_PRIMITIVES: &str = "nativeview_primitives";

const VALID_PRESETS: &[&str] = &["precision", "shadcn", "editorial", "soft", "high-contrast"];

/// Validated target for one named entry in `[ui.registries]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryTarget {
    /// Base URL, `{name}` URL template, or local directory/file path.
    pub url: String,
    /// Optional HTTP headers (values may reference `${ENV_VAR}` placeholders expanded at fetch time).
    pub headers: BTreeMap<String, String>,
}

impl RegistryTarget {
    /// Constructs a target with no extra HTTP headers.
    #[must_use]
    pub fn simple(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: BTreeMap::new(),
        }
    }
}

/// Validated `[ui]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSection {
    /// Relative directory where `nv add` writes generated components (default `"src/ui"`).
    pub dir: String,
    /// Design-system preset id (`"precision"`, `"shadcn"`, `"editorial"`, `"soft"`, `"high-contrast"`)
    /// or portable `nv1:...` preset code.
    pub preset: String,
    /// Rust path for headless primitives (default `"nativeview_primitives"`).
    pub primitives: String,
    /// Named external registries (`"@namespace" => RegistryTarget`).
    pub registries: BTreeMap<String, RegistryTarget>,
}

impl Default for UiSection {
    fn default() -> Self {
        Self {
            dir: DEFAULT_UI_DIR.to_owned(),
            preset: DEFAULT_UI_PRESET.to_owned(),
            primitives: DEFAULT_UI_PRIMITIVES.to_owned(),
            registries: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawRegistryTarget {
    Simple(String),
    Detailed(RawRegistryTargetDetailed),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRegistryTargetDetailed {
    url: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawUiSection {
    dir: Option<String>,
    preset: Option<String>,
    primitives: Option<String>,
    #[serde(default)]
    registries: BTreeMap<String, RawRegistryTarget>,
}

pub(super) fn parse_ui_section(
    raw: Option<RawUiSection>,
) -> Result<Option<UiSection>, ManifestError> {
    let Some(raw) = raw else {
        return Ok(None);
    };

    let dir = match raw.dir.as_deref() {
        Some(v) => validate_rel_path_inner("ui.dir", v, true)?,
        None => DEFAULT_UI_DIR.to_owned(),
    };

    let preset = match raw.preset.as_deref() {
        Some(v) => {
            let trimmed = v.trim();
            if VALID_PRESETS.contains(&trimmed) || trimmed.starts_with("nv1:") {
                trimmed.to_owned()
            } else {
                return Err(ManifestError::InvalidField {
                    field: "ui.preset",
                    reason: format!(
                        "invalid preset '{v}' (expected one of: {}, or an 'nv1:...' preset code)",
                        VALID_PRESETS.join(", ")
                    ),
                });
            }
        }
        None => DEFAULT_UI_PRESET.to_owned(),
    };

    let primitives = match raw.primitives.as_deref() {
        Some(v) => validate_non_empty_label("ui.primitives", v)?,
        None => DEFAULT_UI_PRIMITIVES.to_owned(),
    };

    let mut registries = BTreeMap::new();
    for (ns, raw_target) in raw.registries {
        let trimmed_ns = ns.trim();
        let valid_ns = trimmed_ns.starts_with('@')
            && trimmed_ns.len() >= 2
            && trimmed_ns[1..]
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if !valid_ns {
            return Err(ManifestError::InvalidField {
                field: "ui.registries",
                reason: format!(
                    "invalid registry namespace '{ns}' (expected '@<lowercase-alphanumeric-dash>')"
                ),
            });
        }
        let (raw_url, raw_headers) = match raw_target {
            RawRegistryTarget::Simple(url) => (url, BTreeMap::new()),
            RawRegistryTarget::Detailed(d) => (d.url, d.headers),
        };
        let trimmed_url = raw_url.trim();
        if trimmed_url.is_empty() {
            return Err(ManifestError::InvalidField {
                field: "ui.registries",
                reason: format!("registry '{ns}' target url must not be empty"),
            });
        }
        let mut headers = BTreeMap::new();
        for (k, v) in raw_headers {
            let key = k.trim();
            if key.is_empty() || key.contains(['\r', '\n', ':']) {
                return Err(ManifestError::InvalidField {
                    field: "ui.registries",
                    reason: format!("registry '{ns}' has invalid header name '{k}'"),
                });
            }
            let val = v.trim();
            if val.contains(['\r', '\n']) {
                return Err(ManifestError::InvalidField {
                    field: "ui.registries",
                    reason: format!("registry '{ns}' header '{k}' must not contain newlines"),
                });
            }
            headers.insert(key.to_owned(), val.to_owned());
        }
        registries.insert(
            trimmed_ns.to_owned(),
            RegistryTarget {
                url: trimmed_url.to_owned(),
                headers,
            },
        );
    }

    Ok(Some(UiSection {
        dir,
        preset,
        primitives,
        registries,
    }))
}
