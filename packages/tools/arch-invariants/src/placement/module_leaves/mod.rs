//! `[INV:module-foreign-leaf-thin]`: keeps foreign-language platform leaves under
//! `packages/modules/<module>/<platform>/` thin so core logic stays in Rust `src/` instead of
//! being reimplemented across Swift/ObjC/Java/Kotlin/C++/Dart/TS leaves.
//!
//! Any unlisted `(<module>, <platform>)` leaf is capped at [`MODULE_FOREIGN_LEAF_DEFAULT_CEILING`]
//! (250) production non-Rust LOC. Existing leaves above 250 LOC are tracked in the shrink-only
//! [`MODULE_FOREIGN_LEAF_LOC_CEILINGS`] ratchet table registered in `placement::growth::RATCHET_TABLES`.
//! Dropping a leaf to `<= 250` LOC or deleting it fails immediately as a stale ceiling until its
//! row is removed.

pub mod baseline;

use std::collections::{BTreeMap, BTreeSet};

use crate::rust_modules::RustFileKinds;
use crate::source_files::{is_production_source, production_loc};
use crate::{RepoIndex, SourceTree, Violation};

pub use baseline::{
    ModuleForeignLeafCeiling, MODULE_FOREIGN_LEAF_FILE, MODULE_FOREIGN_LEAF_LOC_CEILINGS,
};

/// Foreign-language platform leaf directories governed by `[INV:module-foreign-leaf-thin]`.
pub const FOREIGN_LEAF_PLATFORMS: &[&str] = &[
    "apple",
    "android",
    "cxx",
    "flutter",
    "dart",
    "web",
    "windows",
    "linux",
];

/// Hard default production non-Rust LOC ceiling for any new or unlisted `(<module>, <platform>)`
/// leaf.
pub const MODULE_FOREIGN_LEAF_DEFAULT_CEILING: usize = 250;

/// How far below an explicit `> 250` ceiling a leaf may sit before the ceiling must be lowered.
/// Dropping to `<= MODULE_FOREIGN_LEAF_DEFAULT_CEILING` ALWAYS fails immediately as stale.
pub const MODULE_FOREIGN_LEAF_SLACK: usize = 50;

/// Returns `Some((module, platform))` when `rel` is a non-Rust file under
/// `packages/modules/<module>/<platform>/` for one of [`FOREIGN_LEAF_PLATFORMS`], excluding
/// `third_party/` and `fixtures/` subtrees.
pub fn foreign_leaf_of(rel: &str) -> Option<(&str, &str)> {
    let rest = rel.strip_prefix("packages/modules/")?;
    let (module, after_module) = rest.split_once('/')?;
    let (platform, tail) = after_module.split_once('/')?;
    if module.is_empty() || !FOREIGN_LEAF_PLATFORMS.contains(&platform) {
        return None;
    }
    if rel.ends_with(".rs") {
        return None;
    }
    if tail
        .split('/')
        .any(|seg| matches!(seg, "third_party" | "fixtures"))
    {
        return None;
    }
    Some((module, platform))
}

/// Sums non-Rust production LOC per `(<module>, <platform>)` across `files` read from `source`.
pub fn measure_module_foreign_leaves_in(
    source: &dyn SourceTree,
    rust: &RustFileKinds,
    files: &[String],
) -> BTreeMap<(String, String), usize> {
    let mut totals: BTreeMap<(String, String), usize> = BTreeMap::new();
    for rel in files {
        let Some((module, platform)) = foreign_leaf_of(rel) else {
            continue;
        };
        if !is_production_source(rust, rel) {
            continue;
        }
        let Some(content) = source.read_text(rel) else {
            continue;
        };
        let loc = production_loc(rel, &content);
        *totals
            .entry((module.to_string(), platform.to_string()))
            .or_default() += loc;
    }
    totals
}

/// Sums non-Rust production LOC per `(<module>, <platform>)` across tracked repository files.
pub fn measure_module_foreign_leaves(idx: &RepoIndex) -> BTreeMap<(String, String), usize> {
    measure_module_foreign_leaves_in(idx, idx.rust_file_kinds(), &idx.tracked)
}

