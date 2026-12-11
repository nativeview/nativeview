//! Permanent `[INV:wasm-guest-zero-web-sys]` mechanical DAG guard.
//!
//! Verifies via `guppy`'s `CargoSet` resolver for `wasm32-unknown-unknown` with
//! `StandardFeatures::None` (and non-browser feature profiles) that framework crates used by
//! non-browser WASM guests (`nativeview-{ui,i18n,router,timer,http-web,virtual-list,markdown,docs}`)
//! carry zero transitive `wasm-bindgen`, `web-sys`, or `js-sys` edges.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::{FeatureFilter, StandardFeatures};
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;

use crate::Violation;

use super::{platform_spec, rel_manifest};

/// Framework crates that must compile to non-browser `wasm32-unknown-unknown` with zero
/// `wasm-bindgen` / `web-sys` / `js-sys` dependencies when `web-dom` is disabled.
pub const WASM_GUEST_CLEAN_CRATES: &[&str] = &[
    "nativeview-ui",
    "nativeview-i18n",
    "nativeview-router",
    "nativeview-timer",
    "nativeview-http-web",
    "nativeview-virtual-list",
    "nativeview-markdown",
    "nativeview-docs",
];

/// Browser JS/DOM crates forbidden in non-browser `wasm32-unknown-unknown` guest dependency graphs.
pub const BANNED_WASM_GUEST_CRATES: &[&str] = &["wasm-bindgen", "web-sys", "js-sys"];

/// Additional non-browser feature profiles that must also stay free of `BANNED_WASM_GUEST_CRATES`.
const NON_BROWSER_FEATURE_PROFILES: &[(&str, &[&str])] = &[
    (
        "nativeview-ui",
        &["virtual-list", "overlays", "motion", "web-html"],
    ),
    ("nativeview-i18n", &["builtin-fallback"]),
    ("nativeview-virtual-list", &["view"]),
    ("nativeview-markdown", &["highlight-full"]),
];

fn shortest_chain_in_set<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    target_id: &'g PackageId,
    active_ids: &BTreeSet<&'g PackageId>,
) -> Vec<String> {
    let Ok(root_pkg) = graph.metadata(root_id) else {
        return Vec::new();
    };
    let mut visited: BTreeMap<&'g PackageId, Vec<String>> = BTreeMap::new();
    let mut queue: VecDeque<&'g PackageId> = VecDeque::new();
    visited.insert(root_id, vec![root_pkg.name().to_string()]);
    queue.push_back(root_id);

    while let Some(curr_id) = queue.pop_front() {
        let Some(curr_chain) = visited.get(curr_id).cloned() else {
            continue;
        };
        let Ok(curr_pkg) = graph.metadata(curr_id) else {
            continue;
        };
        for link in curr_pkg.direct_links() {
            if !link.normal().is_present() {
                continue;
            }
            let next = link.to();
            if !active_ids.contains(next.id()) || visited.contains_key(next.id()) {
                continue;
            }
            let mut next_chain = curr_chain.clone();
            next_chain.push(next.name().to_string());
            if next.id() == target_id {
                return next_chain;
            }
            visited.insert(next.id(), next_chain);
            queue.push_back(next.id());
        }
    }
    vec![root_pkg.name().to_string()]
}

fn check_profile(
    graph: &PackageGraph,
    pkg_id: &PackageId,
    profile_label: &str,
    extra_features: &[&str],
    violations: &mut Vec<Violation>,
) {
    let fg = graph.feature_graph();
    let Ok(pkg) = graph.metadata(pkg_id) else {
        return;
    };
    let Ok(root_set) = graph.resolve_ids([pkg_id]) else {
        return;
    };
    let initials = if extra_features.is_empty() {
        root_set.to_feature_set(StandardFeatures::None)
    } else {
        let wanted: BTreeSet<&str> = extra_features.iter().copied().collect();
        root_set.to_feature_set(FeatureFilter::new(
            StandardFeatures::None,
            move |feature_id| feature_id.feature().is_some_and(|f| wanted.contains(f)),
        ))
    };

    let features_only = fg.resolve_none();
    let mut opts = CargoOptions::new();
    opts.set_include_dev(false)
        .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
        .set_target_platform(platform_spec("wasm32-unknown-unknown"))
        .set_host_platform(platform_spec("x86_64-unknown-linux-gnu"));

    let Ok(cargo_set) = CargoSet::new(initials, features_only, &opts) else {
        return;
    };
    let active_ids: BTreeSet<&PackageId> = cargo_set
        .target_features()
        .to_package_set()
        .package_ids(DependencyDirection::Forward)
        .collect();

    for &dep_id in &active_ids {
        let Ok(dep) = graph.metadata(dep_id) else {
            continue;
        };
        if BANNED_WASM_GUEST_CRATES.contains(&dep.name()) {
            let chain = shortest_chain_in_set(graph, pkg_id, dep_id, &active_ids);
            violations.push(Violation::new(
                rel_manifest(&pkg),
                1,
                chain.join(" -> "),
                format!(
                    "`{}` ({profile_label}) must have zero `{}` edge on `wasm32-unknown-unknown` ([INV:wasm-guest-zero-web-sys]); gate browser JS/DOM deps behind `feature = \"web-dom\"`",
                    pkg.name(),
                    dep.name()
                ),
            ));
        }
    }
}

/// Enforces `[INV:wasm-guest-zero-web-sys]` across the Cargo workspace graph.
pub fn check_wasm_guest_zero_web_sys(graph: &PackageGraph) -> Vec<Violation> {
    let mut by_name: BTreeMap<&str, &PackageId> = BTreeMap::new();
    for pkg in graph.workspace().iter() {
        by_name.insert(pkg.name(), pkg.id());
    }

    let mut violations = Vec::new();
    for &crate_name in WASM_GUEST_CLEAN_CRATES {
        let Some(&pkg_id) = by_name.get(crate_name) else {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                crate_name,
                format!(
                    "expected workspace crate `{crate_name}` for [INV:wasm-guest-zero-web-sys]"
                ),
            ));
            continue;
        };
        check_profile(graph, pkg_id, "--no-default-features", &[], &mut violations);
    }

    for &(crate_name, feats) in NON_BROWSER_FEATURE_PROFILES {
        if let Some(&pkg_id) = by_name.get(crate_name) {
            let label = format!("--no-default-features --features {}", feats.join(","));
            check_profile(graph, pkg_id, &label, feats, &mut violations);
        }
    }

    violations
}
