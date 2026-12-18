//! Fullstack framework RPC/server/query layer purity and workspace-wide `fnv` crate ban,
//! enforced via `guppy`'s `CargoSet` feature + target-spec resolver across all supported target
//! families (target + host build/proc-macro graphs) with deterministic shortest-chain reporting.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph, PackageSet};
use guppy::platform::{EnabledTernary, PlatformSpec};
use guppy::PackageId;

use crate::dag::{platform_spec, rel_manifest, workspace_rel_dir};
use crate::Violation;

/// `(target, host)` triple pairs evaluated by `CargoSet` so target-gated dependencies across
/// desktop, mobile, browser WASM, WASI P2 edge, and BSD — plus native Linux/macOS/Windows
/// build-scripts and proc-macros — are all caught, while impossible non-target rustc cfg flags
/// (e.g. Cryspen's formal-verification `cfg(hax)` inside `libcrux-intrinsics`) and disabled
/// optional third-party features do not cause false positives.
const RPC_TARGET_HOST_TRIPLES: &[(&str, &str)] = &[
    ("x86_64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"),
    ("aarch64-apple-darwin", "aarch64-apple-darwin"),
    ("x86_64-pc-windows-msvc", "x86_64-pc-windows-msvc"),
    ("wasm32-unknown-unknown", "x86_64-unknown-linux-gnu"),
    ("wasm32-wasip2", "x86_64-unknown-linux-gnu"),
    ("aarch64-linux-android", "x86_64-unknown-linux-gnu"),
    ("aarch64-apple-ios", "aarch64-apple-darwin"),
    ("x86_64-unknown-freebsd", "x86_64-unknown-linux-gnu"),
];

fn rpc_platform_specs() -> Vec<(PlatformSpec, PlatformSpec)> {
    RPC_TARGET_HOST_TRIPLES
        .iter()
        .map(|&(target, host)| (platform_spec(target), platform_spec(host)))
        .collect()
}

fn collect_cargo_set_ids<'g>(
    graph: &'g PackageGraph,
    roots: &PackageSet<'g>,
    specs: &[(PlatformSpec, PlatformSpec)],
    out: &mut BTreeSet<&'g PackageId>,
) {
    let fg = graph.feature_graph();
    let initials = roots.to_feature_set(StandardFeatures::All);
    let features_only = fg.resolve_none();
    for (target, host) in specs {
        let mut opts = CargoOptions::new();
        opts.set_include_dev(false)
            .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
            .set_target_platform(target.clone())
            .set_host_platform(host.clone());
        let cargo_set = CargoSet::new(initials.clone(), features_only.clone(), &opts)
            .expect("guppy CargoSet resolution must succeed for RPC purity check");
        for pid in cargo_set
            .target_features()
            .to_package_set()
            .package_ids(DependencyDirection::Forward)
            .chain(
                cargo_set
                    .host_features()
                    .to_package_set()
                    .package_ids(DependencyDirection::Forward),
            )
        {
            out.insert(pid);
        }
    }
}

fn collect_active_ids<'g>(
    graph: &'g PackageGraph,
    roots: &PackageSet<'g>,
    specs: &[(PlatformSpec, PlatformSpec)],
) -> BTreeSet<&'g PackageId> {
    let mut active_ids: BTreeSet<&'g PackageId> = roots
        .package_ids(DependencyDirection::Forward)
        .collect();
    collect_cargo_set_ids(graph, roots, specs, &mut active_ids);

    // Also expand workspace `[build-dependencies]` iteratively (matching `dag.rs`) so workspace
    // crates declaring build deps without an explicit `custom-build` target metadata entry still
    // have transitive build chains resolved across native hosts without pulling unenabled optional
    // third-party build-dependencies.
    let native_specs = &specs[..specs.len().min(3)];
    let mut expanded_build_roots: BTreeSet<&'g PackageId> = BTreeSet::new();
    loop {
        let mut next_roots: Vec<&'g PackageId> = Vec::new();
        for &pid in &active_ids {
            let Ok(pkg) = graph.metadata(pid) else {
                continue;
            };
            if !pkg.in_workspace() {
                continue;
            }
            for link in pkg.direct_links() {
                if link.build().is_present()
                    && specs
                        .iter()
                        .any(|(t, _)| link.build().status().enabled_on(t) != EnabledTernary::Disabled)
                    && expanded_build_roots.insert(link.to().id())
                {
                    next_roots.push(link.to().id());
                }
            }
        }
        if next_roots.is_empty() {
            break;
        }
        let bset = graph
            .resolve_ids(next_roots)
            .expect("workspace build-dependency ids must resolve in PackageGraph");
        collect_cargo_set_ids(graph, &bset, native_specs, &mut active_ids);
    }

    active_ids
}

