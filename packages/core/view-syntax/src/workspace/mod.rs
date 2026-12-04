//! Single-sourced Cargo workspace & crate-root discovery and canonical path normalization
//! shared between `nativeview-view-macros` and `nativeview-cli` (`rsx_diff` / `view_diff`) so
//! `AnchorKey` hashes never drift across crates, standalone examples, or OSes.

mod toml_min;

use std::path::{Path, PathBuf};

use crate::anchor::{normalize_rel_file, workspace_rel_file};
use toml_min::{parse_cargo_manifest_info, CargoManifestInfo};

/// Canonicalizes `path`, absolutizing relative paths and falling back to canonicalizing the
/// nearest existing ancestor when `path` does not exist yet (e.g. deleted files or macOS `/var`
/// vs `/private/var` symlinks).
pub fn canonicalize_preserving_missing(path: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(path) {
        return c;
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    if let Ok(c) = std::fs::canonicalize(&abs) {
        return c;
    }
    let mut tail = Vec::new();
    let mut cur = abs.as_path();
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
        if let Ok(mut base) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                base.push(part);
            }
            return base;
        }
    }
    abs
}

/// Resolves `path` to a canonical workspace-relative (or standalone crate-relative) POSIX path
/// using `/` separators with `\\?\` verbatim prefixes stripped.
///
/// Resolution order:
/// 1. If `explicit_root` is provided and `path` lies inside it, returns `path` relative to
///    `explicit_root`.
/// 2. Enclosing Cargo `[workspace]` root whose `members` includes this crate (and `exclude` does
///    not exclude it), honoring `[package] workspace = "..."` when present.
/// 3. Nearest enclosing crate `Cargo.toml` directory (for standalone or excluded crates).
/// 4. Normalized canonical absolute path if no enclosing `Cargo.toml` exists.
pub fn resolve_workspace_rel_file(path: &Path, explicit_root: Option<&Path>) -> String {
    let canon = canonicalize_preserving_missing(path);
    let canon_str = canon.to_string_lossy();
    let normalized_abs = workspace_rel_file(&canon_str, "");

    if let Some(root) = explicit_root {
        let canon_root = canonicalize_preserving_missing(root);
        let rel = workspace_rel_file(&canon_str, &canon_root.to_string_lossy());
        if rel != normalized_abs {
            return rel;
        }
    }

    let root = find_workspace_root(&canon).or_else(|| find_crate_root(&canon));
    if let Some(root) = root {
        workspace_rel_file(&canon_str, &root.to_string_lossy())
    } else {
        normalized_abs
    }
}

/// Finds the enclosing Cargo workspace root for canonicalized `path`, returning `None` for
/// standalone or excluded crates.
pub fn find_workspace_root(path: &Path) -> Option<PathBuf> {
    let crate_root = find_crate_root(path)?;
    if let Some(crate_manifest) = read_manifest_info(&crate_root) {
        if crate_manifest.has_workspace {
            return Some(crate_root);
        }
        if let Some(explicit_ws) = crate_manifest.package_workspace {
            let ws_dir = canonicalize_preserving_missing(&crate_root.join(explicit_ws));
            if read_manifest_info(&ws_dir).is_some_and(|m| m.has_workspace) {
                return Some(ws_dir);
            }
        }
    }

    let mut cur = crate_root.parent();
    while let Some(dir) = cur {
        if let Some(manifest) = read_manifest_info(dir)
            && manifest.has_workspace
        {
            let rel_crate = workspace_rel_file(
                &crate_root.to_string_lossy(),
                &dir.to_string_lossy(),
            );
            if workspace_excludes(&manifest.exclude, &rel_crate) {
                return None;
            }
            if workspace_includes(&manifest.members, &rel_crate) {
                return Some(dir.to_path_buf());
            }
            // Enclosing `[workspace]` does not list this crate as a member -> standalone crate.
            return None;
        }
        cur = dir.parent();
    }
    None
}

/// Finds the nearest enclosing directory containing a `Cargo.toml` file.
pub fn find_crate_root(path: &Path) -> Option<PathBuf> {
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

fn read_manifest_info(dir: &Path) -> Option<CargoManifestInfo> {
    let manifest = dir.join("Cargo.toml");
    if !manifest.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&manifest).ok()?;
    Some(parse_cargo_manifest_info(&text))
}

fn workspace_excludes(excludes: &[String], rel_crate: &str) -> bool {
    excludes.iter().any(|pat| {
        let norm_pat = normalize_pattern(pat);
        matches_path_or_ancestor(&norm_pat, rel_crate)
    })
}

fn workspace_includes(members: &[String], rel_crate: &str) -> bool {
    members.iter().any(|pat| {
        let norm_pat = normalize_pattern(pat);
        glob_path_matches(&norm_pat, rel_crate)
    })
}

fn normalize_pattern(raw: &str) -> String {
    normalize_rel_file(raw).trim_end_matches('/').to_owned()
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
        (Some(p), Some(s)) => {
            wildcard_seg_match(p.as_bytes(), s.as_bytes())
                && glob_segs_match(&pat[1..], &path[1..])
        }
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
