//! Field validation and identifier formatting helpers for `nve.toml` manifests.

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

pub(crate) fn validate_single_filename(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if trimmed.starts_with('.')
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('?')
        || trimmed.contains('#')
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must be a single filename without leading '.', whitespace, or path separators".to_owned(),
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

pub(crate) fn validate_rel_asset_path(field: &'static str, value: &str) -> Result<String, ManifestError> {
    validate_rel_path_inner(field, value, false)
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
