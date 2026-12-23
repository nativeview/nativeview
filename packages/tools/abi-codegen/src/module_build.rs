//! The portable C core runtime headers and shared C sources mirrored into
//! `nativeview-module-build` (`nativeview_module_build::core_include_dir`,
//! `nativeview_module_build::core_source`).
//!
//! Module and backend `build.rs` scripts compile their OS cores against that mirror, so a
//! publishable crate never reaches outside its crate root ([INV:publish-closure-clean]) and the
//! files ship to crates.io with the build helper. The mirror is the transitive closure of [`ROOTS`]
//! over `#include`/`#import "relative"` and `<nv/...>` directives in `packages/core/host-cxx`,
//! byte-identical to it: generated headers come from this run's output, hand-written files from
//! the checkout. The mirrored directories belong to this generator: any other file in them is
//! stale.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nativeview_codegen::GeneratedFile;

const HOST_ROOT: &str = "packages/core/host-cxx";
const MIRROR_ROOT: &str = "packages/tools/module-build";
/// The subtrees of [`HOST_ROOT`] the mirror may contain: `<nv/...>` resolves below `include`.
const MIRROR_DIRS: &[&str] = &["include", "apple"];
#[cfg(test)]
const MIRROR_INCLUDE: &str = "packages/tools/module-build/include";
/// Files a module or backend OS core uses directly, relative to [`HOST_ROOT`].
const ROOTS: &[&str] = &[
    "include/nv/generated/nv_abi.generated.h",
    "include/nv/generated/nv_wire_c11.generated.h",
    "include/nv/host/xxh64.h",
    "include/nv/host/monotonic.h",
    "include/nv/host/private_api.h",
    "include/nv/host/platform/apple_foundation.h",
    // macOS Hyper-Fast Launch core (`nativeview-backend-skia-desktop`).
    "apple/fast_launch.m",
];

/// The mirror files of [`ROOTS`] and everything they include, given the `generated` host files.
pub(crate) fn core_header_mirror(
    generated: &[GeneratedFile],
    checkout: &Path,
) -> Result<Vec<GeneratedFile>, String> {
    let host_root = checkout
        .join(HOST_ROOT)
        .canonicalize()
        .map_err(|e| format!("core mirror: {HOST_ROOT}: {e}"))?;
    let mut queue: Vec<String> = ROOTS.iter().map(|&r| r.to_owned()).collect();
    let mut seen = BTreeSet::new();
    let mut mirror = Vec::new();
    while let Some(rel) = queue.pop() {
        if !seen.insert(rel.clone()) {
            continue;
        }
        let source = format!("{HOST_ROOT}/{rel}");
        let content = match generated.iter().find(|f| f.relative_path == source) {
            Some(file) => file.content.clone(),
            None => read_inside(&host_root, &rel)
                .map_err(|e| format!("core mirror: {source}: {e}"))?,
        };
        for include in includes(&content) {
            let target = match include {
                Include::Quoted(ref path) => resolve(&rel, path),
                Include::Nv(ref path) => resolve("", path).map(|p| format!("include/{p}")),
            }
            .filter(|t| MIRROR_DIRS.iter().any(|d| t.split('/').next() == Some(*d)));
            queue.push(target.ok_or_else(|| {
                format!(
                    "core mirror: {include:?} in {source} does not name a file in {HOST_ROOT}/{{{}}}",
                    MIRROR_DIRS.join(",")
                )
            })?);
        }
        mirror.push(GeneratedFile {
            relative_path: format!("{MIRROR_ROOT}/{rel}"),
            content,
        });
    }
    mirror.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(mirror)
}

/// The hand-written header `rel` below `host_root` (already canonical), refusing a path that a
/// symlink resolves outside it.
fn read_inside(host_root: &Path, rel: &str) -> Result<String, String> {
    let path = host_root
        .join(rel)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !path.starts_with(host_root) {
        return Err(format!(
            "resolves outside the include root to {}",
            path.display()
        ));
    }
    Ok(std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())?
        .replace("\r\n", "\n"))
}

