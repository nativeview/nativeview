//! Permanent `[INV:zero-runtime-class-parsing]` mechanical DAG guard.
//!
//! Ensures `nativeview-style-syntax` (Tailwind CSS v4 / Uniwind utility class & CSS `@theme`
//! parser) stays compile-time/tooling-only and is never linked as a normal runtime dependency of
//! `nativeview-style`, `nativeview-view`, `nativeview-ui`, `nativeview-tables`,
//! `nativeview-engine`, `nativeview-layout`, `nativeview-runtime`, or any `packages/backends/*`
//! crate.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;

use crate::Violation;

use super::{platform_spec, rel_manifest, workspace_rel_dir, TARGET_TRIPLES_ALL};

/// Crate name of the compile-time utility & CSS `@theme` parser.
pub const STYLE_SYNTAX_CRATE: &str = "nativeview-style-syntax";

/// Core/framework runtime crates that must never link `nativeview-style-syntax` into target
/// binaries (proc-macro / build / dev dependencies are permitted because they never ship at
/// runtime).
pub const FORBIDDEN_STYLE_SYNTAX_RUNTIME_CRATES: &[&str] = &[
    "nativeview-style",
    "nativeview-view",
    "nativeview-ui",
    "nativeview-tables",
    "nativeview-engine",
    "nativeview-layout",
    "nativeview-runtime",
];

/// Workspace crates permitted to declare a normal (non-dev, non-build) dependency on
/// `nativeview-style-syntax` (class translation, proc-macros, CLI, xtask, arch-invariants).
pub const ALLOWED_STYLE_SYNTAX_CONSUMERS: &[&str] = &[
    "nativeview-style-syntax",
    "nativeview-style-lower",
    "nativeview-style-macros",
    "nativeview-view-macros",
    "nativeview-cli",
    // The editor and CLI share this tooling-only source analyzer.
    "nativeview-lsp",
    "nativeview-xtask",
    "nativeview-arch-invariants",
];

/// Shortest transitive **target runtime** normal dependency chains reachable from `root_id` across
/// `TARGET_TRIPLES_ALL`, excluding dev-dependencies, build-dependencies, and host-only
/// `proc-macro` subgraphs.
fn runtime_normal_chains<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
) -> BTreeMap<&'g PackageId, Vec<String>> {
    let fg = graph.feature_graph();
    let Ok(root_pkg) = graph.metadata(root_id) else {
        return BTreeMap::new();
    };
    let Ok(root_set) = graph.resolve_ids([root_id]) else {
        return BTreeMap::new();
    };
    let initials = root_set.to_feature_set(StandardFeatures::All);
    let features_only = fg.resolve_none();
    let host_linux = platform_spec("x86_64-unknown-linux-gnu");

    let mut active_target_ids: BTreeSet<&'g PackageId> = BTreeSet::new();
    active_target_ids.insert(root_pkg.id());

    for &triple in TARGET_TRIPLES_ALL {
        let target = platform_spec(triple);
        let mut opts = CargoOptions::new();
        opts.set_include_dev(false)
            .set_initials_platform(InitialsPlatform::Standard)
            .set_target_platform(target)
            .set_host_platform(host_linux.clone());
        if let Ok(cargo_set) = CargoSet::new(initials.clone(), features_only.clone(), &opts) {
            for pid in cargo_set
                .target_features()
                .to_package_set()
                .package_ids(DependencyDirection::Forward)
            {
                active_target_ids.insert(pid);
            }
        }
    }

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
        for link in curr_pkg.direct_links() {
            if !link.normal().is_present() {
                continue;
            }
            let next = link.to();
            if next.is_proc_macro() {
                continue;
            }
            if active_target_ids.contains(next.id()) && !visited.contains_key(next.id()) {
                let mut next_chain = curr_chain.clone();
                next_chain.push(next.name().to_string());
                visited.insert(next.id(), next_chain);
                queue.push_back(next.id());
            }
        }
    }

    visited.remove(root_id);
    visited
}

/// Enforces `[INV:zero-runtime-class-parsing]` across the Cargo workspace graph.
pub fn check_zero_runtime_class_parsing(graph: &PackageGraph) -> Vec<Violation> {
    let mut violations = Vec::new();

    for pkg in graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        let mut seen_snippets: BTreeSet<String> = BTreeSet::new();

        // 1. Direct normal dependency allowlist across all workspace crates.
        if !ALLOWED_STYLE_SYNTAX_CONSUMERS.contains(&pkg.name()) {
            for link in pkg.direct_links() {
                if link.to().name() == STYLE_SYNTAX_CRATE && link.normal().is_present() {
                    let snippet = format!("{} -> {STYLE_SYNTAX_CRATE}", pkg.name());
                    if seen_snippets.insert(snippet.clone()) {
                        violations.push(Violation::new(
                            rel_manifest(&pkg),
                            1,
                            snippet,
                            format!(
                                "Normal runtime dependency on `{STYLE_SYNTAX_CRATE}` is forbidden in `{}` ([INV:zero-runtime-class-parsing]); only proc-macro and CLI/tooling crates may consume it",
                                pkg.name()
                            ),
                        ));
                    }
                }
            }
        }

        // 2. Transitive target-runtime check for forbidden core/UI/backend runtime crates.
        let is_forbidden_runtime = FORBIDDEN_STYLE_SYNTAX_RUNTIME_CRATES.contains(&pkg.name())
            || dir.starts_with("packages/backends/");
        if is_forbidden_runtime {
            for (dep_id, chain) in runtime_normal_chains(graph, pkg.id()) {
                if let Ok(dep) = graph.metadata(dep_id)
                    && dep.name() == STYLE_SYNTAX_CRATE
                {
                    let snippet = chain.join(" -> ");
                    if seen_snippets.insert(snippet.clone()) {
                        violations.push(Violation::new(
                            rel_manifest(&pkg),
                            1,
                            snippet,
                            format!(
                                "Transitive runtime dependency on `{STYLE_SYNTAX_CRATE}` is forbidden in `{}` ([INV:zero-runtime-class-parsing]); keep utility/CSS parsing strictly at compile time",
                                pkg.name()
                            ),
                        ));
                    }
                }
            }
        }
    }

    violations
}
