//! `[INV:module-foreign-leaf-thin]`: keeps the non-Rust code of `packages/modules/<module>/<leaf>/`
//! thin, so core logic stays in Rust `src/` instead of being reimplemented across Swift, ObjC,
//! Java, Kotlin, C++, Dart, TS and shader leaves.
//!
//! Every directory of a module is a leaf, whatever its name (`gtk`, `compose`, `android-fcm`, a
//! directory added tomorrow, foreign files under `src/`), except the documentation, example and
//! test directories in [`NON_LEAF_DIRS`]. Files directly in the module directory count as the leaf
//! `.`. Every file of a leaf has a known extension, so no source language goes uncounted.
//!
//! A leaf without a row is capped at [`MODULE_FOREIGN_LEAF_DEFAULT_CEILING`] production lines. The
//! leaves above it are the shrink-only [`MODULE_FOREIGN_LEAF_LOC_CEILINGS`] table: over its ceiling
//! a leaf fails, more than [`MODULE_FOREIGN_LEAF_SLACK`] below it the ceiling must be lowered, and a
//! row of a leaf at or below the default is stale.

pub mod baseline;

use std::collections::{BTreeMap, BTreeSet};

use super::loc_ratchet::{ceiling_violation, unknown_extensions};
use crate::ratchet::Baseline;
use crate::rust_modules::RustFileKinds;
use crate::source_files::{is_generated_source, is_production_source, is_test_tooling, production_loc};
use crate::{RepoIndex, SourceTree, Violation};

pub use baseline::{ModuleForeignLeafCeiling, MODULE_FOREIGN_LEAF_FILE, MODULE_FOREIGN_LEAF_LOC_CEILINGS};

const TABLE: Baseline = Baseline {
    file: MODULE_FOREIGN_LEAF_FILE,
    constant: "MODULE_FOREIGN_LEAF_LOC_CEILINGS",
    invariant: "[INV:module-foreign-leaf-thin]",
};

const ADVICE: &str = "[INV:module-foreign-leaf-thin] keep core logic in Rust `src/` and the foreign leaf thin";

/// Module directories that are no platform leaf: documentation, example apps and test tooling.
pub const NON_LEAF_DIRS: &[&str] = &["benches", "docs", "example", "examples", "fixtures", "tests"];

/// Production non-Rust LOC ceiling of a leaf without a row.
pub const MODULE_FOREIGN_LEAF_DEFAULT_CEILING: usize = 250;

/// How far below its row's ceiling a leaf may sit before the ceiling must be lowered.
pub const MODULE_FOREIGN_LEAF_SLACK: usize = 50;

/// `(module, leaf directory)`.
pub type Leaf = (String, String);

/// The `(module, leaf)` a non-Rust file belongs to; `None` outside `packages/modules/`, below
/// [`NON_LEAF_DIRS`], `third_party/` or `fixtures/`, and for SwiftPM manifests.
pub fn foreign_leaf_of(rel: &str) -> Option<(&str, &str)> {
    let (module, tail) = rel.strip_prefix("packages/modules/")?.split_once('/')?;
    let (leaf, file) = tail.split_once('/').unwrap_or((".", tail));
    let excluded = rel.ends_with(".rs")
        || NON_LEAF_DIRS.contains(&leaf)
        || file == "Package.swift"
        || file.ends_with("/Package.swift")
        || file.split('/').any(|dir| matches!(dir, "third_party" | "fixtures"));
    (!excluded).then_some((module, leaf))
}

/// Production non-Rust LOC per leaf over `files` read from `source`.
pub fn measure_module_foreign_leaves_in(
    source: &dyn SourceTree,
    rust: &RustFileKinds,
    files: &[String],
) -> BTreeMap<Leaf, usize> {
    let mut totals: BTreeMap<Leaf, usize> = BTreeMap::new();
    for rel in files {
        if let Some((module, leaf)) = foreign_leaf_of(rel)
            && is_production_source(rust, rel)
            && let Some(content) = source.read_text(rel)
        {
            *totals.entry((module.to_string(), leaf.to_string())).or_default() += production_loc(rel, &content);
        }
    }
    totals
}

/// [`measure_module_foreign_leaves_in`] over the tracked files of `idx`.
pub fn measure_module_foreign_leaves(idx: &RepoIndex) -> BTreeMap<Leaf, usize> {
    measure_module_foreign_leaves_in(idx, idx.rust_file_kinds(), &idx.tracked)
}

/// Leaf files (test tooling and generated files aside) with an unclassified extension.
pub fn unknown_leaf_extensions(rust: &RustFileKinds, files: &[String]) -> Vec<Violation> {
    unknown_extensions(
        files
            .iter()
            .filter(|rel| foreign_leaf_of(rel).is_some() && !is_generated_source(rel) && !is_test_tooling(rust, rel)),
    )
}

/// The ratchet over `measured` leaves.
pub fn check_module_foreign_leaf_ceilings(
    ceilings: &[ModuleForeignLeafCeiling],
    measured: &BTreeMap<Leaf, usize>,
) -> Vec<Violation> {
    let default = MODULE_FOREIGN_LEAF_DEFAULT_CEILING;
    let loc_of = |module: &str, leaf: &str| measured.get(&(module.to_string(), leaf.to_string())).copied().unwrap_or(0);
    let keys: Vec<(&str, &str)> = ceilings.iter().map(|&(module, leaf, _)| (module, leaf)).collect();
    let is_live = |&(module, leaf, ceiling): &(&str, &str, usize)| ceiling > default && loc_of(module, leaf) > default;

    let mut v = TABLE.unsorted_or_duplicate(&keys);
    v.extend(TABLE.stale(ceilings, is_live));
    for &(module, leaf, ceiling) in ceilings.iter().filter(|&row| is_live(row)) {
        v.extend(ceiling_violation(
            &format!("packages/modules/{module}/{leaf}"),
            loc_of(module, leaf),
            ceiling,
            MODULE_FOREIGN_LEAF_SLACK,
            &format!("MODULE_FOREIGN_LEAF_LOC_CEILINGS for `({module}, {leaf})`"),
            ADVICE,
        ));
    }
    let listed: BTreeSet<(&str, &str)> = keys.into_iter().collect();
    for ((module, leaf), &loc) in measured {
        if loc > default && !listed.contains(&(module.as_str(), leaf.as_str())) {
            v.push(Violation::new(
                format!("packages/modules/{module}/{leaf}"),
                0,
                format!("({module:?}, {leaf:?}, {loc}),"),
                format!("unlisted foreign module leaf has {loc} production non-Rust LOC (limit {default}): {ADVICE}"),
            ));
        }
    }
    v
}

/// Live `[INV:module-foreign-leaf-thin]` guard over `idx`.
pub fn check_module_foreign_leaf_thin(idx: &RepoIndex) -> Vec<Violation> {
    let mut v = unknown_leaf_extensions(idx.rust_file_kinds(), &idx.tracked);
    v.extend(check_module_foreign_leaf_ceilings(MODULE_FOREIGN_LEAF_LOC_CEILINGS, &measure_module_foreign_leaves(idx)));
    v
}