/// Files below the mirror directories of `out_root` that `expected` (absolute paths) does not list.
pub(crate) fn stale_mirror_files(expected: &BTreeSet<PathBuf>, out_root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in MIRROR_DIRS {
        collect_files(&out_root.join(MIRROR_ROOT).join(dir), &mut files);
    }
    files.retain(|f| !expected.contains(f));
    files
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Removes the directories below the mirror directories of `out_root` that are (now) empty.
pub(crate) fn prune_empty_mirror_dirs(out_root: &Path) -> Result<(), String> {
    fn prune(dir: &Path) -> Result<bool, String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
        let mut empty = true;
        for path in entries.flatten().map(|e| e.path()) {
            if path.is_dir() && prune(&path)? {
                std::fs::remove_dir(&path)
                    .map_err(|e| format!("remove {}: {e}", path.display()))?;
            } else {
                empty = false;
            }
        }
        Ok(empty)
    }
    for dir in MIRROR_DIRS {
        let root = out_root.join(MIRROR_ROOT).join(dir);
        if root.is_dir() {
            prune(&root)?;
        }
    }
    Ok(())
}

/// One `#include` directive the mirror follows.
#[derive(Debug, PartialEq, Eq)]
enum Include {
    /// `#include "path"` / `#import "path"`: relative to the including file.
    Quoted(String),
    /// `#include <nv/...>`: relative to the include root.
    Nv(String),
}

/// The `#include` / `#import` `"..."` and `<nv/...>` directives of `source`, ignoring `/* */` and
/// `//` comments (system headers such as `<stdint.h>` are not followed).
fn includes(source: &str) -> Vec<Include> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in source.lines() {
        let code = strip_comments(line, &mut in_block);
        let Some(rest) = code.trim_start().strip_prefix('#') else {
            continue;
        };
        let directive = rest.trim_start();
        let Some(rest) = directive.strip_prefix("include").or_else(|| directive.strip_prefix("import")) else {
            continue;
        };
        let rest = rest.trim_start();
        if let Some((target, _)) = rest.strip_prefix('"').and_then(|r| r.split_once('"')) {
            out.push(Include::Quoted(target.to_owned()));
        } else if let Some((target, _)) = rest.strip_prefix('<').and_then(|r| r.split_once('>'))
            && target.starts_with("nv/")
        {
            out.push(Include::Nv(target.to_owned()));
        }
    }
    out
}

/// `line` without its comments; `in_block` carries an open `/* */` comment across lines.
fn strip_comments(line: &str, in_block: &mut bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        if *in_block {
            let Some(end) = rest.find("*/") else {
                return out;
            };
            rest = &rest[end + 2..];
            *in_block = false;
            out.push(' ');
        }
        let block = rest.find("/*");
        let line_comment = rest.find("//");
        match (block, line_comment) {
            (Some(b), Some(l)) if l < b => return out + &rest[..l],
            (None, Some(l)) => return out + &rest[..l],
            (Some(b), _) => {
                out.push_str(&rest[..b]);
                rest = &rest[b + 2..];
                *in_block = true;
            }
            (None, None) => return out + rest,
        }
    }
}

