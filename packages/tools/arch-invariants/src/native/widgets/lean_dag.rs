//! `widgets-appex-lean-dag` dependency-graph guard for `packages/modules/widgets/**`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;

use crate::dag::{platform_spec, rel_manifest, workspace_rel_dir};
use crate::examples_dag::target_agnostic_chains;
use crate::Violation;

/// Heavy crates forbidden from widget extension targets (`widgets-appex-lean-dag`, iOS 30 MB Jetsam).
pub const APPEX_BANNED_NORMAL_DEPS: &[&str] = &[
    "skia-safe",
    "taffy",
    "subsecond",
    "memmap2",
    "libloading",
    "tokio",
    "hyper",
    "serde_json",
];

/// Web-only crates forbidden from native `.appex` / desktop / mobile widget targets.
pub const APPEX_BANNED_NATIVE_ONLY_DEPS: &[&str] = &["web-sys", "wasm-bindgen", "js-sys"];

/// Dioxus / VDOM UI crates forbidden from framework-agnostic and `nativeview-view` widget crates.
pub const APPEX_BANNED_DIOXUS_AND_UI_DEPS: &[&str] = &[
    "dioxus-core",
    "dioxus-signals",
    "dioxus-core-macro",
    "nativeview-dioxus",
    "nativeview-ui",
];

/// Workspace crates whose default-feature normal DAG must stay lean for `.appex` extensions.
const APPEX_LEAN_ROOTS: &[&str] = &[
    "nativeview-widgets",
    "nativeview-widgets-dioxus",
    "nativeview-widgets-view",
];

/// Lean `.appex` roots that must additionally stay zero-dependency on Dioxus and `nativeview-ui`.
pub const APPEX_DIOXUS_FREE_ROOTS: &[&str] = &["nativeview-widgets", "nativeview-widgets-view"];

/// `(target, host)` pairs audited for the default-feature `.appex` DAG (iOS + Android + desktop + wasm).
const APPEX_TARGET_HOST_PAIRS: &[(&str, &str)] = &[
    ("aarch64-apple-ios", "aarch64-apple-darwin"),
    ("aarch64-apple-ios-sim", "aarch64-apple-darwin"),
    ("aarch64-apple-darwin", "aarch64-apple-darwin"),
    ("aarch64-linux-android", "x86_64-unknown-linux-gnu"),
    ("x86_64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"),
    ("x86_64-pc-windows-msvc", "x86_64-pc-windows-msvc"),
    ("wasm32-unknown-unknown", "x86_64-unknown-linux-gnu"),
];

/// Standalone primitive crates (and their leaves) that must stay zero-dependency on widgets.
const PRIMITIVE_MODULE_CRATES: &[&str] = &[
    "nativeview-svg",
    "nativeview-svg-web",
    "nativeview-svg-skia",
    "nativeview-gauge",
    "nativeview-gauge-web",
    "nativeview-gauge-skia",
    "nativeview-progress",
    "nativeview-progress-web",
    "nativeview-progress-skia",
    "nativeview-date-text",
    "nativeview-date-text-web",
    "nativeview-date-text-skia",
    "nativeview-toggle",
    "nativeview-toggle-web",
    "nativeview-toggle-skia",
];

/// Widget crates forbidden as dependencies of any non-widget capability module.
const FORBIDDEN_WIDGET_DEPS: &[&str] = &[
    "nativeview-widgets",
    "nativeview-widgets-dioxus",
    "nativeview-widgets-view",
    "nativeview-widgets-web",
    "nativeview-widgets-macros",
];

/// Evaluates whether `dep_name` is forbidden as a normal dependency of `.appex` crate `crate_name`.
pub fn check_banned_appex_normal_dep(crate_name: &str, dep_name: &str) -> Option<String> {
    if APPEX_BANNED_NORMAL_DEPS.contains(&dep_name) {
        return Some(format!(
            "Crate `{crate_name}` (default features) must have zero direct or transitive \
             normal dependency on `{dep_name}` (`widgets-appex-lean-dag`)"
        ));
    }
    if APPEX_DIOXUS_FREE_ROOTS.contains(&crate_name)
        && APPEX_BANNED_DIOXUS_AND_UI_DEPS.contains(&dep_name)
    {
        return Some(format!(
            "Crate `{crate_name}` (default features) must have zero direct or transitive \
             normal dependency on Dioxus/UI crate `{dep_name}` (`widgets-appex-lean-dag`)"
        ));
    }
    None
}

