//! `[INV:core-generated-core-only]`: the generated directories of the core host runtimes
//! (`packages/core/host-*`) hold core outputs only. Every module-owned `nv codegen abi` output (table
//! mirrors, shared value sets, module C ABI headers, flat-op codec decoders) lands in its own
//! `packages/modules/<cap>/` leaf, and no file named like one sits in a core generated directory
//! (e.g. a leftover of an output that moved out of core).

use std::path::Path;

use crate::Violation;

/// The generated directories of the core host runtimes (`nv codegen abi` core outputs).
pub const CORE_GENERATED_DIRS: &[&str] = &[
    "packages/core/host-cxx/include/nv/generated",
    "packages/core/host-dart/lib",
    "packages/core/host-dart/lib/src/generated",
    "packages/core/host-java/src/main/java/io/github/nativeview/host/generated",
    "packages/core/host-swift/Sources/NativeViewHost",
    "packages/core/host-ts/src/generated",
];

/// Root every module-owned output must land under.
pub const MODULES_ROOT: &str = "packages/modules/";

/// Module-owned outputs (`module_paths`, repository-relative) that land outside
/// `packages/modules/<cap>/`.
pub fn check_module_outputs<'a>(module_paths: impl IntoIterator<Item = &'a str>) -> Vec<Violation> {
    module_paths
        .into_iter()
        .filter(|path| {
            path.strip_prefix(MODULES_ROOT)
                .and_then(|rest| rest.split_once('/'))
                .is_none_or(|(cap, rest)| cap.is_empty() || rest.is_empty())
        })
        .map(|path| {
            Violation::new(
                path,
                0,
                path,
                "module-owned generated output outside packages/modules/<cap>/ ([INV:core-generated-core-only]); \
                 emit it into the owning module's language leaf",
            )
        })
        .collect()
}

/// Files under `root`'s [`CORE_GENERATED_DIRS`] named like a module-owned output (`module_paths`).
pub fn scan_core_generated_dirs<'a>(root: &Path, module_paths: impl IntoIterator<Item = &'a str>) -> Vec<Violation> {
    let module_names: std::collections::BTreeSet<&str> =
        module_paths.into_iter().filter_map(|p| p.rsplit('/').next()).collect();
    let mut out = Vec::new();
    for dir in CORE_GENERATED_DIRS {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else { continue };
        for name in entries.flatten().filter_map(|e| e.file_name().into_string().ok()) {
            if module_names.contains(name.as_str()) {
                let rel = format!("{dir}/{name}");
                out.push(Violation::new(
                    &rel,
                    0,
                    &rel,
                    "module-owned generated output in a core host generated dir ([INV:core-generated-core-only]); \
                     run `cargo xtask codegen abi` to remove the leftover",
                ));
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}
