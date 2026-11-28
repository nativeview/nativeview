//! Ensures `packages/*` library/tool crates stay decoupled from internal `examples/*` apps.
//!
//! Specifically:
//! - `packages/tools/cli` (`nve-cli`) MUST have zero direct or transitive dependencies (including
//!   dev-dependencies) on `examples/*`, `nve-docs`, or `nve-ui` so `nve prerender` stays generic
//!   and `cargo run -p nve-cli -- codegen abi` never compiles example apps or UI kits.
//! - No crate under `packages/` may have a non-dev dependency on `examples/*`.

use guppy::graph::PackageGraph;

use crate::dag::{rel_manifest, transitive_chains, workspace_rel_dir, TARGET_TRIPLES_ALL};
use crate::Violation;

pub fn check_packages_zero_example_deps(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if !dir.starts_with("packages/") {
            continue;
        }
        let is_cli = dir == "packages/tools/cli";
        for (dep_id, chain) in transitive_chains(graph, pkg.id(), is_cli, TARGET_TRIPLES_ALL) {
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
            } else if is_cli && matches!(dep.name(), "nve-docs" | "nve-ui") {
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

    violations
}