/// Resolves all active non-dev (`normal` + `build` + proc-macro) dependency chains reachable from
/// `root_id` under `StandardFeatures::All` across `specs`, returning deterministic shortest
/// dependency chains.
fn resolved_non_dev_chains<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    specs: &[(PlatformSpec, PlatformSpec)],
) -> BTreeMap<&'g PackageId, Vec<String>> {
    let Ok(root_pkg) = graph.metadata(root_id) else {
        return BTreeMap::new();
    };
    let Ok(root_set) = graph.resolve_ids([root_id]) else {
        return BTreeMap::new();
    };
    let active_ids = collect_active_ids(graph, &root_set, specs);

    let mut visited: BTreeMap<&'g PackageId, Vec<String>> = BTreeMap::new();
    let mut queue: VecDeque<&'g PackageId> = VecDeque::new();
    visited.insert(root_pkg.id(), vec![root_pkg.name().to_string()]);
    queue.push_back(root_pkg.id());

    while let Some(curr_id) = queue.pop_front() {
        let Some(curr_chain) = visited.get(curr_id).cloned() else {
            continue;
        };
        let Ok(curr_pkg) = graph.metadata(curr_id) else {
            continue;
        };
        let mut targets: Vec<(&'g PackageId, &'g str)> = curr_pkg
            .direct_links()
            .filter(|link| {
                !link.dev_only()
                    && active_ids.contains(link.to().id())
                    && specs.iter().any(|(t, _)| {
                        link.normal().status().enabled_on(t) != EnabledTernary::Disabled
                            || link.build().status().enabled_on(t) != EnabledTernary::Disabled
                    })
            })
            .map(|link| (link.to().id(), link.to().name()))
            .collect();
        targets.sort_unstable_by(|a, b| a.1.cmp(b.1).then_with(|| a.0.cmp(b.0)));
        for (next_id, next_name) in targets {
            if visited.contains_key(next_id) {
                continue;
            }
            let mut next_chain = curr_chain.clone();
            next_chain.push(next_name.to_string());
            visited.insert(next_id, next_chain);
            queue.push_back(next_id);
        }
    }
    visited.remove(root_pkg.id());
    visited
}

