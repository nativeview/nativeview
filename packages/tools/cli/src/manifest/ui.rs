//! Declarative `[ui]` and `[ui.registries]` sections of `nativeview.toml`
//! (`#[serde(deny_unknown_fields)]`) for `nv add` copy-in components, blocks, and external
//! registries.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{validate_non_empty_label, validate_rel_path_inner, ManifestError};

/// Default target directory where `nv add` writes copy-in components.
pub const DEFAULT_UI_DIR: &str = "src/ui";
/// Default design-system preset name for `nv add`.
pub const DEFAULT_UI_PRESET: &str = "precision";
/// Default headless primitives crate path imported by generated components.
pub const DEFAULT_UI_PRIMITIVES: &str = "nativeview_primitives";

const VALID_PRESETS: &[&str] = &["precision", "shadcn", "editorial", "soft", "high-contrast"];
const VALID_MODES: &[&str] = &["light", "dark", "system"];
const VALID_DENSITIES: &[&str] = &["compact", "comfortable", "spacious"];
const VALID_PRESENTATIONS: &[&str] = &["custom", "adaptive", "native-popup", "native"];

fn parse_ascii_u8(raw: &str) -> Option<u8> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u8>().ok()
}

fn parse_ascii_u16(raw: &str) -> Option<u16> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u16>().ok()
}

/// Validates a portable `nv1:<preset>:<mode>:<density>:r<radius>[:a<h>_<c>_<l>][:p<pres>]` code.
pub fn validate_nv1_preset_code(raw: &str) -> Result<(), String> {
    let mut parts = raw.trim().split(':');
    if parts.next() != Some("nv1") {
        return Err(format!("unsupported preset code version in '{raw}' (expected 'nv1:')"));
    }
    let (Some(preset), Some(mode), Some(density), Some(radius)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(format!(
            "invalid preset code '{raw}': expected 'nv1:<preset>:<mode>:<density>:r<0..=32>'"
        ));
    };
    if !VALID_PRESETS.contains(&preset) {
        return Err(format!(
            "invalid preset id '{preset}' in '{raw}' (expected one of: {})",
            VALID_PRESETS.join(", ")
        ));
    }
    if !VALID_MODES.contains(&mode) {
        return Err(format!(
            "invalid mode '{mode}' in '{raw}' (expected one of: {})",
            VALID_MODES.join(", ")
        ));
    }
    if !VALID_DENSITIES.contains(&density) {
        return Err(format!(
            "invalid density '{density}' in '{raw}' (expected one of: {})",
            VALID_DENSITIES.join(", ")
        ));
    }
    let valid_radius = radius
        .strip_prefix('r')
        .and_then(parse_ascii_u8)
        .is_some_and(|r| r <= 32);
    if !valid_radius {
        return Err(format!(
            "invalid radius segment '{radius}' in '{raw}' (expected 'r<0..=32>')"
        ));
    }

    let mut seen_accent = false;
    let mut seen_presentation = false;
    for part in parts {
        if let Some(rest) = part.strip_prefix('a') {
            if seen_accent {
                return Err(format!("duplicate accent segment '{part}' in '{raw}'"));
            }
            let mut nums = rest.split('_');
            let (Some(h_s), Some(c_s), Some(l_s), None) =
                (nums.next(), nums.next(), nums.next(), nums.next())
            else {
                return Err(format!(
                    "invalid accent segment '{part}' in '{raw}' (expected 'a<hue>_<chroma>_<lightness>')"
                ));
            };
            if parse_ascii_u16(h_s).is_none_or(|v| v > 360) {
                return Err(format!(
                    "invalid accent hue '{h_s}' in '{raw}' (expected 0..=360)"
                ));
            }
            if parse_ascii_u16(c_s).is_none_or(|v| v > 400) {
                return Err(format!(
                    "invalid accent chroma '{c_s}' in '{raw}' (expected 0..=400)"
                ));
            }
            if parse_ascii_u16(l_s).is_none_or(|v| v > 100) {
                return Err(format!(
                    "invalid accent lightness '{l_s}' in '{raw}' (expected 0..=100)"
                ));
            }
            seen_accent = true;
        } else if let Some(rest) = part.strip_prefix('p') {
            if seen_presentation {
                return Err(format!("duplicate presentation segment '{part}' in '{raw}'"));
            }
            if !VALID_PRESENTATIONS.contains(&rest) {
                return Err(format!(
                    "invalid presentation segment '{part}' in '{raw}' (expected one of: {})",
                    VALID_PRESENTATIONS.join(", ")
                ));
            }
            seen_presentation = true;
        } else {
            return Err(format!(
                "unknown preset extension segment '{part}' in '{raw}'"
            ));
        }
    }
    Ok(())
}

