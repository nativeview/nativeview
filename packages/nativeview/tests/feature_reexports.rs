//! Every feature that switches a re-export on must also enable the crate it re-exports.
//!
//! Default builds hide a missing `dep:` entry, because another feature enables the crate. It only
//! fails for an app that turns the default features off.

#![cfg(not(target_arch = "wasm32"))]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const MODULES: &str = include_str!("../src/modules.rs");

/// Quoted strings in `text`.
fn quoted(text: &str) -> impl Iterator<Item = &str> {
    text.split('"').skip(1).step_by(2)
}

/// The `[features]` table: feature to its entries.
fn features(manifest: &str) -> BTreeMap<&str, Vec<&str>> {
    let table = manifest.split("\n[features]\n").nth(1).expect("[features]");
    let table = table.split("\n[").next().expect("features table");
    let mut out = BTreeMap::new();
    let mut rest = table;
    while let Some(at) = rest.find(" = [") {
        let name = rest[..at].lines().last().expect("feature name").trim();
        let body = &rest[at + 4..];
        let end = body.find(']').expect("closed list");
        out.insert(name, quoted(&body[..end]).collect());
        rest = &body[end..];
    }
    out
}

/// Crates `feature` enables, directly or through other features.
fn enabled<'a>(
    feature: &'a str,
    table: &BTreeMap<&'a str, Vec<&'a str>>,
    seen: &mut BTreeSet<&'a str>,
    out: &mut BTreeSet<&'a str>,
) {
    if !seen.insert(feature) {
        return;
    }
    for entry in table.get(feature).into_iter().flatten() {
        if let Some(krate) = entry.strip_prefix("dep:") {
            out.insert(krate);
        } else if let Some((krate, _)) = entry.split_once('/') {
            if !krate.ends_with('?') {
                out.insert(krate);
            }
        } else {
            enabled(entry, table, seen, out);
        }
    }
}

#[test]
fn a_feature_enables_every_crate_it_reexports() {
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .expect("read Cargo.toml");
    let table = features(&manifest);
    let mut checked = 0;
    let mut missing = Vec::new();
    for item in MODULES.split("#[cfg(").skip(1) {
        let Some((gate, tail)) = item.split_once(")]\n") else {
            continue;
        };
        let Some(krate) = tail
            .strip_prefix("pub use ")
            .and_then(|t| t.split([' ', ';', ':']).next())
        else {
            continue;
        };
        if gate.contains("all(") || gate.contains("not(") {
            continue;
        }
        let krate = krate.replace('_', "-");
        if !manifest.contains(&format!("\n{krate} = {{")) {
            continue;
        }
        for feature in quoted(gate) {
            let (mut seen, mut crates) = (BTreeSet::new(), BTreeSet::new());
            enabled(feature, &table, &mut seen, &mut crates);
            checked += 1;
            if !crates.contains(krate.as_str()) {
                missing.push(format!(
                    "feature `{feature}` re-exports {krate} without enabling it"
                ));
            }
        }
    }
    assert!(checked > 50, "the re-exports were found: {checked}");
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
