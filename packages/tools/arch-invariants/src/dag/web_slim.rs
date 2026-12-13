//! Permanent `[INV:web-client-no-ssr]` and `[INV:core-view-minimal-deps]` mechanical DAG guards.
//!
//! Uses `guppy`'s `CargoSet` resolver for `wasm32-unknown-unknown` (`include_dev = false`) to verify:
//! - `[INV:web-client-no-ssr]`: `nativeview-backend-web` and `nativeview-backend-web-runtime` keep
//!   `ssr` (and `base64`) strictly opt-in (`default = []`, decoupled from `hydrate`), and hydrating
//!   or CSR Web clients (`nativeview-docs-site`, `nativeview-web-shell --features app-issues`,
//!   `nativeview` `web-core`/`web`, Web example crates, and Web module leaves) never enable
//!   `nativeview-backend-web/ssr` on `wasm32-unknown-unknown`.
//! - `[INV:core-view-minimal-deps]`: `nativeview-view` (default and `--no-default-features`) and
//!   its foundational core crates (`nativeview-{store,tables,interop,reactive,style,engine}`) never
//!   pull `serde`, `unicode-segmentation`, or `nativeview-physics` in their normal
//!   `wasm32-unknown-unknown` dependency graph.
//! - `[INV:ui-minimal-deps]`: `nativeview-ui` (`--no-default-features` and default) and
//!   `nativeview-markdown` (default) keep optional widget crates opt-in on `wasm32-unknown-unknown`.

use std::collections::{BTreeMap, BTreeSet};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::{FeatureFilter, FeatureLabel, StandardFeatures};
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;

use crate::Violation;

use super::wasm_guest::shortest_chain_in_set;
use super::web_no_taffy::named_features_filter;
use super::{platform_spec, rel_manifest, workspace_rel_dir};

/// Crates whose normal `wasm32-unknown-unknown` graph must contain neither `base64` nor
/// `nativeview-backend-web/ssr` (`[INV:web-client-no-ssr]`).
pub const WEB_ZERO_BASE64_AND_SSR_CRATES: &[&str] = &[
    "nativeview-backend-web",
    "nativeview-backend-web-runtime",
    "nativeview",
];

/// Hydrating / CSR web client crates that must never activate `nativeview-backend-web/ssr`
/// on `wasm32-unknown-unknown` (`[INV:web-client-no-ssr]`).
pub const WEB_CLIENT_NO_SSR_CRATES: &[&str] = &[
    "nativeview-docs-site",
    "nativeview-web-shell",
    "nativeview",
    "nativeview-studio-workspace-app",
    "nativeview-example-kitchen-sink-app",
    "nativeview-example-issues-client",
];

/// Foundational core crates guarded by `[INV:core-view-minimal-deps]`.
pub const CORE_VIEW_MINIMAL_CRATES: &[&str] = &[
    "nativeview-view",
    "nativeview-reactive",
    "nativeview-store",
    "nativeview-tables",
    "nativeview-interop",
    "nativeview-style",
    "nativeview-engine",
];

/// Crates banned from `nativeview-view`'s minimal `wasm32-unknown-unknown` dependency closure.
pub const CORE_VIEW_BANNED_DEPS: &[&str] = &[
    "serde",
    "unicode-segmentation",
    "nativeview-physics",
];

/// Workspace crates guarded by `[INV:ui-minimal-deps]`.
pub const UI_MINIMAL_CRATES: &[&str] = &["nativeview-ui", "nativeview-markdown"];

/// Optional widget/module crates banned from `nativeview-ui --no-default-features` on `wasm32`.
pub const UI_NO_DEFAULT_BANNED_DEPS: &[&str] = &[
    "nativeview-charts",
    "nativeview-gauge",
    "nativeview-color-picker",
    "nativeview-date-picker",
    "nativeview-time-picker",
    "nativeview-slider",
    "nativeview-stepper",
    "nativeview-svg",
    "nativeview-image",
    "nativeview-virtual-list",
    "nativeview-motion",
    "base64",
];

/// Heavy data-viz, picker, and virtual/motion crates banned from `nativeview-ui` default features on `wasm32`.
pub const UI_DEFAULT_BANNED_DEPS: &[&str] = &[
    "nativeview-charts",
    "nativeview-gauge",
    "nativeview-color-picker",
    "nativeview-date-picker",
    "nativeview-time-picker",
    "nativeview-virtual-list",
    "nativeview-motion",
];