fn validate_rust_path(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    let path_body = trimmed.strip_prefix("::").unwrap_or(&trimmed);
    if path_body.is_empty() {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!("invalid Rust path '{raw}'"),
        });
    }
    for seg in path_body.split("::") {
        let mut bytes = seg.bytes();
        let valid_first = bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
        let valid_rest = bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid_first || !valid_rest {
            return Err(ManifestError::InvalidField {
                field,
                reason: format!("invalid Rust path segment '{seg}' in '{raw}'"),
            });
        }
    }
    Ok(trimmed)
}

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

/// Category of a library item tracked under `[ui.copied.<key>]` in `nativeview.toml`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CopiedItemKind {
    /// Copy-in UI component (`src/ui/<name>.rs`).
    #[default]
    Component = 0,
    /// Standalone Level-2 `recipe! ... for ...` override (`src/ui/recipes/<slot>.rs`).
    Recipe = 1,
    /// Multi-component starter block (`src/ui/blocks/<name>.rs`).
    Block = 2,
    /// Reactive hook (`src/ui/hooks/<name>.rs`).
    Hook = 3,
    /// Design token / OKLCH theme pack (`src/ui/themes/<name>.rs`).
    Theme = 4,
    /// Motion or visual effect (`src/ui/effects/<name>.rs`).
    Effect = 5,
    /// Shared utility module.
    Lib = 6,
}

impl CopiedItemKind {
    const LABELS: [(Self, &'static str); 7] = [
        (Self::Component, "component"),
        (Self::Recipe, "recipe"),
        (Self::Block, "block"),
        (Self::Hook, "hook"),
        (Self::Theme, "theme"),
        (Self::Effect, "effect"),
        (Self::Lib, "lib"),
    ];

    /// Canonical lowercase label stored in `nativeview.toml` and CLI listings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        Self::LABELS[self as usize].1
    }

    /// Parses a manifest `kind` label.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        Self::LABELS
            .iter()
            .find_map(|&(kind, label)| (label == trimmed).then_some(kind))
    }

    /// Parses a catalog kind label, defaulting to [`Self::Component`] on unknown labels.
    #[must_use]
    pub fn from_label(label: &str) -> Self {
        Self::parse(label).unwrap_or(Self::Component)
    }
}

/// Origin metadata for one copied component, recipe, or block under `[ui.copied.<key>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedItemOrigin {
    /// Source crate or registry namespace (e.g. `"nativeview-ui"`, `"nativeview-blocks"`, `"@acme"`).
    pub crate_name: String,
    /// Library or registry version at the time of copy / last clean update.
    pub version: String,
    /// Canonical item name (e.g. `"button"`, `"ButtonRecipe"`, `"auth-card"`).
    pub item: String,
    /// Category of the copied item.
    pub kind: CopiedItemKind,
    /// 16-char lowercase hex `xxh64` hash of the copied base snapshot.
    pub base_hash: String,
    /// Project-relative paths of files owned by this copied item (e.g. `["src/ui/button.rs"]`).
    pub files: Vec<String>,
    /// Optional per-file `xxh64` hashes for multi-file items (maps project-relative path -> hex hash).
    pub file_hashes: BTreeMap<String, String>,
    /// Original third-party registry spec when installed from a non-built-in source (e.g.
    /// `"@acme/button"`, `"./registry/item.json"`, or `"https://.../item.json"`). `None` for
    /// built-in `nativeview-ui` / `nativeview-blocks` items.
    pub source: Option<String>,
    /// UI crate import prefix used when rendering the copied item (e.g. `"nativeview::ui"` for
    /// umbrella-crate apps; `None` defaults to `"nativeview_ui"`).
    pub ui_crate: Option<String>,
}

