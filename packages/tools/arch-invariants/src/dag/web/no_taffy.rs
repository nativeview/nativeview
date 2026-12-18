//! Permanent `[INV:web-no-taffy]` mechanical DAG guard.
//!
//! Verifies via `guppy`'s `CargoSet` resolver for `wasm32-unknown-unknown` (normal edges,
//! `include_dev = false`) that `nativeview-layout` keeps `taffy` opt-in (off in `default`) and
//! that Web crates (`nativeview`, `nativeview-backend-web`, `nativeview-primitives`,
//! `nativeview-ui`, `nativeview-web-shell`, `nativeview-docs-site`, `nativeview-inspector-web`)
//! never pull `taffy` into browser WASM builds.

use std::collections::{BTreeMap, BTreeSet};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::{FeatureFilter, FeatureFilterFn, FeatureLabel, StandardFeatures};
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;

use crate::Violation;

use crate::dag::wasm_guest::shortest_chain_in_set;
use crate::dag::{platform_spec, rel_manifest};

/// Workspace crates that must never pull `taffy` in their normal `wasm32-unknown-unknown`
/// dependency closure (`[INV:web-no-taffy]`).
pub const WEB_NO_TAFFY_CRATES: &[&str] = &[
    "nativeview",
    "nativeview-layout",
    "nativeview-backend-web",
    "nativeview-primitives",
    "nativeview-ui",
    "nativeview-web-shell",
    "nativeview-docs-site",
    "nativeview-inspector-web",
];

fn check_profile<'g>(
    graph: &'g PackageGraph,
    pkg_id: &'g PackageId,
    profile_label: &str,
    filter: impl FeatureFilter<'g>,
    violations: &mut Vec<Violation>,
) {
    let fg = graph.feature_graph();
    let pkg = match graph.metadata(pkg_id) {
        Ok(pkg) => pkg,
        Err(err) => {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                pkg_id.repr(),
                format!(
                    "failed to read package metadata for `{}` ({profile_label}) in [INV:web-no-taffy]: {err}",
                    pkg_id.repr()
                ),
            ));
            return;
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
                    "failed to resolve root package `{}` ({profile_label}) in [INV:web-no-taffy]: {err}",
                    pkg.name()
                ),
            ));
            return;
        }
    };
    let initials = root_set.to_feature_set(filter);

    let features_only = fg.resolve_none();
    let mut opts = CargoOptions::new();
    opts.set_include_dev(false)
        .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
        .set_target_platform(platform_spec("wasm32-unknown-unknown"))
        .set_host_platform(platform_spec("x86_64-unknown-linux-gnu"));

    let cargo_set = match CargoSet::new(initials, features_only, &opts) {
        Ok(set) => set,
        Err(err) => {
            violations.push(Violation::new(
                manifest,
                1,
                pkg.name(),
                format!(
                    "CargoSet resolution failed for `{}` ({profile_label}) on `wasm32-unknown-unknown` in [INV:web-no-taffy]: {err}",
                    pkg.name()
                ),
            ));
            return;
        }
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
        if dep.name() == "taffy" {
            let chain = shortest_chain_in_set(graph, pkg_id, dep_id, &active_ids);
            violations.push(Violation::new(
                manifest.clone(),
                1,
                chain.join(" -> "),
                format!(
                    "`{}` ({profile_label}) must not pull `taffy` on `wasm32-unknown-unknown` ([INV:web-no-taffy]); keep `nativeview-layout`'s `taffy` feature off in Web dependencies",
                    pkg.name()
                ),
            ));
        }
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

fn check_named_features<'g>(
    graph: &'g PackageGraph,
    pkg_id: &'g PackageId,
    feature_names: &'static [&'static str],
    violations: &mut Vec<Violation>,
) {
    let pkg = match graph.metadata(pkg_id) {
        Ok(pkg) => pkg,
        Err(err) => {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                pkg_id.repr(),
                format!(
                    "failed to read package metadata for `{}` in [INV:web-no-taffy]: {err}",
                    pkg_id.repr()
                ),
            ));
            return;
        }
    };
    let manifest = rel_manifest(&pkg);
    let known: BTreeSet<&str> = pkg.named_features().collect();
    let mut missing = false;
    for &feat in feature_names {
        if !known.contains(feat) {
            missing = true;
            violations.push(Violation::new(
                manifest.clone(),
                1,
                feat,
                format!(
                    "expected named feature `{feat}` on `{}` in [INV:web-no-taffy]; update WEB_NO_TAFFY_CRATES checks if the feature was renamed or removed",
                    pkg.name()
                ),
            ));
        }
    }
    if missing {
        return;
    }
    let joined = feature_names.join(",");
    check_profile(
        graph,
        pkg_id,
        &format!("--no-default-features --features {joined}"),
        named_features_filter(feature_names),
        violations,
    );
}

/// Enforces `[INV:web-no-taffy]` across the Cargo workspace graph.
pub fn check_web_no_taffy(graph: &PackageGraph) -> Vec<Violation> {
    let mut by_name: BTreeMap<&str, &PackageId> = BTreeMap::new();
    for pkg in graph.workspace().iter() {
        by_name.insert(pkg.name(), pkg.id());
    }

    let mut violations = Vec::new();
    for &crate_name in WEB_NO_TAFFY_CRATES {
        let Some(&pkg_id) = by_name.get(crate_name) else {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                crate_name,
                format!("expected workspace crate `{crate_name}` for [INV:web-no-taffy]"),
            ));
            continue;
        };
        check_profile(
            graph,
            pkg_id,
            "default features",
            StandardFeatures::Default,
            &mut violations,
        );
        check_profile(
            graph,
            pkg_id,
            "--no-default-features",
            StandardFeatures::None,
            &mut violations,
        );
        match crate_name {
            "nativeview" => {
                for feats in [
                    &["web-core"][..],
                    &["web"][..],
                    &["web", "ui", "tv"][..],
                ] {
                    check_named_features(graph, pkg_id, feats, &mut violations);
                }
            }
            "nativeview-layout" => {
                check_named_features(graph, pkg_id, &["devtools"], &mut violations);
            }
            "nativeview-backend-web"
            | "nativeview-primitives"
            | "nativeview-ui"
            | "nativeview-docs-site"
            | "nativeview-inspector-web" => {
                check_profile(
                    graph,
                    pkg_id,
                    "--all-features",
                    StandardFeatures::All,
                    &mut violations,
                );
            }
            "nativeview-web-shell" => {
                for feats in [
                    &["app-studio"][..],
                    &["app-kitchen-sink"][..],
                    &["app-issues"][..],
                    &["issues-probes"][..],
                ] {
                    check_named_features(graph, pkg_id, feats, &mut violations);
                }
                check_profile(
                    graph,
                    pkg_id,
                    "--all-features",
                    StandardFeatures::All,
                    &mut violations,
                );
            }
            _ => {}
        }
    }

    violations
}
