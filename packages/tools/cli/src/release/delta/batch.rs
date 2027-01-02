//! Directory batch matching for `nv release delta` (via `package-artifacts.json` or
//! version-stripped artifact stems).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::release::manifest::canonical_target_platform;

pub(super) struct MatchedBatchPair {
    pub from_path: PathBuf,
    pub to_path: PathBuf,
    pub target_filename: String,
    pub target_platform: Option<String>,
}

#[derive(Deserialize)]
struct MinimalPackageManifest {
    version: String,
    artifacts: Vec<MinimalPackageArtifact>,
}

#[derive(Deserialize)]
struct MinimalPackageArtifact {
    format: String,
    target: String,
    arch: String,
    filename: String,
    #[serde(default)]
    path: Option<PathBuf>,
}

pub(super) fn match_batch_directories(
    from_dir: &Path,
    to_dir: &Path,
    from_version: Option<&str>,
    to_version: Option<&str>,
) -> Result<(Option<String>, Vec<MatchedBatchPair>), String> {
    if !from_dir.is_dir() {
        return Err(format!("from_dir is not a directory: '{}'", from_dir.display()));
    }
    if !to_dir.is_dir() {
        return Err(format!("to_dir is not a directory: '{}'", to_dir.display()));
    }

    let from_manifest_path = from_dir.join("package-artifacts.json");
    let to_manifest_path = to_dir.join("package-artifacts.json");
    if from_manifest_path.is_file() && to_manifest_path.is_file() {
        let from_m: MinimalPackageManifest = serde_json::from_str(
            &fs::read_to_string(&from_manifest_path)
                .map_err(|e| format!("failed to read '{}': {e}", from_manifest_path.display()))?,
        )
        .map_err(|e| format!("invalid '{}': {e}", from_manifest_path.display()))?;
        let to_m: MinimalPackageManifest = serde_json::from_str(
            &fs::read_to_string(&to_manifest_path)
                .map_err(|e| format!("failed to read '{}': {e}", to_manifest_path.display()))?,
        )
        .map_err(|e| format!("invalid '{}': {e}", to_manifest_path.display()))?;

        let mut from_map: BTreeMap<(String, String, String), PathBuf> = BTreeMap::new();
        for a in &from_m.artifacts {
            let p = resolve_artifact_in_dir(from_dir, &a.filename, a.path.as_deref());
            if p.is_file() {
                from_map.insert(
                    (ascii_lowercase(&a.target), ascii_lowercase(&a.arch), a.format.clone()),
                    p,
                );
            }
        }

        let mut pairs = Vec::new();
        for a in &to_m.artifacts {
            let key =
                (ascii_lowercase(&a.target), ascii_lowercase(&a.arch), a.format.clone());
            let to_p = resolve_artifact_in_dir(to_dir, &a.filename, a.path.as_deref());
            if let Some(from_p) = from_map.get(&key)
                && to_p.is_file()
            {
                let platform = canonical_target_platform(&a.target, &a.arch);
                pairs.push(MatchedBatchPair {
                    from_path: from_p.clone(),
                    to_path: to_p,
                    target_filename: a.filename.clone(),
                    target_platform: Some(platform),
                });
            }
        }
        if pairs.is_empty() {
            return Err(
                "no matching (target, arch, format) artifact pairs found between directories"
                    .to_owned(),
            );
        }
        return Ok((Some(from_m.version), pairs));
    }

    let from_files = scan_delta_dir_files(from_dir)?;
    let to_files = scan_delta_dir_files(to_dir)?;
    let mut inferred_from_ver: Option<String> = None;
    let mut from_by_stem: BTreeMap<String, PathBuf> = BTreeMap::new();

    for (name, path) in from_files {
        let (stem, found_ver) = normalize_versionless_stem(&name, from_version);
        if inferred_from_ver.is_none() {
            inferred_from_ver = found_ver;
        }
        from_by_stem.insert(stem, path);
    }

    let mut pairs = Vec::new();
    for (name, to_path) in to_files {
        let (stem, _) = normalize_versionless_stem(&name, to_version);
        if let Some(from_path) = from_by_stem.get(&stem) {
            pairs.push(MatchedBatchPair {
                from_path: from_path.clone(),
                to_path,
                target_filename: name,
                target_platform: None,
            });
        }
    }
    if pairs.is_empty() {
        return Err(format!(
            "no matching artifact pairs found between '{}' and '{}'",
            from_dir.display(),
            to_dir.display()
        ));
    }
    Ok((inferred_from_ver, pairs))
}