/// `include` resolved against the directory of `from` (`""` for the include root; both
/// `/`-separated, relative to the include root). `None` for an empty, absolute, directory-like,
/// or backslash path, or one that climbs above the root or names the root itself.
fn resolve(from: &str, include: &str) -> Option<String> {
    let last = include.rsplit('/').next().unwrap_or_default();
    if include.starts_with('/') || include.contains('\\') || matches!(last, "" | "." | "..") {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').filter(|p| !p.is_empty()).collect();
    parts.pop();
    for part in include.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use nativeview_codegen::GeneratedFile;

    use super::{Include, MIRROR_INCLUDE, includes, resolve, stale_mirror_files};

    #[test]
    fn follows_quoted_and_nv_includes_outside_comments() {
        let src = "#include <stdint.h>\n  #  include \"api.h\" // x\n#import \"../generated/a.h\"\n\
                   #define X \"y.h\"\n/* #include \"blocked.h\"\n#include <nv/host/hidden.h> */\n\
                   // #include \"line.h\"\n#include <nv/host/utf8.h>\n#include /* c */ \"after.h\"\n";
        assert_eq!(
            includes(src),
            [
                Include::Quoted("api.h".into()),
                Include::Quoted("../generated/a.h".into()),
                Include::Nv("nv/host/utf8.h".into()),
                Include::Quoted("after.h".into()),
            ]
        );
    }

    #[test]
    fn resolves_relative_to_the_includer_or_root_and_rejects_escapes() {
        assert_eq!(
            resolve("nv/host/utf8.h", "api.h").as_deref(),
            Some("nv/host/api.h")
        );
        assert_eq!(
            resolve("nv/generated/nv_abi.generated.h", "../host/api.h").as_deref(),
            Some("nv/host/api.h")
        );
        assert_eq!(
            resolve("nv/host/xxh64.h", "./utf8.h").as_deref(),
            Some("nv/host/utf8.h")
        );
        assert_eq!(
            resolve("", "nv/host/api.h").as_deref(),
            Some("nv/host/api.h")
        );
        assert_eq!(
            resolve("nv/api.h", "../../x.h"),
            None,
            "climbs above the root"
        );
        assert_eq!(resolve("nv/host/api.h", ".."), None, "names a directory");
        assert_eq!(resolve("nv/host/api.h", "."), None, "names a directory");
        assert_eq!(resolve("nv/api.h", "./.."), None, "names the root itself");
        assert_eq!(resolve("nv/host/api.h", ""), None, "empty");
        assert_eq!(resolve("nv/host/api.h", "/etc/passwd"), None, "absolute");
        assert_eq!(resolve("nv/host/api.h", "sub/"), None, "directory");
        assert_eq!(resolve("nv/host/api.h", "..\\..\\x.h"), None, "backslash");
        assert_eq!(resolve("nv/host/api.h", "a\\b.h"), None, "backslash");
    }

    #[test]
    fn a_stray_mirror_header_is_stale_and_fails_check() {
        let root = std::env::temp_dir().join(format!("nv_mirror_stale_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mirror = root.join(MIRROR_INCLUDE);
        std::fs::create_dir_all(mirror.join("nv/host")).expect("create dirs");
        std::fs::create_dir_all(mirror.join("nv/old/empty")).expect("create dirs");
        std::fs::write(mirror.join("nv/host/api.h"), "api\n").expect("write");
        std::fs::write(mirror.join("nv/host/stray.h"), "stray\n").expect("write");
        let files = [GeneratedFile {
            relative_path: format!("{MIRROR_INCLUDE}/nv/host/api.h"),
            content: "api\n".into(),
        }];
        let expected: BTreeSet<PathBuf> =
            files.iter().map(|f| root.join(&f.relative_path)).collect();
        assert_eq!(
            stale_mirror_files(&expected, &root),
            [mirror.join("nv/host/stray.h")]
        );

        let err = crate::write_or_check_generated(&files, &root, true, "regen")
            .expect_err("stray header is drift");
        assert!(err.contains("nv/host/stray.h (stale"), "{err}");

        crate::write_or_check_generated(&files, &root, false, "regen").expect("write removes it");
        assert!(!mirror.join("nv/host/stray.h").exists());
        assert!(
            !mirror.join("nv/old").exists(),
            "empty leftover directories are pruned"
        );
        assert!(mirror.join("nv/host/api.h").is_file());
        crate::write_or_check_generated(&files, &root, true, "regen")
            .expect("clean after the write");
        std::fs::remove_dir_all(&root).expect("clean up");
    }
}
