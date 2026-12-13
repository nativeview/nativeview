//! Permanent `[INV:web-client-no-ssr]`, `[INV:core-view-minimal-deps]`, and `[INV:ui-minimal-deps]`
//! mechanical DAG guards.
//!
//! Uses `guppy`'s `CargoSet` resolver for `wasm32-unknown-unknown` (`include_dev = false`) to verify:
//! - `[INV:web-client-no-ssr]`: `nativeview-backend-web` and `nativeview-backend-web-runtime` keep
//!   `ssr` (and `base64`) strictly opt-in (`default = []`, decoupled from `hydrate`, `multi-window`,
//!   and `wasm-bindgen-exports`), and hydrating or CSR Web clients never enable
//!   `nativeview-backend-web/ssr` or `nativeview-backend-web-runtime/ssr` on `wasm32`.
//! - `[INV:core-view-minimal-deps]`: `nativeview-view` (default, `--no-default-features`, and
//!   `hot-reload`) and foundational core crates (`nativeview-{abi,store,tables,interop,reactive,
//!   style,engine}`) never pull `serde`, `unicode-segmentation`, or `nativeview-physics` on `wasm32`.
//! - `[INV:ui-minimal-deps]`: `nativeview-ui` (`--no-default-features` and default),
//!   `nativeview-primitives` (`--no-default-features`), and `nativeview-markdown` (default) keep
//!   optional widget/module crates opt-in on `wasm32-unknown-unknown`.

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
/// `nativeview-backend-web/ssr` / `nativeview-backend-web-runtime/ssr` (`[INV:web-client-no-ssr]`).
pub const WEB_ZERO_BASE64_AND_SSR_CRATES: &[&str] = &[
    "nativeview-backend-web",
    "nativeview-backend-web-runtime",
    "nativeview",
];

/// Hydrating / CSR web client crates that must never activate `nativeview-backend-web/ssr` or
/// `nativeview-backend-web-runtime/ssr` on `wasm32-unknown-unknown` (`[INV:web-client-no-ssr]`).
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
pub const UI_MINIMAL_CRATES: &[&str] = &[
    "nativeview-ui",
    "nativeview-primitives",
    "nativeview-markdown",
];

/// Every optional widget/module crate banned from `nativeview-ui --no-default-features` on `wasm32`.
/// (`nativeview-text-input` is omitted because `nativeview-accessibility` depends on it directly.)
pub const UI_NO_DEFAULT_BANNED_DEPS: &[&str] = &[
    "nativeview-adaptive-paint",
    "nativeview-button",
    "nativeview-charts",
    "nativeview-checkbox",
    "nativeview-color-picker",
    "nativeview-context-menu",
    "nativeview-date-picker",
    "nativeview-date-text",
    "nativeview-gauge",
    "nativeview-haptics",
    "nativeview-icons",
    "nativeview-image",
    "nativeview-layout",
    "nativeview-linking",
    "nativeview-motion",
    "nativeview-progress",
    "nativeview-segmented-control",
    "nativeview-select",
    "nativeview-shortcuts",
    "nativeview-slider",
    "nativeview-stepper",
    "nativeview-svg",
    "nativeview-time-picker",
    "nativeview-timer",
    "nativeview-toggle",
    "nativeview-tv",
    "nativeview-virtual-list",
    "nativeview-web-html",
    "base64",
];

/// Every non-default optional widget/module crate banned from `nativeview-ui` default features on `wasm32`.
pub const UI_DEFAULT_BANNED_DEPS: &[&str] = &[
    "nativeview-adaptive-paint",
    "nativeview-charts",
    "nativeview-checkbox",
    "nativeview-color-picker",
    "nativeview-context-menu",
    "nativeview-date-picker",
    "nativeview-date-text",
    "nativeview-gauge",
    "nativeview-haptics",
    "nativeview-image",
    "nativeview-layout",
    "nativeview-motion",
    "nativeview-progress",
    "nativeview-segmented-control",
    "nativeview-select",
    "nativeview-slider",
    "nativeview-stepper",
    "nativeview-time-picker",
    "nativeview-timer",
    "nativeview-toggle",
    "nativeview-tv",
    "nativeview-virtual-list",
    "base64",
];

