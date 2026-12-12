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

/// Validated `[ui]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSection {
    /// Relative directory where `nv add` writes generated components (default `"src/ui"`).
    pub dir: String,
    /// Design-system preset id (`"precision"`, `"shadcn"`, `"editorial"`, `"soft"`, `"high-contrast"`).
    pub preset: String,
    /// Rust path for headless primitives (default `"nativeview_primitives"`).
    pub primitives: String,
    /// Named external registries (`"@namespace" => "https://.../{name}.json"` or local dir path).
    pub registries: BTreeMap<String, String>,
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

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawUiSection {
    dir: Option<String>,
    preset: Option<String>,
    primitives: Option<String>,
    #[serde(default)]
    registries: BTreeMap<String, String>,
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
            if VALID_PRESETS.contains(&trimmed) {
                trimmed.to_owned()
            } else {
                return Err(ManifestError::InvalidField {
                    field: "ui.preset",
                    reason: format!(
                        "invalid preset '{v}' (expected one of: {})",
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
    for (ns, target) in raw.registries {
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
        let trimmed_target = target.trim();
        if trimmed_target.is_empty() {
            return Err(ManifestError::InvalidField {
                field: "ui.registries",
                reason: format!("registry '{ns}' target must not be empty"),
            });
        }
        registries.insert(trimmed_ns.to_owned(), trimmed_target.to_owned());
    }

    Ok(Some(UiSection {
        dir,
        preset,
        primitives,
        registries,
    }))
}
