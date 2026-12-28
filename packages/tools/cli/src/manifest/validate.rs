//! Field validation and identifier formatting helpers for `nativeview.toml` manifests.

use std::path::{Component, Path};

use super::ManifestError;

pub(crate) fn validate_non_empty_label(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ManifestError::InvalidField { field, reason: "must not be empty".to_owned() });
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must not contain ASCII control characters".to_owned(),
        });
    }
    Ok(trimmed.to_owned())
}

/// Validates an environment variable name (`[A-Za-z_][A-Za-z0-9_]*`) so raw secrets or private
/// endpoints can never be written directly into `nativeview.toml`.
pub(crate) fn validate_env_var_name(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    let mut bytes = trimmed.bytes();
    let Some(first) = bytes.next() else {
        return Err(ManifestError::InvalidField { field, reason: "must not be empty".to_owned() });
    };
    if !(first.is_ascii_alphabetic() || first == b'_')
        || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "must be an environment variable name matching [A-Za-z_][A-Za-z0-9_]* (never put secret values directly in nativeview.toml); got '{trimmed}'"
            ),
        });
    }
    Ok(trimmed)
}

pub(crate) fn opt_env(field: &'static str, v: Option<String>) -> Result<Option<String>, ManifestError> {
    v.as_deref().map(|s| validate_env_var_name(field, s)).transpose()
}

pub(crate) fn opt_label(
    field: &'static str,
    v: Option<String>,
) -> Result<Option<String>, ManifestError> {
    v.as_deref().map(|s| validate_non_empty_label(field, s)).transpose()
}

/// Validates an `http://` or `https://` URL without embedded whitespace.
pub(crate) fn validate_http_url(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    if (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid URL '{trimmed}' (expected http:// or https:// without whitespace)"
            ),
        });
    }
    Ok(trimmed)
}

pub(crate) fn validate_single_filename(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    let safe_chars = trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if !safe_chars || trimmed.starts_with('.') {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must contain only safe filename characters ([A-Za-z0-9._-]) without leading '.'".to_owned(),
        });
    }
    let mut comps = Path::new(&trimmed).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(trimmed),
        _ => Err(ManifestError::InvalidField {
            field,
            reason: "must be a single normal filename component".to_owned(),
        }),
    }
}

pub(crate) fn validate_apple_team_id(
    field: &'static str,
    value: &str,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if trimmed.len() != 10 || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid Apple Team ID '{value}' (expected 10 ASCII alphanumeric characters, e.g. 'A1B2C3D4E5')"
            ),
        });
    }
    Ok(trimmed.to_ascii_uppercase())
}

pub(crate) fn validate_apple_app_store_id(
    field: &'static str,
    value: &str,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid Apple App Store ID '{value}' (expected non-empty ASCII digits, e.g. '1234567890')"
            ),
        });
    }
    Ok(trimmed)
}

pub(crate) fn resolve_apple_export_compliance(
    uses_non_exempt: Option<bool>,
    raw_code: Option<&str>,
) -> Result<(bool, Option<String>), ManifestError> {
    let code = raw_code
        .map(|value| {
            let trimmed = validate_non_empty_label("apple.export_compliance_code", value)?;
            if trimmed.chars().any(char::is_whitespace) {
                return Err(ManifestError::InvalidField {
                    field: "apple.export_compliance_code",
                    reason: format!(
                        "invalid Apple export compliance code '{value}' (must not contain whitespace)"
                    ),
                });
            }
            Ok(trimmed)
        })
        .transpose()?;
    if code.is_some() && uses_non_exempt == Some(false) {
        return Err(ManifestError::InvalidField {
            field: "apple.export_compliance_code",
            reason: "cannot be set when `apple.uses_non_exempt_encryption = false` (ITSEncryptionExportComplianceCode only applies when ITSAppUsesNonExemptEncryption is true)".to_owned(),
        });
    }
    Ok((uses_non_exempt.unwrap_or(code.is_some()), code))
}

/// Validates a colon-separated SHA-256 certificate fingerprint (32 pairs of hex digits) and
/// returns its canonical uppercase form.
pub(crate) fn validate_sha256_cert_fingerprint(
    field: &'static str,
    value: &str,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    let parts: Vec<&str> = trimmed.split(':').collect();
    if parts.len() != 32
        || parts
            .iter()
            .any(|p| p.len() != 2 || !p.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid SHA-256 certificate fingerprint '{value}' (expected 32 colon-separated hex byte pairs, e.g. 'AA:BB:...:FF')"
            ),
        });
    }
    Ok(trimmed.to_ascii_uppercase())
}

pub(crate) fn validate_app_id(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    let valid_chars = trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    if !valid_chars
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.starts_with('-')
        || trimmed.ends_with('-')
        || trimmed.contains("..")
        || !trimmed.bytes().any(|b| b.is_ascii_alphanumeric())
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must contain only reverse-DNS-safe characters ([A-Za-z0-9.-]) without leading/trailing '.' or '-' or '..'".to_owned(),
        });
    }
    Ok(trimmed)
}