/// Enforces `widgets-appex-lean-dag`:
/// 1. `nativeview-widgets`, `nativeview-widgets-view`, and `nativeview-widgets-dioxus` (default
///    features, normal dependencies) have zero direct or transitive dependency on `skia-safe`,
///    `taffy`, `subsecond`, `memmap2`, `libloading`, `tokio`, `hyper`, or `serde_json` across iOS,
///    macOS, Linux, Windows, and wasm, and zero `web-sys` / `wasm-bindgen` / `js-sys` on native.
/// 2. `nativeview-widgets` and `nativeview-widgets-view` additionally have zero direct or
///    transitive normal dependency on `dioxus-core`, `dioxus-signals`, `dioxus-core-macro`,
///    `nativeview-dioxus`, or `nativeview-ui`.
/// 3. Non-widget capability modules (`svg`, `gauge`, `progress`, `date-text`, `toggle`, ...) have
///    zero dependency on any widget crate.
pub fn check_widgets_appex_lean_dag(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut found_appex_roots: BTreeSet<&str> = BTreeSet::new();
    let mut found_primitives: BTreeSet<&str> = BTreeSet::new();

    for pkg in graph.workspace().iter() {
        let name = pkg.name();
        let dir = workspace_rel_dir(&pkg);
        let is_non_web_widget = dir.as_deref().is_some_and(|d| {
            (d == "packages/modules/widgets" || d.starts_with("packages/modules/widgets/"))
                && d != "packages/modules/widgets/web"
                && !d.starts_with("packages/modules/widgets/web/")
                && d != "packages/modules/widgets/macros"
        });
        if APPEX_LEAN_ROOTS.contains(&name) || is_non_web_widget {
            if APPEX_LEAN_ROOTS.contains(&name) {
                found_appex_roots.insert(name);
            }
            let chains = default_normal_transitive_chains(
                graph,
                pkg.id(),
                APPEX_TARGET_HOST_PAIRS,
                &mut violations,
            );
            for (dep_id, chain) in chains {
                let Ok(dep) = graph.metadata(dep_id) else {
                    continue;
                };
                if let Some(msg) = check_banned_appex_normal_dep(name, dep.name()) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        msg,
                    ));
                }
            }
            // Native `.appex` targets must also pull zero wasm/web-sys crates.
            let native_pairs: Vec<(&'static str, &'static str)> = APPEX_TARGET_HOST_PAIRS
                .iter()
                .copied()
                .filter(|(t, _)| !t.starts_with("wasm32-"))
                .collect();
            for (dep_id, chain) in
                default_normal_transitive_chains(graph, pkg.id(), &native_pairs, &mut violations)
            {
                let Ok(dep) = graph.metadata(dep_id) else {
                    continue;
                };
                if APPEX_BANNED_NATIVE_ONLY_DEPS.contains(&dep.name()) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        format!(
                            "Native `.appex` crate `{name}` must have zero normal dependency on \
                             web-only crate `{}` (`widgets-appex-lean-dag`)",
                            dep.name()
                        ),
                    ));
                }
            }
        }

        let is_non_widget_module = PRIMITIVE_MODULE_CRATES.contains(&name)
            || dir.as_deref().is_some_and(|d| {
                d.starts_with("packages/modules/")
                    && d != "packages/modules/widgets"
                    && !d.starts_with("packages/modules/widgets/")
            });
        if is_non_widget_module {
            if PRIMITIVE_MODULE_CRATES.contains(&name) {
                found_primitives.insert(name);
            }
            for (dep_id, chain) in target_agnostic_chains(graph, pkg.id()) {
                let Ok(dep) = graph.metadata(dep_id) else {
                    continue;
                };
                let dep_under_widgets = workspace_rel_dir(&dep).is_some_and(|d| {
                    d == "packages/modules/widgets" || d.starts_with("packages/modules/widgets/")
                });
                if FORBIDDEN_WIDGET_DEPS.contains(&dep.name()) || dep_under_widgets {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        format!(
                            "Capability module crate `{name}` must have zero dependency on widget crate `{}` (`widgets-appex-lean-dag`)",
                            dep.name()
                        ),
                    ));
                }
            }
        }
    }

    for &required in APPEX_LEAN_ROOTS {
        if !found_appex_roots.contains(required) {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                required,
                format!("expected workspace crate `{required}` for `widgets-appex-lean-dag` check"),
            ));
        }
    }
    for &required in PRIMITIVE_MODULE_CRATES {
        if !found_primitives.contains(required) {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                required,
                format!(
                    "expected primitive module workspace crate `{required}` for `widgets-appex-lean-dag` check"
                ),
            ));
        }
    }

    violations
}

/// Shortest transitive normal dependency chains reachable from `root_id` with
/// `StandardFeatures::Default` and `include_dev = false` across every `(target, host)` pair.
fn default_normal_transitive_chains<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    pairs: &[(&'static str, &'static str)],
    violations: &mut Vec<Violation>,
) -> BTreeMap<&'g PackageId, Vec<String>> {
    let fg = graph.feature_graph();
    let Ok(root_pkg) = graph.metadata(root_id) else {
        return BTreeMap::new();
    };
    let Ok(root_set) = graph.resolve_ids([root_id]) else {
        return BTreeMap::new();
    };
    let initials = root_set.to_feature_set(StandardFeatures::Default);
    let features_only = fg.resolve_none();

    let mut active_ids: BTreeSet<&'g PackageId> = BTreeSet::new();
    active_ids.insert(root_pkg.id());

    for &(target_triple, host_triple) in pairs {
        let mut opts = CargoOptions::new();
        opts.set_include_dev(false)
            .set_initials_platform(InitialsPlatform::Standard)
            .set_target_platform(platform_spec(target_triple))
            .set_host_platform(platform_spec(host_triple));
        let cargo_set = match CargoSet::new(initials.clone(), features_only.clone(), &opts) {
            Ok(set) => set,
            Err(e) => {
                violations.push(Violation::new(
                    rel_manifest(&root_pkg),
                    1,
                    format!("{target_triple} / {host_triple}"),
                    format!(
                        "guppy CargoSet resolution failed for `{}` on ({target_triple}, {host_triple}): {e}",
                        root_pkg.name()
                    ),
                ));
                continue;
            }
        };
        for pid in cargo_set
            .target_features()
            .to_package_set()
            .package_ids(DependencyDirection::Forward)
        {
            active_ids.insert(pid);
        }
    }

    let mut visited: BTreeMap<&'g PackageId, Vec<String>> = BTreeMap::new();
    let mut queue: VecDeque<&'g PackageId> = VecDeque::new();
    visited.insert(root_pkg.id(), vec![root_pkg.name().to_owned()]);
    queue.push_back(root_pkg.id());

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
            if active_ids.contains(next.id()) && !visited.contains_key(next.id()) {
                let mut next_chain = curr_chain.clone();
                next_chain.push(next.name().to_owned());
                visited.insert(next.id(), next_chain);
                queue.push_back(next.id());
            }
        }
    }

    visited.remove(root_id);
    visited
}
