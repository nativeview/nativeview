//! The portable C core runtime (headers and shared C / Objective-C sources) that module and backend
//! OS cores compile against, collected from `packages/core/host-cxx`.
//!
//! It is the transitive closure of [`ROOTS`] over `#include`/`#import "relative"` and `<nv/...>`
//! directives: generated headers are rendered by this crate, hand-written files are read from the
//! checkout. `nativeview-module-build` collects it in its `build.rs`, so a fresh clone or a Cargo
//! `git` dependency builds without a codegen step; `cargo xtask codegen abi` writes the same files
//! into that crate for its crates.io package, which has no `host-cxx` beside it.

use std::collections::BTreeSet;
use std::path::Path;

use crate::GeneratedFile;
use crate::abi::generate_abi_files;
use crate::error::CodegenError;

/// Where the core C runtime lives in a checkout.
const HOST_ROOT: &str = "packages/core/host-cxx";
/// Shared pure-C11 module headers outside `packages/core/host-cxx` that module OS cores include
/// via `<nv/...>` (`(checkout_rel_path, runtime_rel_path)`).
const EXTRA_CHECKOUT_HEADERS: &[(&str, &str)] = &[(
    "cxx/include/nv/os_modules/win_display_layout.h",
    "include/nv/os_modules/win_display_layout.h",
)];
/// The subtrees of [`HOST_ROOT`] the closure may contain: `<nv/...>` resolves below `include`.
pub const CORE_C_RUNTIME_DIRS: &[&str] = &["include", "apple"];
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

/// Every file of the core C runtime, its path relative to `packages/core/host-cxx` (below one of
/// [`CORE_C_RUNTIME_DIRS`]), sorted. `checkout` is the root of a NativeView checkout.
///
/// # Errors
///
/// A header that cannot be rendered or read, or an include that leaves the runtime's directories.
pub fn core_c_runtime_files(checkout: &Path) -> Result<Vec<GeneratedFile>, CodegenError> {
    collect(&generate_abi_files()?, checkout).map_err(CodegenError::Validation)
}

fn collect(generated: &[GeneratedFile], checkout: &Path) -> Result<Vec<GeneratedFile>, String> {
    let host_root = checkout
        .join(HOST_ROOT)
        .canonicalize()
        .map_err(|e| format!("core C runtime: {HOST_ROOT}: {e}"))?;
    let mut queue: Vec<String> = ROOTS.iter().map(|&r| r.to_owned()).collect();
    let mut seen = BTreeSet::new();
    let mut files = Vec::new();
    while let Some(rel) = queue.pop() {
        if !seen.insert(rel.clone()) {
            continue;
        }
        let source = format!("{HOST_ROOT}/{rel}");
        let content = match generated.iter().find(|f| f.relative_path == source) {
            Some(file) => file.content.clone(),
            None => read_inside(&host_root, &rel)
                .map_err(|e| format!("core C runtime: {source}: {e}"))?,
        };
        for include in includes(&content) {
            let target = match include {
                Include::Quoted(ref path) => resolve(&rel, path),
                Include::Nv(ref path) => resolve("", path).map(|p| format!("include/{p}")),
            }
            .filter(|t| CORE_C_RUNTIME_DIRS.iter().any(|d| t.split('/').next() == Some(*d)));
            queue.push(target.ok_or_else(|| {
                format!(
                    "core C runtime: {include:?} in {source} does not name a file in {HOST_ROOT}/{{{}}}",
                    CORE_C_RUNTIME_DIRS.join(",")
                )
            })?);
        }
        files.push(GeneratedFile {
            relative_path: rel,
            content,
        });
    }
    let checkout_canon = checkout
        .canonicalize()
        .map_err(|e| format!("core C runtime: {}: {e}", checkout.display()))?;
    for &(checkout_rel, runtime_rel) in EXTRA_CHECKOUT_HEADERS {
        if !seen.insert(runtime_rel.to_owned()) {
            continue;
        }
        let content = read_inside(&checkout_canon, checkout_rel)
            .map_err(|e| format!("core C runtime: {checkout_rel}: {e}"))?;
        files.push(GeneratedFile {
            relative_path: runtime_rel.to_owned(),
            content,
        });
    }
    files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(files)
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

/// One `#include` directive the closure follows.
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
    use std::path::Path;

    use super::{Include, core_c_runtime_files, includes, resolve};

    #[test]
    fn the_checkout_yields_generated_and_hand_written_files() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let files = core_c_runtime_files(&checkout).expect("core C runtime");
        let paths: Vec<&str> = files.iter().map(|f| f.relative_path.as_str()).collect();
        for path in [
            "apple/fast_launch.m",
            "include/nv/generated/nv_abi.generated.h",
            "include/nv/generated/nv_runtime_abi.generated.h",
            "include/nv/generated/nv_wire_c11.generated.h",
            "include/nv/host/api.h",
            "include/nv/host/platform/apple_foundation.h",
            "include/nv/os_modules/win_display_layout.h",
        ] {
            assert!(paths.contains(&path), "{path} is missing from {paths:?}");
        }
        assert!(paths.is_sorted());
        assert!(files.iter().all(|f| !f.content.is_empty()));
    }

    #[test]
    fn a_directory_that_is_no_checkout_is_an_error() {
        let err = core_c_runtime_files(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap_err();
        assert!(err.to_string().contains("packages/core/host-cxx"), "{err}");
    }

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
}