/// Validates an Apple Associated Domains entry (e.g. `applinks:example.com`,
/// `appclips:example.com`, `webcredentials:example.com`, `activitycontinuation:example.com`).
/// When `default_service` is provided and `value` has no `:` prefix, prepends `<default_service>:`.
pub(crate) fn validate_associated_domain(
    field: &'static str,
    value: &str,
    default_service: Option<&str>,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if trimmed.chars().any(char::is_whitespace) || trimmed.contains('/') {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid associated domain '{value}' (expected '<service>:<domain>' with no whitespace or '/')"
            ),
        });
    }
    let (service, domain) = match trimmed.split_once(':') {
        Some((s, d)) => (s, d),
        None => match default_service {
            Some(s) => (s, trimmed.as_str()),
            None => {
                return Err(ManifestError::InvalidField {
                    field,
                    reason: format!(
                        "invalid associated domain '{value}' (expected '<service>:<domain>', e.g. 'applinks:example.com')"
                    ),
                });
            }
        },
    };
    const VALID_SERVICES: &[&str] = &[
        "applinks",
        "appclips",
        "webcredentials",
        "activitycontinuation",
        "managedapp",
    ];
    if !VALID_SERVICES.contains(&service) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "unsupported associated domain service '{service}' in '{value}' (expected one of: applinks, appclips, webcredentials, activitycontinuation)"
            ),
        });
    }
    let host_part = domain.split('?').next().unwrap_or("");
    if host_part.is_empty() || !host_part.contains('.') {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!("invalid associated domain host in '{value}'"),
        });
    }
    Ok(format!("{service}:{domain}"))
}

pub(crate) fn validate_rel_asset_path(field: &'static str, value: &str) -> Result<String, ManifestError> {
    validate_rel_path_inner(field, value, false)
}

/// Validates a strict `#RRGGBB` 6-hex-digit color string and returns canonical uppercase `#RRGGBB`.
pub(crate) fn validate_hex_rgb(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = value.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!("invalid hex color '{value}' (expected strict #RRGGBB 6-hex-digit format)"),
        });
    }
    Ok(trimmed.to_ascii_uppercase())
}

/// Validates a relative app icon or splash image path (safe relative path with `.svg` or `.png` extension).
pub(crate) fn validate_artwork_path(
    field: &'static str,
    value: &str,
) -> Result<String, ManifestError> {
    let clean = validate_rel_asset_path(field, value)?;
    let is_supported = Path::new(&clean)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("png"));
    if is_supported {
        Ok(clean)
    } else {
        Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "unsupported artwork '{value}' (expected a relative .svg or .png file path)"
            ),
        })
    }
}

pub(crate) fn validate_rel_path_inner(
    field: &'static str,
    value: &str,
    allow_dot_dir: bool,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if trimmed.contains('\\') || trimmed.contains(':') || trimmed.contains('?') || trimmed.contains('#') {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must be a clean relative path without '\\', ':', '?', or '#'".to_owned(),
        });
    }
    if allow_dot_dir && trimmed == "." {
        return Ok(trimmed);
    }
    let mut count = 0usize;
    for comp in Path::new(&trimmed).components() {
        match comp {
            Component::Normal(_) => count += 1,
            _ => {
                return Err(ManifestError::InvalidField {
                    field,
                    reason: "must contain only normal relative path segments (no leading '/', '.', or '..')".to_owned(),
                });
            }
        }
    }
    if count == 0 {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must not be empty".to_owned(),
        });
    }
    Ok(trimmed)
}

pub(crate) fn validate_shell_choice(
    field: &'static str,
    raw: Option<String>,
    allowed: &[&str],
) -> Result<Option<String>, ManifestError> {
    let Some(val) = raw else { return Ok(None) };
    let trimmed = val.trim();
    if let Some(&canonical) = allowed.iter().find(|&&cand| cand.eq_ignore_ascii_case(trimmed)) {
        Ok(Some(canonical.to_owned()))
    } else {
        Err(ManifestError::InvalidField {
            field,
            reason: format!("invalid shell '{val}' (expected one of: {})", allowed.join(", ")),
        })
    }
}

