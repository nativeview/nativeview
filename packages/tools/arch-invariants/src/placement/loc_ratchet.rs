//! `[INV:backend-prod-loc-ratchet]` and `[INV:host-prod-loc-ratchet]`: production LOC per backend
//! crate and per host / pack (`hosts/*`, `packages/core/host-*`, `packages/packs/*`), every
//! language, counted by [`crate::source_files`]: non-blank lines once comments are stripped; tests,
//! benches, e2e, `#[cfg(test)]` bodies, Gradle scripts and `.generated.` files excluded. Every file
//! extension under a unit is code or a reviewed non-code kind, so a new language cannot go uncounted.
//!
//! A drift alarm, never a target: a unit over its ceiling fails, and a unit more than
//! [`LOC_SLACK`] below its ceiling fails too, so the commit that shrinks it lowers the ceiling.
//! Every unit on disk must have a ceiling and every ceiling a unit; a raised ceiling needs a
//! `Placement-Growth` justification ([`super::growth`]).

use std::collections::BTreeMap;

use crate::rust_modules::RustFileKinds;
use crate::source_files::{is_production_source, production_loc, unknown_ext};
use crate::{RepoIndex, SourceTree, Violation};

/// How far below its ceiling a unit may sit before the ceiling must be lowered.
pub const LOC_SLACK: usize = 250;

/// `(unit directory, production LOC ceiling)`.
pub type LocCeiling = (&'static str, usize);

pub const BACKEND_PROD_LOC: &[LocCeiling] = &[
    ("packages/backends/android", 9_218),
    ("packages/backends/apple", 17_237),
    ("packages/backends/compose", 4_753),
    ("packages/backends/flutter", 6_247),
    ("packages/backends/gtk", 5_737),
    ("packages/backends/headless", 585),
    ("packages/backends/qt", 8_787),
    ("packages/backends/skia", 16_412),
    ("packages/backends/skia-desktop", 10_625),
    ("packages/backends/svg", 4_182),
    ("packages/backends/tui", 13_877),
    ("packages/backends/watchos", 5_946),
    ("packages/backends/web", 25_917),
    ("packages/backends/web-runtime", 6_464),
    ("packages/backends/windows", 6_802),
];

pub const HOST_PROD_LOC: &[LocCeiling] = &[
    ("hosts/android-shell", 283),
    ("hosts/gtk-shell", 282),
    ("hosts/ios-shell", 948),
    ("hosts/macos-shell", 1_301),
    ("hosts/nitro-ui-kit", 130),
    ("hosts/qt-shell", 326),
    ("hosts/rn-kit", 160),
    ("hosts/skia-shell", 1_254),
    ("hosts/tui-shell", 2_199),
    ("hosts/web-kit", 150),
    ("hosts/web-shell", 1_718),
    ("hosts/windows-shell", 804),
    ("packages/core/host-cxx", 17_988),
    ("packages/core/host-dart", 9_827),
    ("packages/core/host-java", 15_478),
    ("packages/core/host-services", 4_415),
    ("packages/core/host-swift", 9_101),
    ("packages/core/host-ts", 8_075),
    ("packages/packs/standard-android", 380),
    ("packages/packs/standard-flutter", 1_283),
    ("packages/packs/standard-swift", 341),
];

/// The unit directories under `parent/` whose name starts with `name_prefix`, from `files`.
pub fn units_in_files(files: &[String], parent: &str, name_prefix: &str) -> Vec<String> {
    let mut units: Vec<String> = files
        .iter()
        .filter_map(|rel| rel.strip_prefix(parent)?.strip_prefix('/'))
        .filter_map(|rest| rest.split_once('/').map(|(dir, _)| dir))
        .filter(|dir| dir.starts_with(name_prefix))
        .map(|dir| format!("{parent}/{dir}"))
        .collect();
    units.sort();
    units.dedup();
    units
}

/// The unit directories under `parent/` whose name starts with `name_prefix`, from tracked files.
pub fn units_under(idx: &RepoIndex, parent: &str, name_prefix: &str) -> Vec<String> {
    units_in_files(&idx.tracked, parent, name_prefix)
}

fn unit_of<'a>(units: &'a [String], rel: &str) -> Option<&'a String> {
    units.iter().find(|u| rel.starts_with(u.as_str()) && rel[u.len()..].starts_with('/'))
}

