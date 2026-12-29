//! Shared `wasm32-unknown-unknown` `guppy` `CargoSet` resolution and dependency-ban helpers
//! used by `[INV:wasm-guest-zero-web-sys]`, `[INV:web-no-taffy]`, `[INV:web-client-no-ssr]`,
//! `[INV:core-view-minimal-deps]`, and `[INV:ui-minimal-deps]`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::{FeatureFilter, FeatureFilterFn, FeatureLabel};
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;

use crate::Violation;

use super::{platform_spec, rel_manifest};

pub(crate) fn workspace_by_name(graph: &PackageGraph) -> BTreeMap<&str, &PackageId> {
    graph.workspace().iter().map(|pkg| (pkg.name(), pkg.id())).collect()
}

pub(crate) fn require_crate<'g>(
    by_name: &BTreeMap<&str, &'g PackageId>,
    crate_name: &str,
    inv_tag: &str,
    violations: &mut Vec<Violation>,
) -> Option<&'g PackageId> {
    if let Some(&pkg_id) = by_name.get(crate_name) {
        Some(pkg_id)
    } else {
        violations.push(Violation::new(
            "Cargo.toml",
            1,
            crate_name,
            format!("expected workspace crate `{crate_name}` for {inv_tag}"),
        ));
        None
    }
}

pub(crate) fn named_features_filter<'g>(
    feature_names: &'static [&'static str],
) -> impl FeatureFilter<'g> {
    FeatureFilterFn::new(move |_, feature_id| match feature_id.label() {
        FeatureLabel::Base => true,
        FeatureLabel::Named(name) => feature_names.contains(&name),
        FeatureLabel::OptionalDependency(_) => false,
    })
}

pub(crate) fn require_named_features(
    graph: &PackageGraph,
    pkg_id: &PackageId,
    feature_names: &[&str],
    inv_tag: &str,
    violations: &mut Vec<Violation>,
) -> bool {
    let pkg = match graph.metadata(pkg_id) {
        Ok(pkg) => pkg,
        Err(err) => {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                pkg_id.repr(),
                format!("failed to read package metadata for `{}` in {inv_tag}: {err}", pkg_id.repr()),
            ));
            return false;
        }
    };
    let manifest = rel_manifest(&pkg);
    let known: BTreeSet<&str> = pkg.named_features().collect();
    let mut all_present = true;
    for &feat in feature_names {
        if !known.contains(feat) {
            all_present = false;
            violations.push(Violation::new(
                manifest.clone(),
                1,
                feat,
                format!(
                    "expected named feature `{feat}` on `{}` in {inv_tag}; update the guard if the feature was renamed or removed",
                    pkg.name()
                ),
            ));
        }
    }
    all_present
}

pub(crate) fn shortest_chain_in_set<'g>(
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

pub(crate) fn resolve_wasm32_cargo_set<'g>(
    graph: &'g PackageGraph,
    pkg_id: &'g PackageId,
    profile_label: &str,
    inv_tag: &str,
    filter: impl FeatureFilter<'g>,
    violations: &mut Vec<Violation>,
) -> Option<(String, String, CargoSet<'g>)> {
    let fg = graph.feature_graph();
    let pkg = match graph.metadata(pkg_id) {
        Ok(pkg) => pkg,
        Err(err) => {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                pkg_id.repr(),
                format!(
                    "failed to read package metadata for `{}` ({profile_label}) in {inv_tag}: {err}",
                    pkg_id.repr()
                ),
            ));
            return None;
        }
    };
    let manifest = rel_manifest(&pkg);
    let root_set = match graph.resolve_ids([pkg_id]) {
        Ok(set) => set,
        Err(err) => {
            violations.push(Violation::new(
                manifest,
                1,
                pkg.name(),
                format!(
                    "failed to resolve root package `{}` ({profile_label}) in {inv_tag}: {err}",
                    pkg.name()
                ),
            ));
            return None;
        }
    };
    let initials = root_set.to_feature_set(filter);
    let features_only = fg.resolve_none();
    let mut opts = CargoOptions::new();
    opts.set_include_dev(false)
        .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
        .set_target_platform(platform_spec("wasm32-unknown-unknown"))
        .set_host_platform(platform_spec("x86_64-unknown-linux-gnu"));

    match CargoSet::new(initials, features_only, &opts) {
        Ok(set) => Some((pkg.name().to_string(), manifest, set)),
        Err(err) => {
            violations.push(Violation::new(
                manifest,
                1,
                pkg.name(),
                format!(
                    "CargoSet resolution failed for `{}` ({profile_label}) on `wasm32-unknown-unknown` in {inv_tag}: {err}",
                    pkg.name()
                ),
            ));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_wasm_profile_bans<'g>(
    graph: &'g PackageGraph,
    pkg_id: &'g PackageId,
    profile_label: &str,
    inv_tag: &str,
    banned: &[&str],
    filter: impl FeatureFilter<'g>,
    reason: impl Fn(&str, &str) -> String,
    violations: &mut Vec<Violation>,
) {
    let Some((pkg_name, manifest, cargo_set)) =
        resolve_wasm32_cargo_set(graph, pkg_id, profile_label, inv_tag, filter, violations)
    else {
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
        if banned.contains(&dep.name()) {
            let chain = shortest_chain_in_set(graph, pkg_id, dep_id, &active_ids);
            violations.push(Violation::new(
                manifest.clone(),
                1,
                chain.join(" -> "),
                reason(&pkg_name, dep.name()),
            ));
        }
    }
}