/// Heavy widget crates banned from `nativeview-markdown` default features on `wasm32`.
pub const MARKDOWN_DEFAULT_BANNED_DEPS: &[&str] = &[
    "nativeview-charts",
    "nativeview-color-picker",
    "nativeview-date-picker",
    "nativeview-time-picker",
    "nativeview-gauge",
];

/// Web module leaf crates that intentionally render SSR markup (Studio widget preview adapter).
const ALLOWED_SSR_WEB_MODULE_LEAVES: &[&str] = &["nativeview-widgets-web"];

fn resolve_wasm32_cargo_set<'g>(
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
                format!("failed to read package metadata for `{}` ({profile_label}) in {inv_tag}: {err}", pkg_id.repr()),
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
                format!("failed to resolve root package `{}` ({profile_label}) in {inv_tag}: {err}", pkg.name()),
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
                format!("CargoSet resolution failed for `{}` ({profile_label}) on `wasm32-unknown-unknown` in {inv_tag}: {err}", pkg.name()),
            ));
            None
        }
    }
}

fn check_no_banned_deps<'g>(
    graph: &'g PackageGraph,
    pkg_id: &'g PackageId,
    profile_label: &str,
    inv_tag: &str,
    banned: &[&str],
    forbid_backend_web_ssr: bool,
    filter: impl FeatureFilter<'g>,
    violations: &mut Vec<Violation>,
) {
    let Some((pkg_name, manifest, cargo_set)) =
        resolve_wasm32_cargo_set(graph, pkg_id, profile_label, inv_tag, filter, violations)
    else {
        return;
    };
    let target_features = cargo_set.target_features();
    let active_ids: BTreeSet<&PackageId> = target_features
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
                format!(
                    "`{pkg_name}` ({profile_label}) must not pull `{}` on `wasm32-unknown-unknown` ({inv_tag})",
                    dep.name()
                ),
            ));
        }
        if forbid_backend_web_ssr
            && dep.name() == "nativeview-backend-web"
            && let Some(feats) = target_features.features_for(dep_id).ok().flatten()
            && feats.contains(FeatureLabel::Named("ssr"))
        {
            let chain = shortest_chain_in_set(graph, pkg_id, dep_id, &active_ids);
            violations.push(Violation::new(
                manifest.clone(),
                1,
                format!("{} [feature: ssr]", chain.join(" -> ")),
                format!(
                    "`{pkg_name}` ({profile_label}) must not enable `nativeview-backend-web/ssr` on `wasm32-unknown-unknown` ({inv_tag})"
                ),
            ));
        }
    }
}

/// Enforces `[INV:web-client-no-ssr]` across the Cargo workspace graph.
pub fn check_web_client_no_ssr(graph: &PackageGraph) -> Vec<Violation> {
    let mut by_name: BTreeMap<&str, &PackageId> = BTreeMap::new();
    for pkg in graph.workspace().iter() {
        by_name.insert(pkg.name(), pkg.id());
    }

    let mut violations = Vec::new();
    let inv = "[INV:web-client-no-ssr]";

    for &crate_name in ["nativeview-backend-web", "nativeview-backend-web-runtime"].iter() {
        let Some(&pkg_id) = by_name.get(crate_name) else {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                crate_name,
                format!("expected workspace crate `{crate_name}` for {inv}"),
            ));
            continue;
        };
        check_no_banned_deps(
            graph,
            pkg_id,
            "default features",
            inv,
            &["base64"],
            true,
            StandardFeatures::Default,
            &mut violations,
        );
        check_no_banned_deps(
            graph,
            pkg_id,
            "--no-default-features",
            inv,
            &["base64"],
            true,
            StandardFeatures::None,
            &mut violations,
        );
        check_no_banned_deps(
            graph,
            pkg_id,
            "--no-default-features --features hydrate",
            inv,
            &["base64"],
            true,
            named_features_filter(&["hydrate"]),
            &mut violations,
        );
    }

    if let Some(&nv_id) = by_name.get("nativeview") {
        check_no_banned_deps(
            graph,
            nv_id,
            "--no-default-features --features web-core",
            inv,
            &["base64"],
            true,
            named_features_filter(&["web-core"]),
            &mut violations,
        );
        check_no_banned_deps(
            graph,
            nv_id,
            "--no-default-features --features web-hydrate",
            inv,
            &["base64"],
            true,
            named_features_filter(&["web-hydrate"]),
            &mut violations,
        );
        check_no_banned_deps(
            graph,
            nv_id,
            "--no-default-features --features web",
            inv,
            &[],
            true,
            named_features_filter(&["web"]),
            &mut violations,
        );
    } else {
        violations.push(Violation::new(
            "Cargo.toml",
            1,
            "nativeview",
            format!("expected workspace crate `nativeview` for {inv}"),
        ));
    }

    if let Some(&docs_id) = by_name.get("nativeview-docs-site") {
        check_no_banned_deps(
            graph,
            docs_id,
            "default features",
            inv,
            &[],
            true,
            StandardFeatures::Default,
            &mut violations,
        );
    }

    if let Some(&shell_id) = by_name.get("nativeview-web-shell") {
        check_no_banned_deps(
            graph,
            shell_id,
            "--no-default-features --features app-issues",
            inv,
            &[],
            true,
            named_features_filter(&["app-issues"]),
            &mut violations,
        );
    }

    for &app_crate in [
        "nativeview-studio-workspace-app",
        "nativeview-example-kitchen-sink-app",
        "nativeview-example-issues-client",
    ]
    .iter()
    {
        if let Some(&pkg_id) = by_name.get(app_crate) {
            check_no_banned_deps(
                graph,
                pkg_id,
                "--no-default-features --features web",
                inv,
                &[],
                true,
                named_features_filter(&["web"]),
                &mut violations,
            );
        }
    }

    // Every `packages/modules/*/web` leaf crate (except Studio's SSR preview adapter) keeps
    // `nativeview-backend-web/ssr` off on `wasm32-unknown-unknown`.
    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if dir.starts_with("packages/modules/")
            && dir.ends_with("/web")
            && !ALLOWED_SSR_WEB_MODULE_LEAVES.contains(&pkg.name())
        {
            check_no_banned_deps(
                graph,
                pkg.id(),
                "default features",
                inv,
                &[],
                true,
                StandardFeatures::Default,
                &mut violations,
            );
        }
    }

    violations
}