/// Tracked files under `units` whose extension is neither code nor a reviewed non-code kind.
pub fn unknown_unit_extensions(idx: &RepoIndex, units: &[String]) -> Vec<Violation> {
    unknown_extensions(idx.tracked.iter().filter(|rel| unit_of(units, rel).is_some()))
}

/// `files` whose extension is neither code nor a reviewed non-code kind.
pub fn unknown_extensions<'a>(files: impl Iterator<Item = &'a String>) -> Vec<Violation> {
    files
        .filter_map(|rel| {
            let ext = unknown_ext(rel)?;
            Some(Violation::new(rel, 0, ext, format!("unknown file extension `.{ext}`: add it to source_files::CODE_EXTS (and source_lexer::Lang) when it is source code, else to NON_CODE_EXTS")))
        })
        .collect()
}

/// Production LOC of each unit over `files` read from `source`, across every supported language
/// (Rust via `rust` module kinds; non-Rust languages via `source_files::CODE_EXTS`).
pub fn measure_units_in(
    source: &dyn SourceTree,
    rust: &RustFileKinds,
    files: &[String],
    units: &[String],
) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = units.iter().map(|u| (u.clone(), 0)).collect();
    for rel in files {
        let Some(unit) = unit_of(units, rel) else { continue };
        if !is_production_source(rust, rel) {
            continue;
        }
        let Some(content) = source.read_text(rel) else { continue };
        *out.entry(unit.clone()).or_default() += production_loc(rel, &content);
    }
    out
}

/// Production LOC of each unit, over tracked files read from the working tree.
pub fn measure_units(idx: &RepoIndex, units: &[String]) -> BTreeMap<String, usize> {
    measure_units_in(idx, idx.rust_file_kinds(), &idx.tracked, units)
}

/// Every backend crate directory.
pub fn backend_units(idx: &RepoIndex) -> Vec<String> {
    units_under(idx, "packages/backends", "")
}

/// Every host shell, host runtime, and pack: `hosts/*`, `packages/core/host-*`, and
/// `packages/packs/*`.
pub fn host_units(idx: &RepoIndex) -> Vec<String> {
    let mut units = units_under(idx, "hosts", "");
    units.extend(units_under(idx, "packages/core", "host-"));
    units.extend(units_under(idx, "packages/packs", ""));
    units
}

/// What to do about a unit over its ceiling.
const UNIT_ADVICE: &str = "move capability logic into a module leaf or core";

/// One ceiling: over it fails with `advice`; more than `slack` under it fails until `what` is
/// lowered.
pub fn ceiling_violation(at: &str, loc: usize, ceiling: usize, slack: usize, what: &str, advice: &str) -> Option<Violation> {
    if loc > ceiling {
        Some(Violation::new(
            at,
            0,
            format!("{loc} production LOC > ceiling {ceiling}"),
            format!("production LOC grew past its ceiling: {advice}, or raise the ceiling with a `Placement-Growth` commit trailer"),
        ))
    } else if loc + slack < ceiling {
        Some(Violation::new(
            at,
            0,
            format!("{loc} production LOC, ceiling {ceiling}"),
            format!("more than {slack} LOC below its ceiling: lower {what} to {loc} in the same commit"),
        ))
    } else {
        None
    }
}

/// The ratchet over `measured` (`unit → LOC`).
pub fn check_loc_ceilings(
    table_name: &str,
    ceilings: &[LocCeiling],
    measured: &BTreeMap<String, usize>,
) -> Vec<Violation> {
    let mut v = Vec::new();
    for &(unit, ceiling) in ceilings {
        let Some(&loc) = measured.get(unit) else {
            v.push(Violation::new(unit, 0, "", format!("stale {table_name} entry: the unit is gone, delete it")));
            continue;
        };
        v.extend(ceiling_violation(unit, loc, ceiling, LOC_SLACK, &format!("{table_name} for this unit"), UNIT_ADVICE));
    }
    for (unit, loc) in measured {
        if !ceilings.iter().any(|&(u, _)| u == unit) {
            v.push(Violation::new(unit, 0, format!("{loc} production LOC"), format!("unit has no {table_name} ceiling: add (\"{unit}\", {loc})")));
        }
    }
    v
}
