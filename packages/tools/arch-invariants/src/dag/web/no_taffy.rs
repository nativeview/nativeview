//! Permanent `[INV:web-no-taffy]` mechanical DAG guard.
//!
//! Verifies via `guppy`'s `CargoSet` resolver for `wasm32-unknown-unknown` (normal edges,
//! `include_dev = false`) that `nativeview-layout` keeps `taffy` opt-in (off in `default`) and
//! that Web crates (`nativeview`, `nativeview-backend-web`, `nativeview-primitives`,
//! `nativeview-ui`, `nativeview-web-shell`, `nativeview-docs-site`, `nativeview-inspector-web`)
//! never pull `taffy` into browser WASM builds.

use guppy::graph::feature::{FeatureFilter, StandardFeatures};
use guppy::graph::PackageGraph;
use guppy::PackageId;

use crate::Violation;

use crate::dag::wasm_profile::{
    check_wasm_profile_bans, named_features_filter, require_crate, require_named_features,
    workspace_by_name,
};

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

const INV_TAG: &str = "[INV:web-no-taffy]";

fn check_taffy_profile<'g>(
    graph: &'g PackageGraph,
    pkg_id: &'g PackageId,
    profile_label: &str,
    filter: impl FeatureFilter<'g>,
    violations: &mut Vec<Violation>,
) {
    check_wasm_profile_bans(
        graph,
        pkg_id,
        profile_label,
        INV_TAG,
        &["taffy"],
        filter,
        |pkg_name, _| {
            format!(
                "`{pkg_name}` ({profile_label}) must not pull `taffy` on `wasm32-unknown-unknown` ({INV_TAG}); keep `nativeview-layout`'s `taffy` feature off in Web dependencies"
            )
        },
        violations,
    );
}

fn check_named_features<'g>(
    graph: &'g PackageGraph,
    pkg_id: &'g PackageId,
    feature_names: &'static [&'static str],
    violations: &mut Vec<Violation>,
) {
    if !require_named_features(graph, pkg_id, feature_names, INV_TAG, violations) {
        return;
    }
    let joined = feature_names.join(",");
    check_taffy_profile(
        graph,
        pkg_id,
        &format!("--no-default-features --features {joined}"),
        named_features_filter(feature_names),
        violations,
    );
}

/// Enforces `[INV:web-no-taffy]` across the Cargo workspace graph.
pub fn check_web_no_taffy(graph: &PackageGraph) -> Vec<Violation> {
    let by_name = workspace_by_name(graph);
    let mut violations = Vec::new();
    for &crate_name in WEB_NO_TAFFY_CRATES {
        let Some(pkg_id) = require_crate(&by_name, crate_name, INV_TAG, &mut violations) else {
            continue;
        };
        check_taffy_profile(
            graph,
            pkg_id,
            "default features",
            StandardFeatures::Default,
            &mut violations,
        );
        check_taffy_profile(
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
                check_taffy_profile(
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
                check_taffy_profile(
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