/// Bans:
/// 1. `packages/core/*` -> `packages/framework/*` dependencies (direct or transitive).
/// 2. Runtime/build `serde_json` in fullstack RPC/server/query/ssr/rpc-*/http-*/API crates.
/// 3. Runtime `axum` coupling in `packages/framework/http-*`, `packages/framework/rpc-*`, and the
///    `packages/framework/ssr` orchestrator (dev-only allowed).
/// 4. Runtime/UI/platform crates (`wstd`, `tokio`, `hyper`, `hyper-util`, `axum`, `tower`,
///    `tower-service`, `mio`, `web-sys`, `wasm-bindgen`) in sans-I/O
///    crates (`rpc`, `server`, `query`, `examples/fullstack-issues/api`) and in
///    `packages/framework/http-wasip2` (edge WASI P2 adapter must stay zero-tokio/hyper/wstd).
pub fn check_framework_rpc_server_purity(graph: &PackageGraph) -> Vec<Violation> {
    let specs = rpc_platform_specs();
    let non_browser_specs: Vec<(PlatformSpec, PlatformSpec)> = RPC_TARGET_HOST_TRIPLES
        .iter()
        .filter(|&&(target, _)| target != "wasm32-unknown-unknown")
        .map(|&(target, host)| (platform_spec(target), platform_spec(host)))
        .collect();
    let mut violations = Vec::new();
    let mut scanned_fw = 0usize;

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };

        // 1. Core crates must never depend on packages/framework/*.
        if dir.starts_with("packages/core/") {
            for (dep_id, chain) in resolved_non_dev_chains(graph, pkg.id(), &specs) {
                if let Ok(dep) = graph.metadata(dep_id)
                    && workspace_rel_dir(&dep)
                        .is_some_and(|dep_dir| dep_dir.starts_with("packages/framework/"))
                {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        "Core crate under packages/core/* must not depend on packages/framework/*",
                    ));
                }
            }
        }

        // 2. Fullstack RPC/server/query/sync/ssr/rpc-*/sync-*/http-* and shared example API crates ban runtime serde_json.
        let is_http_adapter = dir.starts_with("packages/framework/http-");
        let is_http_wasip2 = dir == "packages/framework/http-wasip2";
        let is_rpc_ext = dir.starts_with("packages/framework/rpc-");
        let is_sync_ext = dir.starts_with("packages/framework/sync-");
        let is_sync_view = dir == "packages/framework/sync-view";
        let is_sync_web = dir == "packages/framework/sync-web";
        let is_ssr_orchestrator = dir == "packages/framework/ssr";
        let is_query_ui = dir == "packages/framework/query-view";
        let is_sans_io = matches!(
            dir.as_str(),
            "packages/framework/rpc"
                | "packages/framework/server"
                | "packages/framework/query"
                | "packages/framework/sync"
                | "examples/fullstack-issues/api"
        );
        if !is_http_adapter
            && !is_rpc_ext
            && !is_sync_ext
            && !is_ssr_orchestrator
            && !is_query_ui
            && !is_sans_io
        {
            continue;
        }
        if dir.starts_with("packages/framework/") {
            scanned_fw += 1;
        }

        let chains = resolved_non_dev_chains(graph, pkg.id(), &specs);
        for (dep_id, chain) in &chains {
            let Ok(dep) = graph.metadata(dep_id) else {
                continue;
            };
            let dep_name = dep.name();
            if dep_name == "serde_json" {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    "Runtime/build `serde_json` dependency is banned in fullstack RPC/server/SSR/sync/API crates",
                ));
            }
            // 3. HTTP adapters (`packages/framework/http-*`), RPC extensions (`packages/framework/rpc-*`),
            //    sync extensions (`packages/framework/sync-*`), and the SSR orchestrator
            //    (`packages/framework/ssr`) must stay free of runtime `axum` coupling (axum is
            //    allowed only as a dev-dependency to verify mountability).
            if (is_http_adapter || is_rpc_ext || is_sync_ext || is_ssr_orchestrator)
                && dep_name == "axum"
            {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "HTTP/RPC/SSR crate `{}` must not take a runtime dependency on `axum`; stay framework-agnostic on `http::Response` / `tower_service::Service`",
                        pkg.name()
                    ),
                ));
            }
            // 4. Sans-I/O crates (`rpc`, `server`, `query`, shared API) and the WASI P2 edge
            //    adapter (`packages/framework/http-wasip2`) must stay free of Tokio/Hyper/Tower/
            //    WSTD/UI/Browser runtime dependencies.
            let banned_non_edge_runtime = matches!(
                dep_name,
                "wstd"
                    | "tokio"
                    | "hyper"
                    | "hyper-util"
                    | "tower"
                    | "tower-service"
                    | "mio"
                    | "smol"
                    | "async-std"
                    | "tungstenite"
                    | "tokio-tungstenite"
                    | "web-sys"
                    | "wasm-bindgen"
            );
            let banned_sans_io_only = matches!(dep_name, "axum" | "wasip2" | "wasi");
            if is_sans_io && (banned_non_edge_runtime || banned_sans_io_only) {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "Sans-I/O crate `{}` must not depend on `{dep_name}`; place platform/runtime adapters in leaf crates",
                        pkg.name()
                    ),
                ));
            } else if is_http_wasip2 && banned_non_edge_runtime {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "WASI P2 adapter `{}` must not depend on `{dep_name}`; stay directly on `wasip2` + `nativeview-server`",
                        pkg.name()
                    ),
                ));
            } else if is_sync_view
                && matches!(
                    dep_name,
                    "wstd"
                        | "tokio"
                        | "hyper"
                        | "hyper-util"
                        | "tower"
                        | "tower-service"
                        | "mio"
                        | "smol"
                        | "async-std"
                        | "tungstenite"
                        | "tokio-tungstenite"
                        | "web-sys"
                        | "wasm-bindgen"
                        | "js-sys"
                        | "wasip2"
                        | "wasi"
                )
            {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "Portable sync bridge `{}` must not depend on `{dep_name}`",
                        pkg.name()
                    ),
                ));
            } else if is_sync_web
                && matches!(
                    dep_name,
                    "wstd"
                        | "tokio"
                        | "hyper"
                        | "hyper-util"
                        | "tower"
                        | "tower-service"
                        | "mio"
                        | "smol"
                        | "async-std"
                        | "tungstenite"
                        | "tokio-tungstenite"
                        | "wasip2"
                        | "wasi"
                )
            {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "Browser sync adapter `{}` must not depend on `{dep_name}`",
                        pkg.name()
                    ),
                ));
            }
        }

        // Enforce that browser-WASM crates (`web-sys`, `wasm-bindgen`, `js-sys`) in `nativeview-sync-web`
        // stay strictly gated to `wasm32-unknown-unknown` (never pulled on native or `wasm32-wasip2`).
        if is_sync_web {
            for (dep_id, chain) in resolved_non_dev_chains(graph, pkg.id(), &non_browser_specs) {
                if let Ok(dep) = graph.metadata(dep_id)
                    && matches!(dep.name(), "web-sys" | "wasm-bindgen" | "js-sys")
                {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        chain.join(" -> "),
                        format!(
                            "Browser sync adapter `{}` must gate `{}` strictly to `cfg(all(target_arch = \"wasm32\", target_os = \"unknown\"))`",
                            pkg.name(),
                            dep.name()
                        ),
                    ));
                }
            }
        }
    }

    assert!(
        scanned_fw >= 3,
        "expected >= 3 fullstack framework crates under packages/framework/ (rpc, server, http-*), found {scanned_fw}"
    );
    violations
}

