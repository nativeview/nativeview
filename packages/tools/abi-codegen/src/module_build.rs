//! The portable C11 core runtime headers mirrored into `nativeview-module-build`'s `include/`
//! (`nativeview_module_build::core_include_dir`).
//!
//! Module `build.rs` scripts compile their OS cores against that directory, so a publishable
//! module crate never reaches outside its crate root ([INV:publish-closure-clean]) and the headers
//! ship to crates.io with the build helper. The mirror is the transitive quoted-`#include` closure
//! of [`ROOTS`] in `packages/core/host-cxx/include`, byte-identical to it: generated headers come
//! from this run's output, hand-written ones from the checkout.

use std::collections::BTreeSet;
use std::path::Path;

use nativeview_codegen::GeneratedFile;

const HOST_INCLUDE: &str = "packages/core/host-cxx/include";
const MIRROR_INCLUDE: &str = "packages/tools/module-build/include";
/// Headers a module OS core includes directly (as `<nv/...>`).
const ROOTS: &[&str] = &[
    "nv/generated/nv_abi.generated.h",
    "nv/generated/nv_wire_c11.generated.h",
    "nv/host/xxh64.h",
];

/// The mirror files of [`ROOTS`] and everything they include, given the `generated` host files.
pub(crate) fn core_header_mirror(
    generated: &[GeneratedFile],
    checkout: &Path,
) -> Result<Vec<GeneratedFile>, String> {
    let mut queue: Vec<String> = ROOTS.iter().map(|&r| r.to_owned()).collect();
    let mut seen = BTreeSet::new();
    let mut mirror = Vec::new();
    while let Some(rel) = queue.pop() {
        if !seen.insert(rel.clone()) {
            continue;
        }
        let source = format!("{HOST_INCLUDE}/{rel}");
        let content = match generated.iter().find(|f| f.relative_path == source) {
            Some(file) => file.content.clone(),
            None => std::fs::read_to_string(checkout.join(&source))
                .map_err(|e| format!("core header mirror: read {source}: {e}"))?
                .replace("\r\n", "\n"),
        };
        for include in quoted_includes(&content) {
            queue.push(resolve(&rel, include).ok_or_else(|| {
                format!("core header mirror: `#include \"{include}\"` in {source} leaves {HOST_INCLUDE}")
            })?);
        }
        mirror.push(GeneratedFile { relative_path: format!("{MIRROR_INCLUDE}/{rel}"), content });
    }
    mirror.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(mirror)
}

/// The targets of every `#include "..."` directive in `source`.
fn quoted_includes(source: &str) -> impl Iterator<Item = &str> {
    source.lines().filter_map(|line| {
        let rest = line.trim_start().strip_prefix('#')?.trim_start().strip_prefix("include")?;
        let rest = rest.trim_start().strip_prefix('"')?;
        rest.split_once('"').map(|(target, _)| target)
    })
}

/// `include` resolved against the directory of `from` (both `/`-separated, relative to the
/// include root); `None` when it climbs above the root.
fn resolve(from: &str, include: &str) -> Option<String> {
    let mut parts: Vec<&str> = from.split('/').collect();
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
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::{quoted_includes, resolve};

    #[test]
    fn follows_quoted_includes_only() {
        let src = "#include <stdint.h>\n  #  include \"api.h\" // x\n#include \"../generated/a.h\"\n#define X \"y.h\"\n";
        assert_eq!(quoted_includes(src).collect::<Vec<_>>(), ["api.h", "../generated/a.h"]);
    }

    #[test]
    fn resolves_relative_to_the_includer_and_rejects_escapes() {
        assert_eq!(resolve("nv/host/utf8.h", "api.h").as_deref(), Some("nv/host/api.h"));
        assert_eq!(
            resolve("nv/generated/nv_abi.generated.h", "../host/api.h").as_deref(),
            Some("nv/host/api.h")
        );
        assert_eq!(resolve("nv/host/xxh64.h", "./utf8.h").as_deref(), Some("nv/host/utf8.h"));
        assert_eq!(resolve("nv/api.h", "../../x.h"), None);
    }
}
