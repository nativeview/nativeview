//! Permanent `[INV:wasm-guest-zero-web-sys]` mechanical DAG guard.
//!
//! Verifies via `guppy`'s `CargoSet` resolver for `wasm32-unknown-unknown` with both
//! `StandardFeatures::None` and all non-`web-dom` features enabled that framework crates used by
//! non-browser WASM guests
//! (`nativeview-{ui,i18n,router,timer,http-web,virtual-list,markdown,docs,query-view}`) carry zero
//! transitive `wasm-bindgen`, `web-sys`, or `js-sys` edges.

use guppy::graph::feature::{FeatureFilter, FeatureFilterFn, FeatureLabel, StandardFeatures};
use guppy::graph::PackageGraph;

use crate::Violation;

use super::wasm_profile::{check_wasm_profile_bans, require_crate, workspace_by_name};

/// Framework crates and Companion guest `cdylib` leaves that must compile to non-browser
/// `wasm32-unknown-unknown` with zero `wasm-bindgen` / `web-sys` / `js-sys` / `nativeview-backend-web`
/// dependencies when `web-dom` is disabled.
pub const WASM_GUEST_CLEAN_CRATES: &[&str] = &[
    "nativeview-ui",
    "nativeview-i18n",
    "nativeview-router",
    "nativeview-timer",
    "nativeview-http-web",
    "nativeview-virtual-list",
    "nativeview-markdown",
    "nativeview-docs",
    "nativeview-query-view",
    "nativeview-example-kitchen-sink",
    "nativeview-docs-site-cdylib",
];

/// Browser JS/DOM crates forbidden in non-browser `wasm32-unknown-unknown` guest dependency graphs.
pub const BANNED_WASM_GUEST_CRATES: &[&str] = &[
    "wasm-bindgen",
    "web-sys",
    "js-sys",
    "nativeview-backend-web",
];

const INV_TAG: &str = "[INV:wasm-guest-zero-web-sys]";

/// Selects the base package plus every named feature except `"default"` and `"web-dom"` so all
/// non-browser features (`spatial-focus`, `highlight-core`, `highlight-full`, `math`, etc., plus
/// any future features) are enforced automatically without a hardcoded allowlist.
fn all_non_web_dom_features<'g>() -> impl FeatureFilter<'g> {
    FeatureFilterFn::new(|_, feature_id| match feature_id.label() {
        FeatureLabel::Base => true,
        FeatureLabel::Named(name) => !matches!(name, "default" | "web-dom"),
        FeatureLabel::OptionalDependency(_) => false,
    })
}

/// Enforces `[INV:wasm-guest-zero-web-sys]` across the Cargo workspace graph.
pub fn check_wasm_guest_zero_web_sys(graph: &PackageGraph) -> Vec<Violation> {
    let by_name = workspace_by_name(graph);
    let mut violations = Vec::new();
    for &crate_name in WASM_GUEST_CLEAN_CRATES {
        let Some(pkg_id) = require_crate(&by_name, crate_name, INV_TAG, &mut violations) else {
            continue;
        };
        let reason = |profile_label: &'static str| {
            move |pkg_name: &str, dep_name: &str| {
                format!(
                    "`{pkg_name}` ({profile_label}) must have zero `{dep_name}` edge on `wasm32-unknown-unknown` ({INV_TAG}); gate browser JS/DOM deps behind `feature = \"web-dom\"`"
                )
            }
        };
        check_wasm_profile_bans(
            graph,
            pkg_id,
            "--no-default-features",
            INV_TAG,
            BANNED_WASM_GUEST_CRATES,
            StandardFeatures::None,
            reason("--no-default-features"),
            &mut violations,
        );
        check_wasm_profile_bans(
            graph,
            pkg_id,
            "--no-default-features --all-non-web-dom-features",
            INV_TAG,
            BANNED_WASM_GUEST_CRATES,
            all_non_web_dom_features(),
            reason("--no-default-features --all-non-web-dom-features"),
            &mut violations,
        );
    }

    violations
}
