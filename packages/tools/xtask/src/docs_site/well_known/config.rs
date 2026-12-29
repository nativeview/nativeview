//! Input parsing, credential normalization, file containment, and I/O helpers for `well-known`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use ring::signature::Ed25519KeyPair;
use serde::Serialize;

pub(crate) const PLACEHOLDER_APPLE_TEAM_ID: &str = "TEAMID0000";
pub(crate) const PLACEHOLDER_ANDROID_SHA256: &str =
    "00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00";

/// One `--route <prefix>=<staging_dir>[:<public_stem>]` input specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RouteStagingInput {
    pub prefix: String,
    pub staging_dir: PathBuf,
    pub public_stem: Option<String>,
}

/// Parses `<prefix>=<staging_dir>[:<public_stem>]`.
pub(crate) fn parse_route_arg(raw: &str) -> Result<RouteStagingInput, String> {
    let (prefix_raw, rhs) = raw.split_once('=').ok_or_else(|| {
        format!("invalid --route `{raw}`: expected `<prefix>=<staging_dir>[:<public_stem>]`")
    })?;
    let prefix = normalize_route_prefix(prefix_raw)?;
    let rhs = rhs.trim();
    if rhs.is_empty() {
        return Err(format!("invalid --route `{raw}`: missing staging directory"));
    }
    // Split optional `:<public_stem>` from the right while tolerating Windows drive prefixes (`C:\...`).
    let (dir_part, stem_opt) = match rhs.rsplit_once(':') {
        Some((dir, _)) if dir.len() == 1 && dir.as_bytes()[0].is_ascii_alphabetic() => (rhs, None),
        Some((dir, stem)) if !dir.is_empty() => {
            let dir_tail = if dir.len() >= 2
                && dir.as_bytes()[0].is_ascii_alphabetic()
                && dir.as_bytes()[1] == b':'
            {
                &dir[2..]
            } else {
                dir
            };
            if dir_tail.contains(':') {
                return Err(format!("invalid --route `{raw}`: unexpected `:` in staging path/stem"));
            }
            (dir, Some(stem.trim().to_owned()))
        }
        Some(_) => return Err(format!("invalid --route `{raw}`: missing staging directory before `:`")),
        None => (rhs, None),
    };
    if let Some(ref stem) = stem_opt {
        validate_public_stem(stem)?;
    }
    Ok(RouteStagingInput {
        prefix,
        staging_dir: PathBuf::from(dir_part),
        public_stem: stem_opt,
    })
}

pub(super) fn normalize_apple_team_id(raw: Option<&str>) -> Result<String, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(PLACEHOLDER_APPLE_TEAM_ID.to_owned());
    };
    if trimmed.len() != 10 || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(format!(
            "invalid APPLE_TEAM_ID `{trimmed}`: expected 10 ASCII alphanumeric characters"
        ));
    }
    Ok(trimmed.to_ascii_uppercase())
}

pub(super) fn normalize_android_fingerprints(raw: Option<&str>) -> Result<Vec<String>, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(vec![PLACEHOLDER_ANDROID_SHA256.to_owned()]);
    };
    let mut out = Vec::new();
    for entry in trimmed.split([',', ';', '\n']) {
        let fp = entry.trim();
        if fp.is_empty() {
            continue;
        }
        let parts: Vec<&str> = fp.split(':').collect();
        let valid = parts.len() == 32
            && parts
                .iter()
                .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()));
        if !valid {
            return Err(format!(
                "invalid ANDROID_APP_LINK_SHA256 entry `{fp}`: expected 32 colon-separated hex byte pairs"
            ));
        }
        out.push(fp.to_ascii_uppercase());
    }
    if out.is_empty() {
        return Ok(vec![PLACEHOLDER_ANDROID_SHA256.to_owned()]);
    }
    Ok(out)
}

