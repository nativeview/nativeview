//! Cargo-metadata enumeration of workspace crates and `#[nativeview_hybrid_spec]` crates.
//!
//! Replaces legacy `packages/modules/*` directory scanning with authoritative `cargo metadata
//! --no-deps --format-version 1` enumeration so spec crates work identically whether they live
//! under `packages/modules/`, `packages/framework/`, or any other workspace path.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::direct_specs::{SpecCrate, load_spec_crate, validate_unique_spec_stems};
use crate::error::CodegenError;

/// Parsed `[package]` and `[package.metadata.nativeview]` metadata for one spec crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecCrateMetadata {
    /// Cargo package name (e.g. `"nativeview-clipboard"`).
    pub package_name: String,
    /// Relative path to the spec file inside the crate (default `"src/spec.rs"`).
    pub spec_rel: String,
    /// Optional `[package.metadata.nativeview] swift_target` (required when `apple/` is present).
    pub swift_target: Option<String>,
    /// Optional `[package.metadata.nativeview] java_package`.
    pub java_package: Option<String>,
}

/// Parses `[package]` and `[package.metadata.nativeview]` from a spec crate's `Cargo.toml`.
pub fn parse_spec_crate_metadata(manifest_path: &Path) -> Result<SpecCrateMetadata, CodegenError> {
    let text =
        std::fs::read_to_string(manifest_path).map_err(|e| CodegenError::io_path(manifest_path, e))?;
    let table: toml::Table = text
        .parse()
        .map_err(|e| CodegenError::io_path(manifest_path, e))?;
    let pkg = table
        .get("package")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| {
            CodegenError::validation(format!(
                "{}: missing `[package]` table",
                manifest_path.display()
            ))
        })?;
    let package_name = pkg
        .get("name")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| {
            CodegenError::validation(format!(
                "{}: missing `[package] name`",
                manifest_path.display()
            ))
        })?
        .to_owned();
    let nv = pkg
        .get("metadata")
        .and_then(|m| m.get("nativeview"))
        .and_then(toml::Value::as_table);

    let spec_rel = match nv.and_then(|n| n.get("spec")) {
        Some(v) => v
            .as_str()
            .ok_or_else(|| {
                CodegenError::validation(format!(
                    "{}: `[package.metadata.nativeview] spec` must be a string path",
                    manifest_path.display()
                ))
            })?
            .to_owned(),
        None => "src/spec.rs".to_owned(),
    };

    let swift_target = match nv.and_then(|n| n.get("swift_target")) {
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                CodegenError::validation(format!(
                    "{}: `[package.metadata.nativeview] swift_target` must be a string",
                    manifest_path.display()
                ))
            })?;
            Some(validate_swift_target(s, manifest_path)?)
        }
        None => None,
    };

    let java_package = match nv.and_then(|n| n.get("java_package")) {
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                CodegenError::validation(format!(
                    "{}: `[package.metadata.nativeview] java_package` must be a string",
                    manifest_path.display()
                ))
            })?;
            Some(validate_java_package(s, manifest_path)?)
        }
        None => None,
    };

    Ok(SpecCrateMetadata {
        package_name,
        spec_rel,
        swift_target,
        java_package,
    })
}

pub(crate) fn workspace_rel_prefix(crate_dir: &Path) -> Option<String> {
    for ancestor in crate_dir.ancestors().skip(1) {
        let root_toml = ancestor.join("Cargo.toml");
        if root_toml.is_file()
            && std::fs::read_to_string(&root_toml)
                .ok()
                .is_some_and(|s| s.contains("[workspace]"))
        {
            return crate_dir
                .strip_prefix(ancestor)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"));
        }
    }
    None
}

pub(crate) fn validate_swift_target(target: &str, manifest: &Path) -> Result<String, CodegenError> {
    let valid = target.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && target.chars().all(|c| c.is_ascii_alphanumeric());
    if !valid {
        return Err(CodegenError::validation(format!(
            "{}: swift_target `{target}` must be a PascalCase Swift target name",
            manifest.display()
        )));
    }
    Ok(target.to_owned())
}