impl CopiedItemOrigin {
    /// Returns the base snapshot hash for project-relative file `rel_path`.
    #[must_use]
    pub fn hash_for_file(&self, rel_path: &str) -> Option<&str> {
        if let Some(h) = self.file_hashes.get(rel_path) {
            return Some(h.as_str());
        }
        if self.files.len() == 1 && self.files[0] == rel_path {
            return Some(self.base_hash.as_str());
        }
        None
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
    /// Origin metadata for library items copied into this app (`[ui.copied.<key>]`).
    pub copied: BTreeMap<String, CopiedItemOrigin>,
}

impl Default for UiSection {
    fn default() -> Self {
        Self {
            dir: DEFAULT_UI_DIR.to_owned(),
            preset: DEFAULT_UI_PRESET.to_owned(),
            primitives: DEFAULT_UI_PRIMITIVES.to_owned(),
            registries: BTreeMap::new(),
            copied: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCopiedItemOrigin {
    #[serde(rename = "crate")]
    crate_name: String,
    version: String,
    item: String,
    kind: String,
    base_hash: String,
    files: Vec<String>,
    #[serde(default)]
    file_hashes: BTreeMap<String, String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    ui_crate: Option<String>,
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
    #[serde(default)]
    copied: BTreeMap<String, RawCopiedItemOrigin>,
}

fn validate_xxh64_hex(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = raw.trim();
    if trimmed.len() != 16 || !trimmed.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!("expected 16 lowercase hex chars for base hash, got '{raw}'"),
        });
    }
    Ok(trimmed.to_owned())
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
            } else if trimmed.starts_with("nv1:") {
                validate_nv1_preset_code(trimmed).map_err(|reason| ManifestError::InvalidField {
                    field: "ui.preset",
                    reason,
                })?;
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
        Some(v) => validate_rust_path("ui.primitives", v)?,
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

    let mut copied = BTreeMap::new();
    for (key, raw_origin) in raw.copied {
        let trimmed_key = validate_non_empty_label("ui.copied", &key)?;
        let crate_name = validate_non_empty_label("ui.copied.crate", &raw_origin.crate_name)?;
        let version = validate_non_empty_label("ui.copied.version", &raw_origin.version)?;
        let item = validate_non_empty_label("ui.copied.item", &raw_origin.item)?;
        let kind = CopiedItemKind::parse(&raw_origin.kind).ok_or_else(|| {
            ManifestError::InvalidField {
                field: "ui.copied.kind",
                reason: format!(
                    "invalid copied item kind '{}' (expected component, recipe, block, hook, theme, effect, or lib)",
                    raw_origin.kind
                ),
            }
        })?;
        let base_hash = validate_xxh64_hex("ui.copied.base_hash", &raw_origin.base_hash)?;
        if raw_origin.files.is_empty() {
            return Err(ManifestError::InvalidField {
                field: "ui.copied.files",
                reason: format!("copied entry '{trimmed_key}' must list at least one file"),
            });
        }
        let mut files = Vec::with_capacity(raw_origin.files.len());
        for f in &raw_origin.files {
            files.push(validate_rel_path_inner("ui.copied.files", f, false)?);
        }
        let mut file_hashes = BTreeMap::new();
        for (f, h) in &raw_origin.file_hashes {
            let rel = validate_rel_path_inner("ui.copied.file_hashes", f, false)?;
            let hex = validate_xxh64_hex("ui.copied.file_hashes", h)?;
            file_hashes.insert(rel, hex);
        }
        let source = match raw_origin.source.as_deref() {
            Some(s) => Some(validate_non_empty_label("ui.copied.source", s)?),
            None => None,
        };
        let ui_crate = match raw_origin.ui_crate.as_deref() {
            Some(u) => Some(validate_rust_path("ui.copied.ui_crate", u)?),
            None => None,
        };
        copied.insert(
            trimmed_key,
            CopiedItemOrigin {
                crate_name,
                version,
                item,
                kind,
                base_hash,
                files,
                file_hashes,
                source,
                ui_crate,
            },
        );
    }

    Ok(Some(UiSection {
        dir,
        preset,
        primitives,
        registries,
        copied,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::NvManifest;

    #[test]
    fn nv1_preset_code_accepts_valid_codes_and_boundaries() {
        for valid in [
            "nv1:precision:system:comfortable:r8",
            "nv1:shadcn:dark:compact:r0",
            "nv1:editorial:light:spacious:r32",
            "nv1:soft:dark:comfortable:r12:a250_180_53",
            "nv1:high-contrast:light:compact:r32:a360_400_100:pnative-popup",
            "nv1:shadcn:dark:compact:r8:padaptive:a0_0_0",
            "nv1:precision:system:comfortable:r6:pcustom",
            "nv1:precision:system:comfortable:r6:pnative",
        ] {
            assert!(
                validate_nv1_preset_code(valid).is_ok(),
                "expected valid nv1 preset code '{valid}', got: {:?}",
                validate_nv1_preset_code(valid)
            );
            let toml = format!("[ui]\npreset = \"{valid}\"\n");
            let parsed = NvManifest::parse_toml(&toml).expect("valid preset parses");
            assert_eq!(parsed.ui.expect("ui").preset, valid);
        }
    }

    #[test]
    fn nv1_preset_code_rejects_malformed_and_out_of_bounds_codes() {
        for bad in [
            "nv1:garbage",
            "nv1:",
            "nv1:shadcn:dark:compact",
            "nv1:unknown:dark:compact:r8",
            "nv1:shadcn:sepia:compact:r8",
            "nv1:shadcn:dark:dense:r8",
            "nv1:shadcn:dark:compact:r33",
            "nv1:shadcn:dark:compact:r-1",
            "nv1:shadcn:dark:compact:r+8",
            "nv1:shadcn:dark:compact:8",
            "nv1:shadcn:dark:compact:r8:a361_180_53",
            "nv1:shadcn:dark:compact:r8:a250_401_53",
            "nv1:shadcn:dark:compact:r8:a250_180_101",
            "nv1:shadcn:dark:compact:r8:a250_180",
            "nv1:shadcn:dark:compact:r8:a250_180_53_1",
            "nv1:shadcn:dark:compact:r8:a250_180_53:a200_150_50",
            "nv1:shadcn:dark:compact:r8:pinvalid",
            "nv1:shadcn:dark:compact:r8:padaptive:pnative",
            "nv1:shadcn:dark:compact:r8:pcustom:pcustom",
            "nv1:shadcn:dark:compact:r8:xfoo",
        ] {
            assert!(
                validate_nv1_preset_code(bad).is_err(),
                "expected '{bad}' to be rejected"
            );
            let toml = format!("[ui]\npreset = \"{bad}\"\n");
            assert!(
                NvManifest::parse_toml(&toml).is_err(),
                "expected manifest with preset '{bad}' to fail"
            );
        }
    }

    #[test]
    fn ui_primitives_validates_rust_path() {
        let ok = NvManifest::parse_toml("[ui]\nprimitives = \"acme_ui::primitives\"\n")
            .expect("valid path");
        assert_eq!(ok.ui.expect("ui").primitives, "acme_ui::primitives");

        for bad in ["", "123bad", "foo bar", "foo::", "foo/bar"] {
            let toml = format!("[ui]\nprimitives = \"{bad}\"\n");
            assert!(
                NvManifest::parse_toml(&toml).is_err(),
                "expected invalid ui.primitives '{bad}' to fail"
            );
        }
    }
}