/// Returns `true` iff `packages/framework/sync` is a registered workspace member in `graph`.
pub fn workspace_has_sync_crate(graph: &PackageGraph) -> bool {
    graph
        .workspace()
        .iter()
        .any(|pkg| workspace_rel_dir(&pkg).as_deref() == Some("packages/framework/sync"))
}

/// Returns `true` iff `packages/framework/sync-view` and `packages/framework/sync-web` are both
/// registered workspace members in `graph`.
pub fn workspace_has_sync_view_and_web_crates(graph: &PackageGraph) -> bool {
    let mut has_view = false;
    let mut has_web = false;
    for pkg in graph.workspace().iter() {
        match workspace_rel_dir(&pkg).as_deref() {
            Some("packages/framework/sync-view") => has_view = true,
            Some("packages/framework/sync-web") => has_web = true,
            _ => {}
        }
    }
    has_view && has_web
}

/// Returns `true` iff `packages/framework/sync-server` is a registered workspace member in `graph`.
pub fn workspace_has_sync_server_crate(graph: &PackageGraph) -> bool {
    graph
        .workspace()
        .iter()
        .any(|pkg| workspace_rel_dir(&pkg).as_deref() == Some("packages/framework/sync-server"))
}

/// Narrow allowlist of crates permitted to inherit an unavoidable upstream `fnv` edge:
/// - Optional HTTP/2 server transport crates (`hyperium/h2 -> fnv`, tracked in `docs/UPSTREAM.md`).
/// - `packages/framework/ai-genai`, the HTTP LLM client adapter (`genai -> reqwest` always enables
///   `http2`, so `reqwest -> h2 -> fnv`); it is the only crate that links `genai`.
/// - `packages/modules/shader/compiler`, `packages/modules/shader/macros`, `packages/tools/cli`,
///   and `packages/tools/xtask` (`wesl 0.6 -> wgsl-parse -> logos -> logos-derive -> logos-codegen -> fnv`,
///   compile-time proc-macro only, zero runtime or wasm linkage; tracked in `docs/UPSTREAM.md`).
/// - `packages/framework/guest-wasm`, `packages/framework/companion`, and Companion host wrappers
///   (`wasmtime 51.0.1 -> cranelift-codegen / wasmtime-environ -> gimli 0.33 (write) -> fnv`,
///   tracked in `docs/UPSTREAM.md`).
fn allowed_upstream_fnv_wrappers(dir: &str) -> &'static [&'static str] {
    if matches!(
        dir,
        "packages/nativeview"
            | "packages/framework/http-hyper"
            | "packages/framework/ai-genai"
            | "packages/framework/sync-server"
            | "packages/framework/ssr"
    ) || (dir.starts_with("examples/") && dir.ends_with("/server"))
    {
        return &["h2"];
    }
    if matches!(
        dir,
        "packages/modules/shader/compiler"
            | "packages/modules/shader/macros"
            | "packages/tools/cli"
            | "packages/tools/xtask"
    ) {
        return &["logos-codegen"];
    }
    if matches!(
        dir,
        "packages/framework/guest-wasm"
            | "packages/framework/companion"
            | "packages/framework/companion/android"
            | "packages/framework/companion/runtime"
    ) {
        return &["gimli"];
    }
    &[]
}

