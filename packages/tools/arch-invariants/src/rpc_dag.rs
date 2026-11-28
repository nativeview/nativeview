//! Fullstack framework RPC/server/query layer purity and workspace-wide `fnv` crate ban,
//! enforced via a deterministic cfg-agnostic BFS over all declared non-dev (`normal` + `build`)
//! links in `guppy`'s `PackageGraph`.

use std::collections::{BTreeMap, VecDeque};

use guppy::graph::PackageGraph;
use guppy::PackageId;

use crate::dag::{rel_manifest, workspace_rel_dir};
use crate::Violation;

/// Deterministic cfg-agnostic BFS over all declared non-dev (`normal` + `build`) links in `graph`
/// regardless of `cfg(...)` target predicate, guaranteeing that target-gated dependencies (e.g.
/// `[target.'cfg(target_os = "wasi")'.dependencies]`) and transitive build-script edges cannot
/// bypass purity checks.
fn non_dev_chains_all_cfgs<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
) -> BTreeMap<&'g PackageId, Vec<String>> {
    let Ok(root_pkg) = graph.metadata(root_id) else {
        return BTreeMap::new();
    };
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
            .filter(|link| !link.dev_only())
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
///    `tower-service`, `mio`, `dioxus-core`, `dioxus`, `web-sys`, `wasm-bindgen`) in sans-I/O
///    crates (`rpc`, `server`, `query`, `examples/fullstack-issues/api`) and in
///    `packages/framework/http-wasip2` (edge WASI P2 adapter must stay zero-tokio/hyper/wstd).
pub fn check_framework_rpc_server_purity(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned_fw = 0usize;

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };

        // 1. Core crates must never depend on packages/framework/*.
        if dir.starts_with("packages/core/") {
            for (dep_id, chain) in non_dev_chains_all_cfgs(graph, pkg.id()) {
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

        // 2. Fullstack RPC/server/query/ssr/rpc-*/http-* and shared example API crates ban runtime serde_json.
        let is_http_adapter = dir.starts_with("packages/framework/http-");
        let is_http_wasip2 = dir == "packages/framework/http-wasip2";
        let is_rpc_ext = dir.starts_with("packages/framework/rpc-");
        let is_ssr_orchestrator = dir == "packages/framework/ssr";
        let is_query_ui = dir == "packages/framework/query-dioxus";
        let is_sans_io = matches!(
            dir.as_str(),
            "packages/framework/rpc"
                | "packages/framework/server"
                | "packages/framework/query"
                | "examples/fullstack-issues/api"
        );
        if !is_http_adapter
            && !is_rpc_ext
            && !is_ssr_orchestrator
            && !is_query_ui
            && !is_sans_io
        {
            continue;
        }
        if dir.starts_with("packages/framework/") {
            scanned_fw += 1;
        }

        let chains = non_dev_chains_all_cfgs(graph, pkg.id());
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
                    "Runtime/build `serde_json` dependency is banned in fullstack RPC/server/SSR/API crates",
                ));
            }
            // 3. HTTP adapters (`packages/framework/http-*`), RPC extensions (`packages/framework/rpc-*`),
            //    and the SSR orchestrator (`packages/framework/ssr`) must stay free of runtime `axum`
            //    coupling (axum is allowed only as a dev-dependency to verify mountability).
            if (is_http_adapter || is_rpc_ext || is_ssr_orchestrator) && dep_name == "axum" {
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
                    | "dioxus-core"
                    | "dioxus"
                    | "web-sys"
                    | "wasm-bindgen"
            );
            if is_sans_io && (banned_non_edge_runtime || dep_name == "axum") {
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
                        "WASI P2 adapter `{}` must not depend on `{dep_name}`; stay directly on `wasip2` + `nve-server`",
                        pkg.name()
                    ),
                ));
            }
        }
    }

    assert!(
        scanned_fw >= 3,
        "expected >= 3 fullstack framework crates under packages/framework/ (rpc, server, http-*), found {scanned_fw}"
    );
    violations
}

/// Ensures zero workspace packages take a direct or transitive runtime/build dependency on `fnv`.
pub fn check_zero_fnv_crate_dep(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    for pkg in graph.workspace().iter() {
        for (dep_id, chain) in non_dev_chains_all_cfgs(graph, pkg.id()) {
            if let Ok(dep) = graph.metadata(dep_id)
                && dep.name() == "fnv"
            {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    "The `fnv` crate is banned workspace-wide; standardize on `xxh64`",
                ));
            }
        }
    }
    violations
}