/// Every optional widget/module crate banned from `nativeview-primitives --no-default-features` on `wasm32`.
pub const PRIMITIVES_NO_DEFAULT_BANNED_DEPS: &[&str] = &[
    "nativeview-button",
    "nativeview-checkbox",
    "nativeview-context-menu",
    "nativeview-haptics",
    "nativeview-layout",
    "nativeview-text-input",
    "nativeview-web-html",
];

/// Every optional widget/module crate banned from `nativeview-markdown` default features on `wasm32`.
/// (`base64` is omitted because `nativeview-markdown` enables `nativeview-ui/image` for `data:` URIs.)
pub const MARKDOWN_DEFAULT_BANNED_DEPS: &[&str] = &[
    "nativeview-adaptive-paint",
    "nativeview-charts",
    "nativeview-checkbox",
    "nativeview-color-picker",
    "nativeview-context-menu",
    "nativeview-date-picker",
    "nativeview-date-text",
    "nativeview-gauge",
    "nativeview-haptics",
    "nativeview-icons",
    "nativeview-layout",
    "nativeview-motion",
    "nativeview-progress",
    "nativeview-segmented-control",
    "nativeview-select",
    "nativeview-shortcuts",
    "nativeview-slider",
    "nativeview-stepper",
    "nativeview-svg",
    "nativeview-time-picker",
    "nativeview-timer",
    "nativeview-toggle",
    "nativeview-tv",
    "nativeview-virtual-list",
];

/// Web module leaf crates that intentionally render SSR markup (Studio widget preview adapter).
/// Ratcheted in [`crate::placement::growth::RATCHET_TABLES`] (`Direction::ShrinkOnly`).
pub const ALLOWED_SSR_WEB_MODULE_LEAVES: &[&str] = &["nativeview-widgets-web"];

const SSR_CRATES: &[&str] = &["nativeview-backend-web", "nativeview-backend-web-runtime"];

fn workspace_by_name(graph: &PackageGraph) -> BTreeMap<&str, &PackageId> {
    graph.workspace().iter().map(|pkg| (pkg.name(), pkg.id())).collect()
}

fn require_crate<'g>(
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

fn require_named_features(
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
            && SSR_CRATES.contains(&dep.name())
            && let Some(feats) = target_features.features_for(dep_id).ok().flatten()
            && feats.contains(FeatureLabel::Named("ssr"))
        {
            let chain = shortest_chain_in_set(graph, pkg_id, dep_id, &active_ids);
            violations.push(Violation::new(
                manifest.clone(),
                1,
                format!("{} [feature: ssr]", chain.join(" -> ")),
                format!(
                    "`{pkg_name}` ({profile_label}) must not enable `{}/ssr` on `wasm32-unknown-unknown` ({inv_tag})",
                    dep.name()
                ),
            ));
        }
    }
}

fn check_named_features_banned<'g>(
    graph: &'g PackageGraph,
    pkg_id: &'g PackageId,
    feature_names: &'static [&'static str],
    inv_tag: &str,
    banned: &[&str],
    forbid_backend_web_ssr: bool,
    violations: &mut Vec<Violation>,
) {
    if !require_named_features(graph, pkg_id, feature_names, inv_tag, violations) {
        return;
    }
    let joined = feature_names.join(",");
    check_no_banned_deps(
        graph,
        pkg_id,
        &format!("--no-default-features --features {joined}"),
        inv_tag,
        banned,
        forbid_backend_web_ssr,
        named_features_filter(feature_names),
        violations,
    );
}

fn enables_web_ssr_on_wasm32(
    graph: &PackageGraph,
    pkg_id: &PackageId,
    inv_tag: &str,
    violations: &mut Vec<Violation>,
) -> bool {
    let Some((_, _, cargo_set)) = resolve_wasm32_cargo_set(
        graph,
        pkg_id,
        "default features",
        inv_tag,
        StandardFeatures::Default,
        violations,
    ) else {
        return true;
    };
    let target_features = cargo_set.target_features();
    target_features
        .to_package_set()
        .package_ids(DependencyDirection::Forward)
        .any(|dep_id| {
            graph.metadata(dep_id).is_ok_and(|dep| {
                SSR_CRATES.contains(&dep.name())
                    && target_features
                        .features_for(dep_id)
                        .ok()
                        .flatten()
                        .is_some_and(|feats| feats.contains(FeatureLabel::Named("ssr")))
            })
        })
}