/// Returns `true` iff every active non-dev incoming edge into `fnv` inside `root_id`'s resolved
/// graph comes exclusively from `allowed_wrappers` (never a direct workspace dependency on `fnv`,
/// never any other transitive crate).
fn fnv_reached_exclusively_via<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    specs: &[(PlatformSpec, PlatformSpec)],
    allowed_wrappers: &[&str],
) -> bool {
    if allowed_wrappers.is_empty() {
        return false;
    }
    let Ok(root_set) = graph.resolve_ids([root_id]) else {
        return false;
    };
    let active_ids = collect_active_ids(graph, &root_set, specs);
    let mut saw_allowed_edge = false;
    for &pid in &active_ids {
        let Ok(pkg) = graph.metadata(pid) else {
            continue;
        };
        for link in pkg.direct_links() {
            if link.dev_only() || link.to().name() != "fnv" || !active_ids.contains(link.to().id())
            {
                continue;
            }
            let enabled = specs.iter().any(|(t, _)| {
                link.normal().status().enabled_on(t) != EnabledTernary::Disabled
                    || link.build().status().enabled_on(t) != EnabledTernary::Disabled
            });
            if !enabled {
                continue;
            }
            if allowed_wrappers.contains(&pkg.name()) && !pkg.in_workspace() {
                saw_allowed_edge = true;
            } else {
                return false;
            }
        }
    }
    saw_allowed_edge
}

/// Ensures zero workspace packages take a direct or transitive runtime/build dependency on `fnv`,
/// permitting ONLY the narrow unavoidable upstream `h2 -> fnv`, `logos-codegen -> fnv`
/// (compile-time proc-macro only), and `gimli -> fnv` (Wasmtime Cranelift unwind writer) allowlists.
pub fn check_zero_fnv_crate_dep(graph: &PackageGraph) -> Vec<Violation> {
    let specs = rpc_platform_specs();
    let ws = graph.resolve_workspace();
    let ws_active = collect_active_ids(graph, &ws, &specs);
    let workspace_uses_fnv = ws_active
        .iter()
        .any(|pid| graph.metadata(pid).is_ok_and(|p| p.name() == "fnv"));
    if !workspace_uses_fnv {
        return Vec::new();
    }

    let mut violations = Vec::new();
    for pkg in graph.workspace().iter() {
        let dir = workspace_rel_dir(&pkg);
        let allowed = dir
            .as_deref()
            .map(allowed_upstream_fnv_wrappers)
            .unwrap_or(&[]);
        let exempt = fnv_reached_exclusively_via(graph, pkg.id(), &specs, allowed);
        for (dep_id, chain) in resolved_non_dev_chains(graph, pkg.id(), &specs) {
            if let Ok(dep) = graph.metadata(dep_id)
                && dep.name() == "fnv"
                && !exempt
            {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    "The `fnv` crate is banned workspace-wide (except narrow upstream `h2 -> fnv`, `logos-codegen -> fnv`, and `gimli -> fnv` allowlist); standardize on `xxh64`",
                ));
            }
        }
    }
    violations
}