fn resolve_artifact_in_dir(dir: &Path, filename: &str, path: Option<&Path>) -> PathBuf {
    let direct = dir.join(filename);
    if direct.is_file() {
        return direct;
    }
    if let Some(p) = path
        && p.is_file()
    {
        return p.to_path_buf();
    }
    direct
}

fn scan_delta_dir_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)
        .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?
    {
        let path = entry
            .map_err(|e| format!("failed iterating '{}': {e}", dir.display()))?
            .path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.')
            || name.ends_with(".sig")
            || name.ends_with(".nvdelta")
            || name.ends_with(".json")
            || name.ends_with(".xml")
            || name.ends_with(".appinstaller")
            || name.ends_with(".txt")
        {
            continue;
        }
        out.push((name.to_owned(), path));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Strips a version token (explicit `explicit_version` or first SemVer `X.Y.Z[-pre]` segment) from
/// an artifact filename so v1 and v2 filenames map to the same canonical target/arch/format stem.
pub fn normalize_versionless_stem(
    filename: &str,
    explicit_version: Option<&str>,
) -> (String, Option<String>) {
    if let Some(ver) = explicit_version.filter(|v| !v.is_empty())
        && let Some(stripped) = replace_version_token(filename, ver)
    {
        return (stripped, Some(ver.to_owned()));
    }
    let bytes = filename.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let is_boundary = start == 0 || matches!(bytes[start - 1], b'-' | b'_' | b'.');
        if is_boundary {
            let mut j = start;
            if bytes.get(j) == Some(&b'v') && bytes.get(j + 1).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            let ver_start = j;
            if let Some(end) = match_semver_prefix(&filename[ver_start..]) {
                let abs_end = ver_start + end;
                let after_ok = abs_end == bytes.len()
                    || matches!(bytes[abs_end], b'-' | b'_' | b'.');
                if after_ok {
                    let matched_ver = filename[ver_start..abs_end].to_owned();
                    let mut stem = String::with_capacity(filename.len());
                    stem.push_str(&filename[..start]);
                    stem.push_str("VER");
                    stem.push_str(&filename[abs_end..]);
                    stem.make_ascii_lowercase();
                    return (stem, Some(matched_ver));
                }
            }
        }
        i += 1;
    }
    (ascii_lowercase(filename), None)
}

#[expect(clippy::disallowed_methods, reason = "the names are keys of a map")]
fn ascii_lowercase(text: &str) -> String {
    text.to_ascii_lowercase()
}

fn replace_version_token(filename: &str, ver: &str) -> Option<String> {
    let v_prefixed = format!("v{ver}");
    if let Some(idx) = filename.find(&v_prefixed) {
        let mut out = String::with_capacity(filename.len());
        out.push_str(&filename[..idx]);
        out.push_str("VER");
        out.push_str(&filename[idx + v_prefixed.len()..]);
        out.make_ascii_lowercase();
        return Some(out);
    }
    if let Some(idx) = filename.find(ver) {
        let mut out = String::with_capacity(filename.len());
        out.push_str(&filename[..idx]);
        out.push_str("VER");
        out.push_str(&filename[idx + ver.len()..]);
        out.make_ascii_lowercase();
        return Some(out);
    }
    None
}

fn match_semver_prefix(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    for part in 0..3 {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
        if part < 2 {
            if b.get(i) != Some(&b'.') {
                return None;
            }
            i += 1;
        }
    }
    if b.get(i) == Some(&b'-') {
        let rest = &s[i + 1..];
        let known_pre = ["alpha", "beta", "rc", "pre", "dev", "nightly", "canary"];
        if known_pre
            .iter()
            .any(|p| rest.get(..p.len()).is_some_and(|head| head.eq_ignore_ascii_case(p)))
        {
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
        }
    }
    Some(i)
}