pub(crate) fn to_pascal_case(raw: &str) -> String {
    let mut out = String::new();
    for word in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

/// Returns `true` if `seg` is a Java or Kotlin hard keyword forbidden as a package segment.
pub(crate) fn is_java_or_kotlin_keyword(seg: &str) -> bool {
    matches!(
        seg,
        "abstract" | "as" | "assert" | "boolean" | "break" | "byte" | "case" | "catch" | "char"
            | "class" | "const" | "continue" | "default" | "do" | "double" | "else" | "enum"
            | "extends" | "false" | "final" | "finally" | "float" | "for" | "fun" | "goto" | "if"
            | "implements" | "import" | "in" | "instanceof" | "int" | "interface" | "is" | "long"
            | "native" | "new" | "null" | "object" | "package" | "private" | "protected"
            | "public" | "return" | "short" | "static" | "strictfp" | "super" | "switch"
            | "synchronized" | "this" | "throw" | "throws" | "transient" | "true" | "try"
            | "typealias" | "typeof" | "val" | "var" | "void" | "volatile" | "when" | "while"
    )
}

/// Validates an explicit Android `applicationId` / Java & Kotlin package identifier:
/// replaces `-` with `_`, requires `>= 2` dot-separated segments, each starting with `[A-Za-z]`,
/// containing only `[A-Za-z0-9_]`, and avoiding Java/Kotlin hard keywords.
pub(crate) fn validate_android_package_id(raw: &str) -> Result<String, ManifestError> {
    let normalized = raw.trim().replace('-', "_");
    let segments: Vec<&str> = normalized.split('.').collect();
    if segments.len() < 2 {
        return Err(ManifestError::InvalidField {
            field: "app.id",
            reason: format!(
                "Android package id '{raw}' must have at least two dot-separated segments (e.g. 'io.github.nativeview.myapp')"
            ),
        });
    }
    for seg in &segments {
        let first = seg.as_bytes().first().copied();
        if !first.is_some_and(|b| b.is_ascii_alphabetic())
            || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(ManifestError::InvalidField {
                field: "app.id",
                reason: format!(
                    "Android package id '{raw}' has invalid segment '{seg}' (each segment must start with [A-Za-z] and contain only [A-Za-z0-9_])"
                ),
            });
        }
        if is_java_or_kotlin_keyword(seg) {
            return Err(ManifestError::InvalidField {
                field: "app.id",
                reason: format!(
                    "Android package id '{raw}' contains reserved Java/Kotlin keyword segment '{seg}'"
                ),
            });
        }
    }
    Ok(normalized)
}

/// Validates an RFC 3986 URL scheme (`[A-Za-z][A-Za-z0-9+.-]*`) and returns lowercase canonical form.
pub(crate) fn validate_url_scheme(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    let mut bytes = trimmed.bytes();
    let first = bytes.next().unwrap_or_default();
    if !first.is_ascii_alphabetic()
        || !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid URL scheme '{raw}' (expected RFC 3986 scheme like 'nv' matching [A-Za-z][A-Za-z0-9+.-]*)"
            ),
        });
    }
    Ok(trimmed.chars().map(|c| c.to_ascii_lowercase()).collect())
}

/// Merges `[app].url_schemes` and platform-specific schemes, preserving order and deduplicating
/// case-insensitively.
pub(crate) fn merge_url_schemes(base: &[String], extra: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(base.len() + extra.len());
    for s in base.iter().chain(extra.iter()) {
        if !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(s)) {
            out.push(s.clone());
        }
    }
    out
}

/// Validates an optional Cargo profile name (non-empty `[A-Za-z0-9_-]`, cannot be `"dev"` or `"test"`).
pub(crate) fn validate_cargo_profile(
    field: &'static str,
    value: &str,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid Cargo profile '{value}' (expected non-empty ASCII [A-Za-z0-9_-])"
            ),
        });
    }
    if matches!(trimmed.as_str(), "dev" | "test") {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "Cargo profile '{trimmed}' is not allowed for release App Clip builds (cannot be \"dev\" or \"test\")"
            ),
        });
    }
    Ok(trimmed)
}

/// Validates a host CMake module name (non-empty ASCII `[A-Za-z0-9_-]`).
pub(crate) fn validate_host_module_name(
    field: &'static str,
    value: &str,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid host module name '{value}' (expected non-empty ASCII [A-Za-z0-9_-])"
            ),
        });
    }
    Ok(trimmed)
}

/// Validates an Android ABI token (`arm64-v8a`, `x86_64`, `armeabi-v7a`, `x86`).
pub(crate) fn validate_android_abi(field: &'static str, raw: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, raw)?;
    const KNOWN_ABIS: &[&str] = &["arm64-v8a", "x86_64", "armeabi-v7a", "x86"];
    if let Some(&canonical) = KNOWN_ABIS.iter().find(|&&a| a.eq_ignore_ascii_case(&trimmed)) {
        Ok(canonical.to_owned())
    } else {
        Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "unsupported Android ABI '{raw}' (expected one of: {})",
                KNOWN_ABIS.join(", ")
            ),
        })
    }
}

/// Sanitizes an auto-derived fallback package id (from `lib_name`) into a valid Android/Kotlin package id.
pub(crate) fn sanitize_android_package_id(raw: &str) -> String {
    let mut clean: Vec<String> = Vec::new();
    for raw_seg in raw.split('.') {
        let seg: String = raw_seg
            .chars()
            .filter_map(|c| {
                if c.is_ascii_alphanumeric() {
                    Some(c.to_ascii_lowercase())
                } else if c == '_' || c == '-' {
                    Some('_')
                } else {
                    None
                }
            })
            .collect();
        if seg.is_empty() {
            continue;
        }
        let mut s = if seg.as_bytes()[0].is_ascii_alphabetic() {
            seg
        } else {
            format!("a_{seg}")
        };
        if is_java_or_kotlin_keyword(&s) {
            s.push_str("_app");
        }
        clean.push(s);
    }
    match clean.len() {
        0 => "io.github.nativeview.app".to_owned(),
        1 => format!("io.github.nativeview.{}", clean[0]),
        _ => clean.join("."),
    }
}
