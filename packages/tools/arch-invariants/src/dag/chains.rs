//! Transitive dependency-chain resolution over `guppy`'s `CargoSet` across target triples.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;

use super::{platform_spec, TARGET_TRIPLES_NATIVE};

/// Shortest transitive dependency chains reachable from `root_id` using `guppy`'s `CargoSet`
/// feature-graph resolver (`InitialsPlatform::ProcMacrosOnTarget` + `StandardFeatures::All`)
/// across every platform in `triples`, PLUS iterative expansion of workspace `[build-dependencies]`
/// and workspace proc-macro dependencies across native targets (still excluding third-party
/// build-script dependencies like `skia-bindings -> serde_json`).
pub(crate) fn transitive_chains<'g>(
    graph: &'g PackageGraph,
    root_id: &'g PackageId,
    include_dev: bool,
    triples: &[&'static str],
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

    let mut active_ids: BTreeSet<&'g PackageId> = BTreeSet::new();
    active_ids.insert(root_pkg.id());

    for &triple in triples {
        let target = platform_spec(triple);
        let mut opts = CargoOptions::new();
        opts.set_include_dev(include_dev)
            .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
            .set_target_platform(target)
            .set_host_platform(host_linux.clone());
        if let Ok(cargo_set) = CargoSet::new(initials.clone(), features_only.clone(), &opts) {
            for pid in cargo_set
                .target_features()
                .to_package_set()
                .package_ids(DependencyDirection::Forward)
            {
                active_ids.insert(pid);
            }
        }
    }

    // Iteratively expand workspace `[build-dependencies]` and workspace edges targeting
    // `proc-macro = true` crates across native platforms (while excluding third-party build
    // scripts like `skia-bindings -> serde_json`).
    let mut expanded_ws_host_roots: BTreeSet<&'g PackageId> = BTreeSet::new();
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
                let is_ws_build = link.build().is_present();
                let is_ws_proc_macro = link.to().is_proc_macro()
                    && (if pid == root_id {
                        include_dev || !link.dev_only()
                    } else {
                        !link.dev_only()
                    });
                if (is_ws_build || is_ws_proc_macro)
                    && expanded_ws_host_roots.insert(link.to().id())
                {
                    next_roots.push(link.to().id());
                }
            }
        }
        if next_roots.is_empty() {
            break;
        }
        let Ok(bset) = graph.resolve_ids(next_roots) else {
            break;
        };
        let b_initials = bset.to_feature_set(StandardFeatures::All);
        for &triple in TARGET_TRIPLES_NATIVE {
            let target = platform_spec(triple);
            let mut opts = CargoOptions::new();
            opts.set_include_dev(false)
                .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
                .set_target_platform(target)
                .set_host_platform(host_linux.clone());
            if let Ok(cargo_set) = CargoSet::new(b_initials.clone(), features_only.clone(), &opts) {
                for pid in cargo_set
                    .target_features()
                    .to_package_set()
                    .package_ids(DependencyDirection::Forward)
                {
                    active_ids.insert(pid);
                }
            }
        }
    }

    // Reconstruct shortest readable dependency chains restricted to `active_ids`.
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
            let allow_edge = if curr_id == root_id {
                include_dev || !link.dev_only()
            } else if curr_pkg.in_workspace() {
                !link.dev_only()
            } else {
                link.normal().is_present()
            };
            if !allow_edge {
                continue;
            }
            let next = link.to();
            if active_ids.contains(next.id()) && !visited.contains_key(next.id()) {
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