pub(crate) fn validate_java_package(pkg: &str, manifest: &Path) -> Result<String, CodegenError> {
    let valid = !pkg.is_empty()
        && pkg.split('.').all(|seg| {
            !seg.is_empty()
                && seg
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
    if !valid {
        return Err(CodegenError::validation(format!(
            "{}: java_package `{pkg}` must be a dot-separated Java package identifier (e.g. `io.github.nativeview.modules.image`)",
            manifest.display()
        )));
    }
    Ok(pkg.to_owned())
}

/// Returns the sorted `Cargo.toml` paths of every workspace member reported by
/// `cargo metadata --no-deps --format-version 1` under `workspace_root`.
///
/// Returns an empty vector when `workspace_root/Cargo.toml` does not exist (e.g. a minimal
/// non-Cargo template checkout in unit tests).
pub fn workspace_manifest_paths(workspace_root: &Path) -> Result<Vec<PathBuf>, CodegenError> {
    let root_manifest = workspace_root.join("Cargo.toml");
    if !root_manifest.is_file() {
        return Ok(Vec::new());
    }
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1", "--manifest-path"])
        .arg(&root_manifest)
        .output()
        .map_err(|e| CodegenError::io_path(&root_manifest, e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(CodegenError::validation(format!(
            "cargo metadata failed for {}: {}",
            root_manifest.display(),
            stderr.trim()
        )));
    }
    let json = String::from_utf8(output.stdout).map_err(|e| {
        CodegenError::validation(format!(
            "cargo metadata stdout for {} was not valid UTF-8: {e}",
            root_manifest.display()
        ))
    })?;
    let mut paths = extract_manifest_paths_from_cargo_metadata(&json)?;
    paths.sort();
    paths.dedup();
    Ok(paths)
}

/// Returns `true` when `manifest_path` declares a `#[nativeview_hybrid_spec]` crate via
/// `[package.metadata.nativeview] spec = "..."`.
pub fn is_spec_crate_manifest(manifest_path: &Path) -> Result<bool, CodegenError> {
    let text =
        std::fs::read_to_string(manifest_path).map_err(|e| CodegenError::io_path(manifest_path, e))?;
    let table: toml::Table = text
        .parse()
        .map_err(|e| CodegenError::io_path(manifest_path, e))?;

    Ok(table
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("nativeview"))
        .and_then(|nv| nv.get("spec"))
        .is_some())
}

/// Enumerates every `#[nativeview_hybrid_spec]` crate in the Cargo workspace rooted at
/// `workspace_root` using `cargo metadata --no-deps --format-version 1` (zero directory globs).
///
/// Results are sorted by `spec_rel` and validated for globally unique C/C++ include `stem`s.
pub fn workspace_spec_crates(workspace_root: &Path) -> Result<Vec<SpecCrate>, CodegenError> {
    let manifests = workspace_manifest_paths(workspace_root)?;
    let mut specs = Vec::new();
    for manifest in manifests {
        if !is_spec_crate_manifest(&manifest)? {
            continue;
        }
        let Some(crate_dir) = manifest.parent() else {
            continue;
        };
        specs.push(load_spec_crate(workspace_root, crate_dir)?);
    }
    specs.sort_by(|a, b| a.spec_rel.cmp(&b.spec_rel));
    validate_unique_spec_stems(&specs)?;
    Ok(specs)
}

/// Zero-dependency extractor for top-level package `"manifest_path"` JSON string fields from
/// `cargo metadata --no-deps --format-version 1` output.
pub(crate) fn extract_manifest_paths_from_cargo_metadata(
    json: &str,
) -> Result<Vec<PathBuf>, CodegenError> {
    let bytes = json.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_packages_array = false;
    let mut packages_depth = 0usize;

    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let (s, next) = parse_json_string(json, i)?;
                i = next;
                let after_ws = skip_ws(bytes, i);
                if after_ws < bytes.len() && bytes[after_ws] == b':' {
                    let val_start = skip_ws(bytes, after_ws + 1);
                    if depth == 1 && s == "packages" && val_start < bytes.len() && bytes[val_start] == b'[' {
                        in_packages_array = true;
                        packages_depth = depth + 1;
                    } else if in_packages_array
                        && depth == packages_depth + 1
                        && s == "manifest_path"
                        && val_start < bytes.len()
                        && bytes[val_start] == b'"'
                    {
                        let (path_str, next_i) = parse_json_string(json, val_start)?;
                        out.push(PathBuf::from(path_str));
                        i = next_i;
                        continue;
                    }
                }
            }
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                if in_packages_array && depth == packages_depth && bytes[i] == b']' {
                    in_packages_array = false;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ => i += 1,
        }
    }
    Ok(out)
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

fn parse_json_string(src: &str, start: usize) -> Result<(String, usize), CodegenError> {
    let bytes = src.as_bytes();
    debug_assert_eq!(bytes[start], b'"');
    let mut i = start + 1;
    let mut out = String::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            return Ok((out, i + 1));
        }
        if b == b'\\' {
            i += 1;
            if i >= bytes.len() {
                return Err(CodegenError::validation("unterminated JSON escape in cargo metadata"));
            }
            match bytes[i] {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\u{08}'),
                b'f' => out.push('\u{0C}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    if i + 4 >= bytes.len() {
                        return Err(CodegenError::validation("truncated \\uXXXX escape in cargo metadata"));
                    }
                    let hex = &src[i + 1..i + 5];
                    let code = u32::from_str_radix(hex, 16).map_err(|e| {
                        CodegenError::validation(format!("invalid \\u{hex} in cargo metadata: {e}"))
                    })?;
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                    }
                    i += 4;
                }
                other => {
                    return Err(CodegenError::validation(format!(
                        "unknown JSON escape `\\{}` in cargo metadata",
                        other as char
                    )));
                }
            }
            i += 1;
            continue;
        }
        let ch = src[i..].chars().next().ok_or_else(|| {
            CodegenError::validation("unexpected EOF inside JSON string in cargo metadata")
        })?;
        out.push(ch);
        i += ch.len_utf8();
    }
    Err(CodegenError::validation("unterminated JSON string in cargo metadata"))
}