/// Enforces `[INV:web-client-no-ssr]` across the Cargo workspace graph.
pub fn check_web_client_no_ssr(graph: &PackageGraph) -> Vec<Violation> {
    let by_name = workspace_by_name(graph);
    let mut violations = Vec::new();
    let inv = "[INV:web-client-no-ssr]";

    for &crate_name in SSR_CRATES {
        let Some(pkg_id) = require_crate(&by_name, crate_name, inv, &mut violations) else {
            continue;
        };
        // Ensure `"ssr"` remains a real feature name on both crates so the guard cannot go vacuous.
        let _ = require_named_features(graph, pkg_id, &["ssr"], inv, &mut violations);
        check_no_banned_deps(graph, pkg_id, "default features", inv, &["base64"], true, StandardFeatures::Default, &mut violations);
        check_no_banned_deps(graph, pkg_id, "--no-default-features", inv, &["base64"], true, StandardFeatures::None, &mut violations);
        check_named_features_banned(graph, pkg_id, &["hydrate"], inv, &["base64"], true, &mut violations);
        if crate_name == "nativeview-backend-web-runtime" {
            for feats in [&["multi-window"][..], &["wasm-bindgen-exports"][..]] {
                check_named_features_banned(graph, pkg_id, feats, inv, &["base64"], true, &mut violations);
            }
        }
    }

    if let Some(nv_id) = require_crate(&by_name, "nativeview", inv, &mut violations) {
        check_named_features_banned(graph, nv_id, &["web-core"], inv, &["base64"], true, &mut violations);
        check_named_features_banned(graph, nv_id, &["web-hydrate"], inv, &["base64"], true, &mut violations);
        check_named_features_banned(graph, nv_id, &["web"], inv, &[], true, &mut violations);
        check_named_features_banned(graph, nv_id, &["web", "web-hydrate"], inv, &[], true, &mut violations);
    }

    if let Some(docs_id) = require_crate(&by_name, "nativeview-docs-site", inv, &mut violations) {
        check_no_banned_deps(graph, docs_id, "default features", inv, &[], true, StandardFeatures::Default, &mut violations);
        check_named_features_banned(graph, docs_id, &["web"], inv, &[], true, &mut violations);
    }

    if let Some(shell_id) = require_crate(&by_name, "nativeview-web-shell", inv, &mut violations) {
        check_no_banned_deps(graph, shell_id, "--no-default-features", inv, &[], true, StandardFeatures::None, &mut violations);
        for feats in [&["hydrate"][..], &["app-issues"][..], &["issues-probes"][..]] {
            check_named_features_banned(graph, shell_id, feats, inv, &[], true, &mut violations);
        }
    }

    for &app_crate in [
        "nativeview-studio-workspace-app",
        "nativeview-example-kitchen-sink-app",
        "nativeview-example-issues-client",
    ]
    .iter()
    {
        if let Some(pkg_id) = require_crate(&by_name, app_crate, inv, &mut violations) {
            check_named_features_banned(graph, pkg_id, &["web"], inv, &[], true, &mut violations);
        }
    }

    // Every `packages/modules/*/web` leaf crate (except Studio's SSR preview adapter) keeps
    // `nativeview-backend-web/ssr` and `nativeview-backend-web-runtime/ssr` off on `wasm32`.
    let mut web_module_leaves: BTreeMap<&str, &PackageId> = BTreeMap::new();
    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if dir.starts_with("packages/modules/") && dir.ends_with("/web") {
            web_module_leaves.insert(pkg.name(), pkg.id());
            if !ALLOWED_SSR_WEB_MODULE_LEAVES.contains(&pkg.name()) {
                check_no_banned_deps(graph, pkg.id(), "default features", inv, &[], true, StandardFeatures::Default, &mut violations);
            }
        }
    }

    // Staleness check for `ALLOWED_SSR_WEB_MODULE_LEAVES`: fail if an allowlisted crate was
    // removed/renamed or no longer pulls `ssr` on `wasm32-unknown-unknown`.
    for &allowed in ALLOWED_SSR_WEB_MODULE_LEAVES {
        match web_module_leaves.get(allowed) {
            None => violations.push(Violation::new(
                "packages/tools/arch-invariants/src/dag/web_slim.rs",
                1,
                allowed,
                format!("stale `ALLOWED_SSR_WEB_MODULE_LEAVES` entry `{allowed}`: no matching `packages/modules/*/web` crate exists ({inv})"),
            )),
            Some(&pkg_id) if !enables_web_ssr_on_wasm32(graph, pkg_id, inv, &mut violations) => {
                violations.push(Violation::new(
                    "packages/tools/arch-invariants/src/dag/web_slim.rs",
                    1,
                    allowed,
                    format!("stale `ALLOWED_SSR_WEB_MODULE_LEAVES` entry `{allowed}`: crate no longer enables `ssr` on `wasm32-unknown-unknown`; remove it from the allowlist ({inv})"),
                ));
            }
            Some(_) => {}
        }
    }

    violations
}

