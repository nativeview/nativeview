//! Declarative `[export]` section of `nativeview.toml` (`#[serde(deny_unknown_fields)]`) for turnkey
//! embeddable component packaging (`nv build --target web-pkg | rn-pkg | nitro-ui-pkg`).

use serde::Deserialize;

use super::{
    is_java_or_kotlin_keyword, to_pascal_case, validate_non_empty_label, validate_rel_asset_path,
    ManifestAppInfo, ManifestError, NvManifest,
};

/// Default relative path to a crate's hybrid view specification file (`"src/spec.rs"`).
pub const DEFAULT_EXPORT_SPEC_PATH: &str = "src/spec.rs";

/// Validated `[export]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSection {
    /// Path (relative to the crate directory) to the Rust file carrying `#[nativeview_hybrid_spec]` +
    /// `#[nv_hybrid_view]` (default: `"src/spec.rs"`).
    pub spec: String,
    /// Optional npm package name (defaults to sanitized lowercase kebab of the Cargo package name).
    pub package_name: Option<String>,
    /// Optional package version override (defaults to `Cargo.toml` `package.version`).
    pub version: Option<String>,
    /// Optional Android Java/Kotlin package override (defaults to `HybridFileSpec::android_package()`).
    pub android_package: Option<String>,
    /// Optional Swift / CocoaPods module name (defaults to `Nv<PrimaryView>` / PascalCase crate).
    pub ios_module_name: Option<String>,
}

impl Default for ExportSection {
    fn default() -> Self {
        Self {
            spec: DEFAULT_EXPORT_SPEC_PATH.to_owned(),
            package_name: None,
            version: None,
            android_package: None,
            ios_module_name: None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawExportSection {
    spec: Option<String>,
    package_name: Option<String>,
    version: Option<String>,
    android_package: Option<String>,
    ios_module_name: Option<String>,
}

fn is_valid_npm_segment(seg: &str) -> bool {
    !seg.is_empty()
        && !seg.starts_with('.')
        && !seg.starts_with('_')
        && !seg.contains("..")
        && seg
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
}

fn validate_npm_package_name(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if trimmed.len() > 214 || trimmed.chars().any(char::is_whitespace) {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must be a valid npm package name (no whitespace, max 214 chars)".to_owned(),
        });
    }
    let valid = if let Some(rest) = trimmed.strip_prefix('@') {
        match rest.split_once('/') {
            Some((scope, name)) if !name.contains('/') => {
                is_valid_npm_segment(scope) && is_valid_npm_segment(name)
            }
            _ => false,
        }
    } else {
        !trimmed.contains('/') && is_valid_npm_segment(&trimmed)
    };
    if !valid {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid npm package name '{trimmed}' (expected lowercase `name` or `@scope/name`)"
            ),
        });
    }
    Ok(trimmed)
}

fn validate_semver_version(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if trimmed.chars().any(char::is_whitespace) || trimmed.contains(['"', '\'', '\\']) {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must be a clean semver version string without whitespace or quotes".to_owned(),
        });
    }
    let core = trimmed.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!("invalid semver version '{trimmed}' (expected MAJOR.MINOR.PATCH)"),
        });
    }
    Ok(trimmed)
}

fn is_java_ident(seg: &str) -> bool {
    let mut bytes = seg.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn validate_android_package(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    let segments: Vec<&str> = trimmed.split('.').collect();
    if segments.is_empty() || !segments.iter().all(|s| is_java_ident(s)) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid Android package '{trimmed}' (expected dot-separated Java identifiers like `io.github.nativeview.demo`)"
            ),
        });
    }
    if let Some(kw) = segments.iter().find(|s| is_java_or_kotlin_keyword(s)) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid Android package '{trimmed}': segment '{kw}' is a reserved Java/Kotlin keyword"
            ),
        });
    }
    Ok(trimmed)
}

fn validate_ios_module_name(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if !is_java_ident(&trimmed) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid iOS module name '{trimmed}' (expected Swift/CocoaPods identifier `[A-Za-z_][A-Za-z0-9_]*`)"
            ),
        });
    }
    Ok(trimmed)
}

pub(super) fn parse_export_section(
    raw: Option<RawExportSection>,
) -> Result<Option<ExportSection>, ManifestError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let spec = match raw.spec.as_deref() {
        Some(v) => validate_rel_asset_path("export.spec", v)?,
        None => DEFAULT_EXPORT_SPEC_PATH.to_owned(),
    };
    let package_name = raw
        .package_name
        .as_deref()
        .map(|v| validate_npm_package_name("export.package_name", v))
        .transpose()?;
    let version = raw
        .version
        .as_deref()
        .map(|v| validate_semver_version("export.version", v))
        .transpose()?;
    let android_package = raw
        .android_package
        .as_deref()
        .map(|v| validate_android_package("export.android_package", v))
        .transpose()?;
    let ios_module_name = raw
        .ios_module_name
        .as_deref()
        .map(|v| validate_ios_module_name("export.ios_module_name", v))
        .transpose()?;
    Ok(Some(ExportSection {
        spec,
        package_name,
        version,
        android_package,
        ios_module_name,
    }))
}

fn sanitize_default_npm_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "nv-component".to_owned() } else { out }
}

impl NvManifest {
    /// Relative path to the `#[nativeview_hybrid_spec]` file for export packaging (default `"src/spec.rs"`).
    #[must_use]
    pub fn resolved_export_spec(&self) -> &str {
        self.export
            .as_ref()
            .map(|e| e.spec.as_str())
            .unwrap_or(DEFAULT_EXPORT_SPEC_PATH)
    }

    /// Resolved npm package name (defaults to sanitized Cargo `package.name`).
    #[must_use]
    pub fn resolved_export_package_name(&self, info: &ManifestAppInfo) -> String {
        self.export
            .as_ref()
            .and_then(|e| e.package_name.clone())
            .unwrap_or_else(|| sanitize_default_npm_name(&info.package_name))
    }

    /// Resolved package version (defaults to Cargo `package.version`).
    #[must_use]
    pub fn resolved_export_version(&self, info: &ManifestAppInfo) -> String {
        self.export
            .as_ref()
            .and_then(|e| e.version.clone())
            .unwrap_or_else(|| info.package_version.clone())
    }

    /// Resolved Android Java/Kotlin package name (defaults to `spec_android_package`).
    #[must_use]
    pub fn resolved_export_android_package(&self, spec_android_package: &str) -> String {
        self.export
            .as_ref()
            .and_then(|e| e.android_package.clone())
            .unwrap_or_else(|| spec_android_package.to_owned())
    }

    /// Resolved Swift / CocoaPods module name (defaults to PascalCase of `primary_view` or `info.lib_name`).
    #[must_use]
    pub fn resolved_export_ios_module_name(
        &self,
        primary_view: Option<&str>,
        info: &ManifestAppInfo,
    ) -> String {
        if let Some(explicit) = self.export.as_ref().and_then(|e| e.ios_module_name.as_ref()) {
            return explicit.clone();
        }
        let stem = primary_view.unwrap_or(&info.lib_name);
        let pascal = to_pascal_case(stem);
        if pascal.is_empty() {
            "NvComponent".to_owned()
        } else if pascal.starts_with("Nv") {
            pascal
        } else {
            format!("Nv{pascal}")
        }
    }
}