/// Enforces `[INV:core-view-minimal-deps]` across the Cargo workspace graph.
pub fn check_core_view_minimal_deps(graph: &PackageGraph) -> Vec<Violation> {
    let mut by_name: BTreeMap<&str, &PackageId> = BTreeMap::new();
    for pkg in graph.workspace().iter() {
        by_name.insert(pkg.name(), pkg.id());
    }

    let mut violations = Vec::new();
    let inv = "[INV:core-view-minimal-deps]";

    for &crate_name in CORE_VIEW_MINIMAL_CRATES {
        let Some(&pkg_id) = by_name.get(crate_name) else {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                crate_name,
                format!("expected workspace crate `{crate_name}` for {inv}"),
            ));
            continue;
        };
        check_no_banned_deps(
            graph,
            pkg_id,
            "default features",
            inv,
            CORE_VIEW_BANNED_DEPS,
            false,
            StandardFeatures::Default,
            &mut violations,
        );
        check_no_banned_deps(
            graph,
            pkg_id,
            "--no-default-features",
            inv,
            CORE_VIEW_BANNED_DEPS,
            false,
            StandardFeatures::None,
            &mut violations,
        );
    }

    violations
}

/// Enforces `[INV:ui-minimal-deps]` across the Cargo workspace graph.
pub fn check_ui_minimal_deps(graph: &PackageGraph) -> Vec<Violation> {
    let mut by_name: BTreeMap<&str, &PackageId> = BTreeMap::new();
    for pkg in graph.workspace().iter() {
        by_name.insert(pkg.name(), pkg.id());
    }

    let mut violations = Vec::new();
    let inv = "[INV:ui-minimal-deps]";

    if let Some(&ui_id) = by_name.get("nativeview-ui") {
        check_no_banned_deps(
            graph,
            ui_id,
            "--no-default-features",
            inv,
            UI_NO_DEFAULT_BANNED_DEPS,
            false,
            StandardFeatures::None,
            &mut violations,
        );
        check_no_banned_deps(
            graph,
            ui_id,
            "default features",
            inv,
            UI_DEFAULT_BANNED_DEPS,
            false,
            StandardFeatures::Default,
            &mut violations,
        );
    } else {
        violations.push(Violation::new(
            "Cargo.toml",
            1,
            "nativeview-ui",
            format!("expected workspace crate `nativeview-ui` for {inv}"),
        ));
    }

    if let Some(&md_id) = by_name.get("nativeview-markdown") {
        check_no_banned_deps(
            graph,
            md_id,
            "default features",
            inv,
            MARKDOWN_DEFAULT_BANNED_DEPS,
            false,
            StandardFeatures::Default,
            &mut violations,
        );
    } else {
        violations.push(Violation::new(
            "Cargo.toml",
            1,
            "nativeview-markdown",
            format!("expected workspace crate `nativeview-markdown` for {inv}"),
        ));
    }

    violations
}
