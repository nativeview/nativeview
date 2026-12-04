//! Workspace root discovery and canonical workspace-relative path normalization shared by
//! `RsxWatchCache`, `rsx_diff`, and `view_diff`.
//!
//! Single-sources path normalization with `nativeview_view_syntax::workspace_rel_file` so
//! `AnchorKey` hashes match `view-macros` across macOS, Linux, and Windows (including `\\?\`
//! verbatim prefixes).

use std::path::{Path, PathBuf};

use super::cache::canonicalize_preserving_missing;

/// Normalizes `path` to a workspace-relative (or standalone crate-relative) POSIX path matching
/// `file!()` / `Span::call_site().file()` so `hot_patch_template_key` and `AnchorKey` hash
/// identically in `nv dev` (absolute paths from `notify`) and the compiled app.
pub fn workspace_relative_path(path: &Path) -> String {
    workspace_relative_path_in(path, None)
}

/// Normalizes `path` relative to `explicit_root` (when `path` lies inside it) or falls back to
/// Cargo manifest `[workspace]` / crate-root discovery.
pub fn workspace_relative_path_in(path: &Path, explicit_root: Option<&Path>) -> String {
    let canon = canonicalize_preserving_missing(path);
    let canon_str = canon.to_string_lossy();
    let normalized_abs = nativeview_view_syntax::workspace_rel_file(&canon_str, "");

    if let Some(root) = explicit_root {
        let canon_root = canonicalize_preserving_missing(root);
        let rel = nativeview_view_syntax::workspace_rel_file(
            &canon_str,
            &canon_root.to_string_lossy(),
        );
        if rel != normalized_abs {
            return rel;
        }
    }

    let root = find_workspace_root(&canon).or_else(|| find_crate_root(&canon));
    if let Some(root) = root {
        nativeview_view_syntax::workspace_rel_file(&canon_str, &root.to_string_lossy())
    } else {
        normalized_abs
    }
}

fn find_crate_root(path: &Path) -> Option<PathBuf> {
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

fn parse_manifest(dir: &Path) -> Option<toml::Value> {
    let manifest = dir.join("Cargo.toml");
    if !manifest.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&manifest).ok()?;
    toml::from_str::<toml::Value>(&text).ok()
}

fn has_workspace_table(manifest: &toml::Value) -> bool {
    manifest.get("workspace").and_then(toml::Value::as_table).is_some()
}

/// Finds the enclosing Cargo workspace root for `path` by parsing actual TOML `[workspace]` table
/// headers and checking `members` / `exclude` rules so standalone crates inside a parent workspace
/// (or files with `[workspace]` inside comments/strings) are never misattributed.
fn find_workspace_root(path: &Path) -> Option<PathBuf> {
    let crate_root = find_crate_root(path)?;
    if let Some(crate_manifest) = parse_manifest(&crate_root) {
        if has_workspace_table(&crate_manifest) {
            return Some(crate_root);
        }
        if let Some(explicit_ws) = crate_manifest
            .get("package")
            .and_then(|p| p.get("workspace"))
            .and_then(toml::Value::as_str)
        {
            let ws_dir = canonicalize_preserving_missing(&crate_root.join(explicit_ws));
            if parse_manifest(&ws_dir).as_ref().is_some_and(has_workspace_table) {
                return Some(ws_dir);
            }
        }
    }

    let mut cur = crate_root.parent();
    while let Some(dir) = cur {
        if let Some(manifest) = parse_manifest(dir)
            && let Some(ws_table) = manifest.get("workspace").and_then(toml::Value::as_table)
        {
            let rel_crate = nativeview_view_syntax::workspace_rel_file(
                &crate_root.to_string_lossy(),
                &dir.to_string_lossy(),
            );
            if workspace_excludes(ws_table, &rel_crate) {
                return None;
            }
            if workspace_includes(ws_table, &rel_crate) {
                return Some(dir.to_path_buf());
            }
            // Enclosing `[workspace]` does not list this crate as a member -> standalone crate.
            return None;
        }
        cur = dir.parent();
    }
    None
}

fn workspace_excludes(ws_table: &toml::map::Map<String, toml::Value>, rel_crate: &str) -> bool {
    let Some(excludes) = ws_table.get("exclude").and_then(toml::Value::as_array) else {
        return false;
    };
    excludes
        .iter()
        .filter_map(toml::Value::as_str)
        .any(|pat| {
            let norm_pat = normalize_pattern(pat);
            matches_path_or_ancestor(&norm_pat, rel_crate)
        })
}

fn workspace_includes(ws_table: &toml::map::Map<String, toml::Value>, rel_crate: &str) -> bool {
    let Some(members) = ws_table.get("members").and_then(toml::Value::as_array) else {
        return false;
    };
    members
        .iter()
        .filter_map(toml::Value::as_str)
        .any(|pat| {
            let norm_pat = normalize_pattern(pat);
            glob_path_matches(&norm_pat, rel_crate)
        })
}

fn normalize_pattern(raw: &str) -> String {
    let norm = nativeview_view_syntax::normalize_rel_file(raw);
    norm.trim_end_matches('/').to_owned()
}

fn matches_path_or_ancestor(pattern: &str, rel_path: &str) -> bool {
    if glob_path_matches(pattern, rel_path) {
        return true;
    }
    let mut cur = rel_path;
    while let Some((parent, _)) = cur.rsplit_once('/') {
        if glob_path_matches(pattern, parent) {
            return true;
        }
        cur = parent;
    }
    false
}

fn glob_path_matches(pattern: &str, path: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let path_segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    glob_segs_match(&pat_segs, &path_segs)
}

fn glob_segs_match(pat: &[&str], path: &[&str]) -> bool {
    match (pat.first(), path.first()) {
        (None, None) => true,
        (Some(&"**"), _) => {
            glob_segs_match(&pat[1..], path)
                || (!path.is_empty() && glob_segs_match(pat, &path[1..]))
        }
        (Some(p), Some(s)) => wildcard_seg_match(p.as_bytes(), s.as_bytes())
            && glob_segs_match(&pat[1..], &path[1..]),
        _ => false,
    }
}

fn wildcard_seg_match(pat: &[u8], text: &[u8]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;
    while ti < text.len() {
        if pi < pat.len() && (pat[pi] == b'?' || pat[pi] == text[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pat.len() && pat[pi] == b'*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == b'*' {
        pi += 1;
    }
    pi == pat.len()
}