pub(super) fn parse_optional_ed25519_keypair(
    raw: Option<&str>,
) -> Result<Option<Ed25519KeyPair>, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let is_pem = trimmed.contains("-----BEGIN ");
    let compact = strip_pem_and_whitespace(trimmed);
    if compact.is_empty() {
        return Err("COMPANION_MANIFEST_ED25519_KEY contains no key data".to_owned());
    }
    // Support 64-char hex raw 32-byte seed when not PEM-wrapped.
    if !is_pem && compact.len() == 64 && compact.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut seed = [0u8; 32];
        for (i, slot) in seed.iter_mut().enumerate() {
            *slot = u8::from_str_radix(&compact[i * 2..i * 2 + 2], 16)
                .map_err(|_| "invalid hex Ed25519 signing seed".to_owned())?;
        }
        let kp = Ed25519KeyPair::from_seed_unchecked(&seed)
            .map_err(|_| "failed to construct Ed25519 keypair from 32-byte hex seed".to_owned())?;
        return Ok(Some(kp));
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .map_err(|e| format!("invalid base64 COMPANION_MANIFEST_ED25519_KEY: {e}"))?;
    if decoded.len() == 32 {
        let kp = Ed25519KeyPair::from_seed_unchecked(&decoded)
            .map_err(|_| "failed to construct Ed25519 keypair from 32-byte seed".to_owned())?;
        return Ok(Some(kp));
    }
    let kp = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&decoded).map_err(|_| {
        "COMPANION_MANIFEST_ED25519_KEY must be base64/PEM PKCS#8 or a 32-byte seed".to_owned()
    })?;
    Ok(Some(kp))
}

fn strip_pem_and_whitespace(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !(l.starts_with("-----BEGIN ") && l.ends_with("-----"))
                && !(l.starts_with("-----END ") && l.ends_with("-----"))
        })
        .flat_map(|l| l.chars().filter(|c| !c.is_ascii_whitespace()))
        .collect()
}

pub(super) fn normalize_route_prefix(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('/') {
        return Err(format!("invalid route prefix `{trimmed}`: must start with `/`"));
    }
    let clean = trimmed.trim_end_matches('/');
    Ok(if clean.is_empty() { "/".to_owned() } else { clean.to_owned() })
}

pub(super) fn read_contained_regular_file(
    staging_dir: &Path,
    canon_root: &Path,
    filename: &str,
    field: &str,
    max_bytes: Option<usize>,
) -> Result<Vec<u8>, String> {
    let path = staging_dir.join(filename);
    let sym_meta = fs::symlink_metadata(&path)
        .map_err(|e| format!("failed to stat {field} '{}': {e}", path.display()))?;
    if sym_meta.file_type().is_symlink() {
        return Err(format!(
            "refusing symlink for {field} '{}' (must be a regular file inside '{}')",
            path.display(),
            staging_dir.display()
        ));
    }
    if !sym_meta.file_type().is_file() {
        return Err(format!("{field} '{}' is not a regular file", path.display()));
    }
    let canon_file = fs::canonicalize(&path)
        .map_err(|e| format!("failed to resolve {field} '{}': {e}", path.display()))?;
    if !canon_file.starts_with(canon_root) {
        return Err(format!(
            "{field} '{}' escapes staging directory '{}'",
            path.display(),
            staging_dir.display()
        ));
    }
    if let Some(limit) = max_bytes
        && sym_meta.len() > limit as u64
    {
        return Err(format!(
            "{field} '{}' is {} bytes, exceeding maximum {limit} bytes",
            path.display(),
            sym_meta.len()
        ));
    }
    let bytes = fs::read(&canon_file)
        .map_err(|e| format!("failed to read {field} '{}': {e}", path.display()))?;
    if let Some(limit) = max_bytes
        && bytes.len() > limit
    {
        return Err(format!(
            "{field} '{}' is {} bytes, exceeding maximum {limit} bytes",
            path.display(),
            bytes.len()
        ));
    }
    Ok(bytes)
}

pub(super) fn validate_public_stem(stem: &str) -> Result<(), String> {
    validate_filename_component(stem, "public_stem")?;
    if !stem
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!(
            "invalid public_stem `{stem}`: only URL-safe [A-Za-z0-9._-] characters are allowed"
        ));
    }
    Ok(())
}

pub(super) fn validate_filename_component(name: &str, field: &str) -> Result<(), String> {
    if !nativeview_abi::text::is_single_filename_component(name) {
        return Err(format!(
            "invalid {field} `{name}`: expected single safe filename component"
        ));
    }
    Ok(())
}

pub(super) fn to_pretty_json<T: Serialize>(value: &T) -> Result<String, String> {
    let mut s = serde_json::to_string_pretty(value)
        .map_err(|e| format!("JSON serialization failed: {e}"))?;
    s.push('\n');
    Ok(s)
}

pub(super) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("failed to write '{}': {e}", path.display()))
}

pub(super) fn remove_if_exists(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("failed to remove stale '{}': {e}", path.display())),
    }
}