/// Enforces `[INV:core-view-minimal-deps]` across the Cargo workspace graph.
pub fn check_core_view_minimal_deps(graph: &PackageGraph) -> Vec<Violation> {
    let by_name = workspace_by_name(graph);
    let mut violations = Vec::new();
    let inv = "[INV:core-view-minimal-deps]";

    for &crate_name in CORE_VIEW_MINIMAL_CRATES {
        let Some(pkg_id) = require_crate(&by_name, crate_name, inv, &mut violations) else {
            continue;
        };
        check_no_banned_deps(graph, pkg_id, "default features", inv, CORE_VIEW_BANNED_DEPS, false, StandardFeatures::Default, &mut violations);
        check_no_banned_deps(graph, pkg_id, "--no-default-features", inv, CORE_VIEW_BANNED_DEPS, false, StandardFeatures::None, &mut violations);
        match crate_name {
            "nativeview-interop" => {
                check_named_features_banned(graph, pkg_id, &["reactive"], inv, CORE_VIEW_BANNED_DEPS, false, &mut violations);
            }
            "nativeview-view" => {
                check_named_features_banned(graph, pkg_id, &["hot-reload"], inv, CORE_VIEW_BANNED_DEPS, false, &mut violations);
            }
            _ => {}
        }
    }

    if let Some(abi_id) = require_crate(&by_name, "nativeview-abi", inv, &mut violations) {
        check_no_banned_deps(graph, abi_id, "--no-default-features", inv, CORE_VIEW_BANNED_DEPS, false, StandardFeatures::None, &mut violations);
        check_named_features_banned(graph, abi_id, &["wire"], inv, CORE_VIEW_BANNED_DEPS, false, &mut violations);
    }

    violations
}

/// Enforces `[INV:ui-minimal-deps]` across the Cargo workspace graph.
pub fn check_ui_minimal_deps(graph: &PackageGraph) -> Vec<Violation> {
    let by_name = workspace_by_name(graph);
    let mut violations = Vec::new();
    let inv = "[INV:ui-minimal-deps]";

    if let Some(ui_id) = require_crate(&by_name, "nativeview-ui", inv, &mut violations) {
        check_no_banned_deps(graph, ui_id, "--no-default-features", inv, UI_NO_DEFAULT_BANNED_DEPS, false, StandardFeatures::None, &mut violations);
        check_no_banned_deps(graph, ui_id, "default features", inv, UI_DEFAULT_BANNED_DEPS, false, StandardFeatures::Default, &mut violations);
    }

<<<<<<< HEAD
    if let Some(md_id) = require_crate(&by_name, "nativeview-markdown", inv, &mut violations) {
        check_no_banned_deps(graph, md_id, "default features", inv, MARKDOWN_DEFAULT_BANNED_DEPS, false, StandardFeatures::Default, &mut violations);
=======
    if let Some(&prim_id) = by_name.get("nativeview-primitives") {
        check_no_banned_deps(
            graph,
            prim_id,
            "--no-default-features",
            inv,
            PRIMITIVES_NO_DEFAULT_BANNED_DEPS,
            false,
            StandardFeatures::None,
            &mut violations,
        );
    } else {
        violations.push(Violation::new(
            "Cargo.toml",
            1,
            "nativeview-primitives",
            format!("expected workspace crate `nativeview-primitives` for {inv}"),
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
>>>>>>> cd251a4bb (fix(ui,arch-invariants,core): address all 11 Phase 1C review findings)
    }

    violations
}
