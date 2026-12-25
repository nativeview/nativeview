//! Ensures `packages/*` library/tool crates stay decoupled from internal `examples/*` apps.
//!
//! Specifically:
//! - No crate under `packages/` may depend (directly or transitively, normal, build, or
//!   dev-dependency, on ANY target `cfg(...)` triple) on any `examples/*` crate.
//! - `packages/tools/cli` (`nativeview-cli`) additionally MUST have zero direct or transitive
//!   dependencies (including dev-dependencies and arbitrary `cfg(...)` target-gated edges) on
//!   `nativeview-docs` or `nativeview-ui` — EXCEPT a direct `default-features = false,
//!   features = ["source-catalog"]` link to `nativeview-ui` / `nativeview-blocks` (zero widgets,
//!   zero runtime UI deps, pure `include_str!` source catalog for `nv add`) — so `nv prerender`
//!   stays generic and `codegen abi` stays fast.
//!
//! Walks `PackageGraph` links target-agnostically (catching `ios`, `android`, `tvos`,
//! `wasm32-wasip2`, renamed dependencies, and arbitrary `cfg(...)` edges) and asserts a
//! non-vacuous workspace scan (`saw_cli && scanned > 0`).

use std::collections::{BTreeMap, VecDeque};

use guppy::graph::{PackageGraph, PackageLink};
use guppy::PackageId;

use crate::dag::{rel_manifest, workspace_rel_dir};
use crate::Violation;

/// True iff a direct Cargo link enables ONLY `source-catalog` (zero default features, zero
/// build/dev edges, zero runtime widget features).
fn is_source_catalog_only_link(link: PackageLink<'_>) -> bool {
    let normal = link.normal();
    if !normal.is_present() || link.build().is_present() || link.dev().is_present() {
        return false;
    }
    if !normal.default_features().is_never() {
        return false;
    }
    let mut feats = normal.features();
    feats.next() == Some("source-catalog") && feats.next().is_none()
}

/// Target-agnostic BFS across all resolved links from `root_id` with `include_dev = true` at the
/// root and all non-dev-only links (`normal` + `build`) on transitive hops.
pub(crate) fn target_agnostic_chains<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
) -> BTreeMap<&'g PackageId, Vec<String>> {
    target_agnostic_chains_where(graph, root_id, |_, _| true)
}

fn target_agnostic_chains_where<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    mut follow: impl FnMut(&'g PackageId, PackageLink<'g>) -> bool,
) -> BTreeMap<&'g PackageId, Vec<String>> {
    let Ok(root_pkg) = graph.metadata(root_id) else {
        return BTreeMap::new();
    };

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
            // Root checks ALL edge kinds (normal, build, dev) across ALL target cfg(...) predicates;
            // transitive hops follow all normal + build edges (dev-deps of a transitive dep are
            // never compiled when building `root_pkg`).
            let allow_edge = curr_id == root_id || !link.dev_only();
            if !allow_edge || !follow(curr_id, link) {
                continue;
            }
            let next = link.to();
            if !visited.contains_key(next.id()) {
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

pub fn check_packages_zero_example_deps(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut scanned = 0usize;
    let mut saw_cli = false;

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if !dir.starts_with("packages/") {
            continue;
        }
        scanned += 1;
        let is_cli = dir == "packages/tools/cli";
        if is_cli {
            saw_cli = true;
        }

        let chains = target_agnostic_chains_where(graph, pkg.id(), |curr_id, link| {
            !(is_cli
                && curr_id == pkg.id()
                && matches!(link.to().name(), "nativeview-ui" | "nativeview-blocks")
                && is_source_catalog_only_link(link))
        });
        for (dep_id, chain) in chains {
            let Ok(dep) = graph.metadata(dep_id) else {
                continue;
            };
            let Some(dep_dir) = workspace_rel_dir(&dep) else {
                continue;
            };
            if dep_dir.starts_with("examples/") {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "Crate `{}` under packages/ must not depend on example app `{}` ({dep_dir})",
                        pkg.name(),
                        dep.name()
                    ),
                ));
            } else if is_cli && matches!(dep.name(), "nativeview-docs" | "nativeview-ui") {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    chain.join(" -> "),
                    format!(
                        "`packages/tools/cli` must stay decoupled from `{}` so `codegen abi` and `prerender` stay fast and app-agnostic",
                        dep.name()
                    ),
                ));
            }
        }
    }

    if scanned == 0 {
        violations.push(Violation::new(
            "Cargo.toml",
            1,
            "packages/*",
            "vacuous pass guard: zero workspace crates matched `packages/*`",
        ));
    }
    if !saw_cli {
        violations.push(Violation::new(
            "Cargo.toml",
            1,
            "packages/tools/cli",
            "vacuous pass guard: `packages/tools/cli` was not found in workspace metadata",
        ));
    }

    violations
}
