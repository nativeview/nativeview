//! Paths of source files, named as the compiler names them.

mod manifest;

use std::path::{Path, PathBuf};

use manifest::{parse_cargo_manifest_info, CargoManifestInfo};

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
pub fn source_path(path: &Path, explicit_root: Option<&Path>) -> String {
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
fn find_workspace_root(path: &Path) -> Option<PathBuf> {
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

/// Normalizes a relative source path to forward slashes without leading `./` segments.
fn normalize_rel_file(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_owned();
    }
    s
}

/// Canonicalizes `path` relative to `workspace_root` using `/` separators, stripping optional
/// Windows `\\?\` verbatim prefixes and leading `./` segments.
fn workspace_rel_file(path: &str, workspace_root: &str) -> String {
    let norm_path = strip_verbatim_prefix(&path.replace('\\', "/")).to_owned();
    let norm_root = strip_verbatim_prefix(&workspace_root.replace('\\', "/"))
        .trim_end_matches('/')
        .to_owned();
    let stripped = if norm_root.is_empty() {
        norm_path.as_str()
    } else if paths_prefix_match(&norm_path, &norm_root) {
        let rest = &norm_path[norm_root.len()..];
        if rest.is_empty() {
            ""
        } else if let Some(after_slash) = rest.strip_prefix('/') {
            after_slash
        } else {
            norm_path.as_str()
        }
    } else {
        norm_path.as_str()
    };
    normalize_rel_file(stripped)
}

fn strip_verbatim_prefix(s: &str) -> &str {
    s.strip_prefix("//?/").unwrap_or(s)
}

fn paths_prefix_match(path: &str, root: &str) -> bool {
    if path.len() < root.len() {
        return false;
    }
    let prefix = &path[..root.len()];
    if prefix == root {
        return true;
    }
    // Handle Windows drive-letter casing differences (`C:/...` vs `c:/...`).
    let pb = prefix.as_bytes();
    let rb = root.as_bytes();
    pb.len() >= 2
        && pb[1] == b':'
        && rb[1] == b':'
        && pb[0].eq_ignore_ascii_case(&rb[0])
        && pb[1..] == rb[1..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_from_the_root_of_its_workspace() {
        let base = std::env::temp_dir().join(format!(
            "nv-cargo-paths-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);

        let member_src = base.join("crates/app/src");
        let excluded_src = base.join("examples/standalone/src");
        let comment_src = base.join("examples/comment_fake/src");
        let linked_src = base.join("external/linked/src");
        std::fs::create_dir_all(&member_src).unwrap();
        std::fs::create_dir_all(&excluded_src).unwrap();
        std::fs::create_dir_all(&comment_src).unwrap();
        std::fs::create_dir_all(&linked_src).unwrap();

        std::fs::write(
            base.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"examples/standalone\"]\n",
        )
        .unwrap();
        std::fs::write(
            base.join("crates/app/Cargo.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(
            base.join("examples/standalone/Cargo.toml"),
            "[package]\nname = \"standalone\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(
            base.join("examples/comment_fake/Cargo.toml"),
            "# [workspace]\n[package]\nname = \"comment_fake\"\ndescription = \"\"\"\n[workspace]\n\"\"\"\n",
        )
        .unwrap();
        std::fs::write(
            base.join("external/linked/Cargo.toml"),
            "[package]\nname = \"linked\"\nworkspace = \"../..\"\n",
        )
        .unwrap();

        let member_file = member_src.join("lib.rs");
        let excluded_file = excluded_src.join("main.rs");
        let comment_file = comment_src.join("main.rs");
        let linked_file = linked_src.join("lib.rs");
        std::fs::write(&member_file, "").unwrap();
        std::fs::write(&excluded_file, "").unwrap();
        std::fs::write(&comment_file, "").unwrap();
        std::fs::write(&linked_file, "").unwrap();

        assert_eq!(
            source_path(&member_file, None),
            "crates/app/src/lib.rs"
        );
        assert_eq!(
            source_path(&excluded_file, None),
            "src/main.rs"
        );
        assert_eq!(
            source_path(&comment_file, None),
            "src/main.rs"
        );
        assert_eq!(
            source_path(&linked_file, None),
            "external/linked/src/lib.rs"
        );
        assert_eq!(
            source_path(&excluded_file, Some(&base)),
            "examples/standalone/src/main.rs"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn paths_are_written_the_same_on_every_system() {
        assert_eq!(
            workspace_rel_file(r"\\?\C:\Repo\examples\app\src\lib.rs", r"c:\Repo\"),
            "examples/app/src/lib.rs"
        );
        assert_eq!(
            workspace_rel_file("/workspace/nv/packages/core/src/lib.rs", "/workspace/nv"),
            "packages/core/src/lib.rs"
        );
        assert_eq!(
            workspace_rel_file(r".\src\main.rs", "/workspace/nv"),
            "src/main.rs"
        );
    }
}
