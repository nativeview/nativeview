//! `[INV:backend-prod-loc-ratchet]` and `[INV:host-prod-loc-ratchet]`: production LOC per backend
//! crate and per host (`hosts/*`, `packages/core/host-*`), every language, counted by
//! [`crate::source_files`] (tests, benches, e2e, `#[cfg(test)]` bodies and `.generated.` files
//! excluded).
//!
//! A drift alarm, never a target: a unit over its ceiling fails, and a unit more than
//! [`LOC_SLACK`] below its ceiling fails too, so the commit that shrinks it lowers the ceiling.
//! Every unit on disk must have a ceiling and every ceiling a unit.

use std::collections::BTreeMap;

use crate::source_files::{is_production_source, production_loc};
use crate::{RepoIndex, Violation};

/// How far below its ceiling a unit may sit before the ceiling must be lowered.
pub const LOC_SLACK: usize = 250;

/// `(unit directory, production LOC ceiling)`.
pub type LocCeiling = (&'static str, usize);

pub const BACKEND_PROD_LOC: &[LocCeiling] = &[
    ("packages/backends/headless", 605),
    ("packages/backends/skia", 26_911),
    ("packages/backends/web", 18_675),
];

pub const HOST_PROD_LOC: &[LocCeiling] = &[
    ("hosts/android-shell", 4_850),
    ("hosts/apple-common", 7_609),
    ("hosts/compose-kit", 3_032),
    ("hosts/flutter-plugin", 4_113),
    ("hosts/gtk-shell", 4_664),
    ("hosts/ios-shell", 1_225),
    ("hosts/macos-shell", 1_702),
    ("hosts/qt-shell", 7_825),
    ("hosts/skia-shell", 10_473),
    ("hosts/swiftui-kit", 10_068),
    ("hosts/web-shell", 10_193),
    ("hosts/windows-shell", 6_418),
    ("packages/core/host-android", 564),
    ("packages/core/host-cxx", 9_263),
    ("packages/core/host-dart", 6_516),
    ("packages/core/host-java", 7_303),
    ("packages/core/host-services", 4_903),
    ("packages/core/host-swift", 3_888),
    ("packages/core/host-ts", 4_501),
];

/// The unit directories under `parent/` whose name starts with `name_prefix`, from tracked files.
pub fn units_under(idx: &RepoIndex, parent: &str, name_prefix: &str) -> Vec<String> {
    let mut units: Vec<String> = idx
        .tracked
        .iter()
        .filter_map(|rel| rel.strip_prefix(parent)?.strip_prefix('/'))
        .filter_map(|rest| rest.split_once('/').map(|(dir, _)| dir))
        .filter(|dir| dir.starts_with(name_prefix))
        .map(|dir| format!("{parent}/{dir}"))
        .collect();
    units.dedup();
    units
}

/// Production LOC of each unit, over tracked files read from the working tree.
pub fn measure_units(idx: &RepoIndex, units: &[String]) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = units.iter().map(|u| (u.clone(), 0)).collect();
    for rel in &idx.tracked {
        if !is_production_source(rel) {
            continue;
        }
        let Some(unit) = units.iter().find(|u| rel.starts_with(u.as_str()) && rel[u.len()..].starts_with('/')) else {
            continue;
        };
        let Some(content) = idx.read_text(rel) else { continue };
        *out.entry(unit.clone()).or_default() += production_loc(rel, &content);
    }
    out
}

/// Every backend crate directory.
pub fn backend_units(idx: &RepoIndex) -> Vec<String> {
    units_under(idx, "packages/backends", "")
}

/// Every host: `hosts/*` and `packages/core/host-*`.
pub fn host_units(idx: &RepoIndex) -> Vec<String> {
    let mut units = units_under(idx, "hosts", "");
    units.extend(units_under(idx, "packages/core", "host-"));
    units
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
        if loc > ceiling {
            v.push(Violation::new(
                unit,
                0,
                format!("{loc} production LOC > ceiling {ceiling}"),
                "production LOC grew past its ceiling: move capability logic into a module leaf or core, or justify raising the ceiling in the commit body",
            ));
        } else if loc + LOC_SLACK < ceiling {
            v.push(Violation::new(
                unit,
                0,
                format!("{loc} production LOC, ceiling {ceiling}"),
                format!("more than {LOC_SLACK} LOC below its ceiling: lower {table_name} for this unit to {loc} in the same commit"),
            ));
        }
    }
    for (unit, loc) in measured {
        if !ceilings.iter().any(|&(u, _)| u == unit) {
            v.push(Violation::new(unit, 0, format!("{loc} production LOC"), format!("unit has no {table_name} ceiling: add (\"{unit}\", {loc})")));
        }
    }
    v
}