/// Pure `[INV:module-foreign-leaf-thin]` checker over measured `(<module>, <platform>) -> LOC`
/// totals and a shrink-only ceiling table.
pub fn check_module_foreign_leaf_ceilings(
    ceilings: &[ModuleForeignLeafCeiling],
    measured: &BTreeMap<(String, String), usize>,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();

    for pair in ceilings.windows(2) {
        let a = (pair[0].0, pair[0].1);
        let b = (pair[1].0, pair[1].1);
        if a > b {
            violations.push(Violation::new(
                MODULE_FOREIGN_LEAF_FILE,
                0,
                format!("({}, {}) > ({}, {})", a.0, a.1, b.0, b.1),
                "MODULE_FOREIGN_LEAF_LOC_CEILINGS must stay sorted alphabetically by (module, platform) ([INV:module-foreign-leaf-thin])",
            ));
        }
    }

    for &(module, platform, ceiling) in ceilings {
        let key = (module, platform);
        if !seen.insert(key) {
            violations.push(Violation::new(
                MODULE_FOREIGN_LEAF_FILE,
                0,
                format!("{module}/{platform}"),
                format!(
                    "duplicate MODULE_FOREIGN_LEAF_LOC_CEILINGS entry `({module}, {platform})` ([INV:module-foreign-leaf-thin])"
                ),
            ));
            continue;
        }
        if ceiling <= MODULE_FOREIGN_LEAF_DEFAULT_CEILING {
            violations.push(Violation::new(
                MODULE_FOREIGN_LEAF_FILE,
                0,
                format!("({module:?}, {platform:?}, {ceiling})"),
                format!(
                    "stale MODULE_FOREIGN_LEAF_LOC_CEILINGS entry `({module}, {platform})`: ceiling {ceiling} <= default {MODULE_FOREIGN_LEAF_DEFAULT_CEILING}; delete this row ([INV:module-foreign-leaf-thin])"
                ),
            ));
            continue;
        }
        let unit = format!("packages/modules/{module}/{platform}");
        let loc = measured
            .get(&(module.to_string(), platform.to_string()))
            .copied()
            .unwrap_or(0);
        if loc <= MODULE_FOREIGN_LEAF_DEFAULT_CEILING {
            violations.push(Violation::new(
                unit,
                0,
                format!("{loc} production non-Rust LOC (ceiling {ceiling})"),
                format!(
                    "stale MODULE_FOREIGN_LEAF_LOC_CEILINGS entry `({module}, {platform})`: leaf is now {loc} <= {MODULE_FOREIGN_LEAF_DEFAULT_CEILING} LOC (or gone); delete this row ([INV:module-foreign-leaf-thin])"
                ),
            ));
        } else if loc > ceiling {
            violations.push(Violation::new(
                unit,
                0,
                format!("{loc} production non-Rust LOC > ceiling {ceiling}"),
                "foreign module leaf production non-Rust LOC grew past its ceiling: move logic into Rust `src/` or justify with a `Placement-Growth` trailer ([INV:module-foreign-leaf-thin])",
            ));
        } else if loc + MODULE_FOREIGN_LEAF_SLACK < ceiling {
            violations.push(Violation::new(
                unit,
                0,
                format!("{loc} production non-Rust LOC, ceiling {ceiling}"),
                format!(
                    "more than {MODULE_FOREIGN_LEAF_SLACK} LOC below its ceiling: lower MODULE_FOREIGN_LEAF_LOC_CEILINGS for `({module}, {platform})` to {loc} in the same commit ([INV:module-foreign-leaf-thin])"
                ),
            ));
        }
    }

    for ((module, platform), &loc) in measured {
        if loc > MODULE_FOREIGN_LEAF_DEFAULT_CEILING
            && !seen.contains(&(module.as_str(), platform.as_str()))
        {
            violations.push(Violation::new(
                format!("packages/modules/{module}/{platform}"),
                0,
                format!("{loc} production non-Rust LOC > default {MODULE_FOREIGN_LEAF_DEFAULT_CEILING}"),
                format!(
                    "unlisted foreign module leaf `({module}, {platform})` has {loc} production non-Rust LOC (limit {MODULE_FOREIGN_LEAF_DEFAULT_CEILING}); keep core logic in Rust `src/` and keep foreign platform leaves thin ([INV:module-foreign-leaf-thin])"
                ),
            ));
        }
    }

    violations
}

/// Live `[INV:module-foreign-leaf-thin]` guard over `idx`.
pub fn check_module_foreign_leaf_thin(idx: &RepoIndex) -> Vec<Violation> {
    let measured = measure_module_foreign_leaves(idx);
    check_module_foreign_leaf_ceilings(MODULE_FOREIGN_LEAF_LOC_CEILINGS, &measured)
}
