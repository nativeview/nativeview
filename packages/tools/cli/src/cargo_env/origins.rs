//! Cycle-safe `origins` feature discovery for `nv dev`, including wrapper `cdylib` crates
//! (`[INV:app-export-leaf-only]`) around workspace or local path-dependency app crates.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use super::metadata::{CargoMetadata, CargoNormalDep, CargoPackageInfo};

/// Direct NativeView entry crates whose `origins` feature turns on source-location recording,
/// ordered from highest-level umbrella to lowest-level view layer.
pub(crate) const CORE_NV_ORIGINS_CRATES: [&str; 3] = [
    "nativeview",
    "nativeview-app",
    "nativeview-view",
];

/// Broader NativeView crate set whose `origins` feature enables engine source-location recording.
const KNOWN_NV_ORIGINS_CRATES: [&str; 8] = [
    "nativeview",
    "nativeview-app",
    "nativeview-view",
    "nativeview-ui",
    "nativeview-primitives",
    "nativeview-store",
    "nativeview-reactive",
    "nativeview-style",
];

/// Cargo package and feature flags `nv dev` adds so `origins` source-location recording is active
/// for a `cdylib` app crate (including wrapper `cdylib` crates around an inner app).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DevOriginsPlan {
    /// Feature tokens passed to `--features` (e.g. `["origins"]`, `["my_app/origins"]`, or
    /// `["nativeview-app/origins"]`).
    pub features: Vec<String>,
    /// Additional workspace member package name(s) passed via `-p <pkg>` when `origins` must be
    /// activated on a transitive workspace dependency that the `cdylib` crate does not directly
    /// depend on.
    pub extra_packages: Vec<String>,
}

/// Resolves the exact Cargo `--features` and optional extra `-p` workspace packages needed to
/// activate NativeView `origins` recording for `root` during `nv dev`.
///
/// Resolution order:
/// 1. Explicit `origins` feature on `root` itself -> `["origins"]` (preserves user overrides).
/// 2. Direct normal non-optional dependency on `nativeview`, `nativeview-app`, or `nativeview-view`
///    -> `["<used_as>/origins"]`.
/// 3. Direct normal non-optional local (workspace or path) dependency that declares `origins`
///    (preferring crates that reach NativeView, split-`cdylib` parent directories, and name
///    matches) -> `["<used_as>/origins"]`. Works for both workspace members and external path deps
///    without altering `default-features`.
/// 4. Transitive cycle-safe BFS over normal dependencies for a reachable workspace member `P`
///    whose `default` feature set is safe to select alongside `root` (either `P` has no non-empty
///    `default` feature, or an active edge into `P` already enables `default-features = true`):
///    - `P` declares `origins` -> `-p <P.name> --features <P.name>/origins`
///    - `P` directly links `nativeview` / `nativeview-app` / `nativeview-view` (even as an
///      external crates.io dependency) -> `-p <P.name> --features <used_as>/origins`
/// 5. Graceful fallback (`DevOriginsPlan::default()`) when no valid Cargo feature wiring exists.
pub fn resolve_dev_origins(meta: &CargoMetadata, root: &CargoPackageInfo) -> DevOriginsPlan {
    // 1. Explicit user override on the cdylib crate itself always wins.
    if root.has_feature("origins") {
        return DevOriginsPlan {
            features: vec!["origins".to_owned()],
            extra_packages: Vec::new(),
        };
    }

    // 2. Direct core NativeView framework dependency on the cdylib crate.
    if let Some(dep) = find_direct_core_nv_dep(root) {
        return DevOriginsPlan {
            features: vec![format!("{}/origins", dep.used_as)],
            extra_packages: Vec::new(),
        };
    }

    let index = GraphIndex::build(meta);
    let root_reaches_nv = index.reaches_nv(root);

    // 3. Direct normal non-optional local (workspace or path) dependency of `root` declaring `origins`.
    let mut direct_candidates: Vec<(DirectRank, String)> = Vec::new();
    for dep in root.deps.iter().filter(|d| !d.optional) {
        let Some(target) = index.resolve_dep(root, dep) else {
            continue;
        };
        if target.id == root.id || !target.has_feature("origins") {
            continue;
        }
        let is_local = index.is_local_dep(root, dep, target);
        let is_known_nv = KNOWN_NV_ORIGINS_CRATES.contains(&target.name.as_str());
        if !is_local && !is_known_nv {
            continue;
        }
        let nv_hops = index.min_hops_to_nv(target);
        let reaches_nv = nv_hops.is_some();
        if root_reaches_nv && !reaches_nv {
            continue;
        }
        let rank = DirectRank {
            reaches_nv,
            is_parent_dir: is_parent_manifest_dir(root, target),
            name_affinity: has_wrapper_name_affinity(&root.name, &target.name),
            nv_hops: nv_hops.unwrap_or(usize::MAX),
            used_as: dep.used_as.clone(),
        };
        direct_candidates.push((rank, format!("{}/origins", dep.used_as)));
    }
    if !direct_candidates.is_empty() {
        direct_candidates.sort_by(|a, b| a.0.cmp_best(&b.0));
        return DevOriginsPlan {
            features: vec![direct_candidates[0].1.clone()],
            extra_packages: Vec::new(),
        };
    }

    // 4. Transitive cycle-safe BFS over normal dependencies for a safe workspace member target.
    let traversal = index.traverse_from(root);
    let mut transitive_candidates: Vec<(TransitiveRank, DevOriginsPlan)> = Vec::new();

    for (pkg_id, hops) in &traversal.distances {
        if *pkg_id == root.id.as_str() {
            continue;
        }
        let Some(pkg) = index.by_id.get(pkg_id).copied() else {
            continue;
        };
        if !index.workspace_members.contains(pkg.id.as_str()) {
            continue;
        }
        if !pkg.has_rlib && pkg.cdylib_name.is_none() {
            continue;
        }
        let default_safe =
            !pkg.default_features_non_empty || traversal.default_active.contains(pkg.id.as_str());
        if !default_safe {
            continue;
        }

        let is_core_nv = CORE_NV_ORIGINS_CRATES.contains(&pkg.name.as_str());
        let core_priority = CORE_NV_ORIGINS_CRATES
            .iter()
            .position(|&name| name == pkg.name.as_str())
            .unwrap_or(usize::MAX);

        if pkg.has_feature("origins") {
            // Avoid shadowing if `root` has a direct dependency (required or optional) aliased
            // to `pkg.name` that points to a different crate.
            if root_shadows_feature_target(root, &pkg.name, &pkg.name) {
                continue;
            }
            let nv_hops = index.min_hops_to_nv(pkg);
            if root_reaches_nv && nv_hops.is_none() {
                continue;
            }
            let rank = TransitiveRank {
                is_parent_dir: is_parent_manifest_dir(root, pkg),
                name_affinity: has_wrapper_name_affinity(&root.name, &pkg.name),
                is_core_nv,
                declares_origins: true,
                core_priority,
                hops: *hops,
                pkg_name: pkg.name.clone(),
            };
            let plan = DevOriginsPlan {
                features: vec![format!("{}/origins", pkg.name)],
                extra_packages: vec![pkg.name.clone()],
            };
            transitive_candidates.push((rank, plan));
        } else if let Some(nv_dep) = find_direct_core_nv_dep(pkg) {
            if root_shadows_feature_target(root, &nv_dep.used_as, &nv_dep.name) {
                continue;
            }
            let nv_priority = CORE_NV_ORIGINS_CRATES
                .iter()
                .position(|&name| name == nv_dep.name.as_str())
                .unwrap_or(usize::MAX);
            let rank = TransitiveRank {
                is_parent_dir: is_parent_manifest_dir(root, pkg),
                name_affinity: has_wrapper_name_affinity(&root.name, &pkg.name),
                is_core_nv,
                declares_origins: false,
                core_priority: nv_priority,
                hops: *hops,
                pkg_name: pkg.name.clone(),
            };
            let plan = DevOriginsPlan {
                features: vec![format!("{}/origins", nv_dep.used_as)],
                extra_packages: vec![pkg.name.clone()],
            };
            transitive_candidates.push((rank, plan));
        }
    }

    if !transitive_candidates.is_empty() {
        transitive_candidates.sort_by(|a, b| a.0.cmp_best(&b.0));
        return transitive_candidates[0].1.clone();
    }

    // 5. Graceful fallback when no valid Cargo feature wiring exists.
    DevOriginsPlan::default()
}

pub(crate) fn find_direct_core_nv_dep(pkg: &CargoPackageInfo) -> Option<&CargoNormalDep> {
    CORE_NV_ORIGINS_CRATES.into_iter().find_map(|crate_name| {
        pkg.deps
            .iter()
            .find(|dep| !dep.optional && dep.name == crate_name)
    })
}

fn root_shadows_feature_target(root: &CargoPackageInfo, token: &str, expected_pkg: &str) -> bool {
    root.deps
        .iter()
        .any(|d| d.used_as == token && d.name != expected_pkg)
}

fn is_parent_manifest_dir(root: &CargoPackageInfo, candidate: &CargoPackageInfo) -> bool {
    let (Some(root_dir), Some(cand_dir)) = (root.manifest_dir(), candidate.manifest_dir()) else {
        return false;
    };
    let Some(parent) = root_dir.parent() else {
        return false;
    };
    paths_match(parent, cand_dir)
}

/// `true` when `a` and `b` name the same file or directory, also through symbolic links.
pub(crate) fn paths_match(a: &Path, b: &Path) -> bool {
    a == b
        || match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(ca), Ok(cb)) => ca == cb,
            _ => false,
        }
}

fn has_wrapper_name_affinity(root_name: &str, dep_name: &str) -> bool {
    fn strip_wrapper(s: &str) -> &str {
        s.strip_suffix("-cdylib")
            .or_else(|| s.strip_suffix("_cdylib"))
            .unwrap_or(s)
    }
    fn strip_app(s: &str) -> &str {
        s.strip_suffix("-app")
            .or_else(|| s.strip_suffix("_app"))
            .unwrap_or(s)
    }
    let rn = strip_wrapper(root_name);
    let dn = strip_app(dep_name);
    rn == dep_name || root_name == dn || rn == dn
}

#[derive(Debug, Clone)]
struct DirectRank {
    reaches_nv: bool,
    is_parent_dir: bool,
    name_affinity: bool,
    nv_hops: usize,
    used_as: String,
}

impl DirectRank {
    fn cmp_best(&self, other: &Self) -> std::cmp::Ordering {
        other
            .reaches_nv
            .cmp(&self.reaches_nv)
            .then_with(|| other.is_parent_dir.cmp(&self.is_parent_dir))
            .then_with(|| other.name_affinity.cmp(&self.name_affinity))
            .then_with(|| self.nv_hops.cmp(&other.nv_hops))
            .then_with(|| self.used_as.cmp(&other.used_as))
    }
}

#[derive(Debug, Clone)]
struct TransitiveRank {
    is_parent_dir: bool,
    name_affinity: bool,
    is_core_nv: bool,
    declares_origins: bool,
    core_priority: usize,
    hops: usize,
    pkg_name: String,
}

impl TransitiveRank {
    fn cmp_best(&self, other: &Self) -> std::cmp::Ordering {
        other
            .is_parent_dir
            .cmp(&self.is_parent_dir)
            .then_with(|| other.name_affinity.cmp(&self.name_affinity))
            .then_with(|| other.is_core_nv.cmp(&self.is_core_nv))
            .then_with(|| other.declares_origins.cmp(&self.declares_origins))
            .then_with(|| self.core_priority.cmp(&other.core_priority))
            .then_with(|| self.hops.cmp(&other.hops))
            .then_with(|| self.pkg_name.cmp(&other.pkg_name))
    }
}

struct Traversal<'a> {
    distances: HashMap<&'a str, usize>,
    default_active: HashSet<&'a str>,
}

struct GraphIndex<'a> {
    meta: &'a CargoMetadata,
    by_id: HashMap<&'a str, &'a CargoPackageInfo>,
    workspace_members: HashSet<&'a str>,
}

impl<'a> GraphIndex<'a> {
    fn build(meta: &'a CargoMetadata) -> Self {
        let by_id = meta.packages.iter().map(|p| (p.id.as_str(), p)).collect();
        let workspace_members = meta.workspace_members.iter().map(String::as_str).collect();
        Self {
            meta,
            by_id,
            workspace_members,
        }
    }

    fn is_local_dep(
        &self,
        parent: &CargoPackageInfo,
        dep: &CargoNormalDep,
        target: &CargoPackageInfo,
    ) -> bool {
        if dep.path.is_some() || self.workspace_members.contains(target.id.as_str()) {
            return true;
        }
        if let Some(target_dir) = target.manifest_dir()
            && parent.path_deps.iter().any(|p| paths_match(p, target_dir))
        {
            return true;
        }
        false
    }

    fn resolve_dep(
        &self,
        parent: &'a CargoPackageInfo,
        dep: &CargoNormalDep,
    ) -> Option<&'a CargoPackageInfo> {
        if let Some(resolved_ids) = self.meta.resolve_deps.get(parent.id.as_str()) {
            if let Some(found) = resolved_ids
                .iter()
                .filter_map(|id| self.by_id.get(id.as_str()).copied())
                .find(|p| {
                    p.name == dep.name
                        && dep
                            .path
                            .as_deref()
                            .is_none_or(|dp| p.manifest_dir().is_some_and(|md| paths_match(dp, md)))
                })
            {
                return Some(found);
            }
            if let Some(found) = resolved_ids
                .iter()
                .filter_map(|id| self.by_id.get(id.as_str()).copied())
                .find(|p| p.name == dep.name)
            {
                return Some(found);
            }
        }
        if let Some(dep_path) = dep.path.as_deref()
            && let Some(found) = self
                .meta
                .packages
                .iter()
                .find(|p| p.name == dep.name && p.manifest_dir().is_some_and(|md| paths_match(dep_path, md)))
        {
            return Some(found);
        }
        self.meta
            .packages
            .iter()
            .find(|p| p.name == dep.name && self.workspace_members.contains(p.id.as_str()))
            .or_else(|| self.meta.packages.iter().find(|p| p.name == dep.name))
    }

    fn dep_matches_target(dep: &CargoNormalDep, target: &CargoPackageInfo) -> bool {
        dep.name == target.name
            && dep
                .path
                .as_deref()
                .is_none_or(|dp| target.manifest_dir().is_some_and(|md| paths_match(dp, md)))
    }

    fn edge_uses_default_features(pkg: &CargoPackageInfo, target: &CargoPackageInfo) -> bool {
        let matching: Vec<&CargoNormalDep> = pkg
            .deps
            .iter()
            .filter(|d| Self::dep_matches_target(d, target))
            .collect();
        if matching.is_empty() {
            return true;
        }
        // Any always-linked edge with default-features = true guarantees `default` is active.
        if matching.iter().any(|d| !d.optional && d.uses_default_features) {
            return true;
        }
        // If `target` is only reached through resolved optional dep(s), `default` is guaranteed
        // active only when every matching optional edge keeps `default-features = true`.
        matching.iter().all(|d| d.optional && d.uses_default_features)
    }

    fn neighbors(&self, pkg: &'a CargoPackageInfo) -> Vec<(&'a CargoPackageInfo, bool)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        if let Some(resolved_ids) = self.meta.resolve_deps.get(pkg.id.as_str()) {
            for id in resolved_ids {
                if let Some(target) = self.by_id.get(id.as_str()).copied()
                    && seen.insert(target.id.as_str())
                {
                    let uses_default = Self::edge_uses_default_features(pkg, target);
                    out.push((target, uses_default));
                }
            }
            return out;
        }
        for dep in pkg.deps.iter().filter(|d| !d.optional) {
            if let Some(target) = self.resolve_dep(pkg, dep)
                && seen.insert(target.id.as_str())
            {
                out.push((target, dep.uses_default_features));
            }
        }
        out
    }

    fn traverse_from(&self, start: &'a CargoPackageInfo) -> Traversal<'a> {
        let mut distances: HashMap<&'a str, usize> = HashMap::new();
        let mut queue: VecDeque<(&'a CargoPackageInfo, usize)> = VecDeque::new();
        distances.insert(start.id.as_str(), 0);
        queue.push_back((start, 0));

        while let Some((pkg, dist)) = queue.pop_front() {
            for (next, _) in self.neighbors(pkg) {
                if !distances.contains_key(next.id.as_str()) {
                    distances.insert(next.id.as_str(), dist + 1);
                    queue.push_back((next, dist + 1));
                }
            }
        }

        // Across all reachable edges (including diamond paths), Cargo unifies `default` whenever
        // ANY reachable edge enables `default-features = true`.
        let mut default_active: HashSet<&'a str> = HashSet::new();
        for &pkg_id in distances.keys() {
            let Some(pkg) = self.by_id.get(pkg_id).copied() else {
                continue;
            };
            for (next, uses_default) in self.neighbors(pkg) {
                if uses_default {
                    default_active.insert(next.id.as_str());
                }
            }
        }

        Traversal {
            distances,
            default_active,
        }
    }

    fn reaches_nv(&self, start: &'a CargoPackageInfo) -> bool {
        self.min_hops_to_nv(start).is_some()
    }

    fn min_hops_to_nv(&self, start: &'a CargoPackageInfo) -> Option<usize> {
        let mut visited: HashSet<&'a str> = HashSet::new();
        let mut queue: VecDeque<(&'a CargoPackageInfo, usize)> = VecDeque::new();
        visited.insert(start.id.as_str());
        queue.push_back((start, 0));

        while let Some((pkg, dist)) = queue.pop_front() {
            if KNOWN_NV_ORIGINS_CRATES.contains(&pkg.name.as_str()) {
                return Some(dist);
            }
            if pkg
                .deps
                .iter()
                .any(|d| !d.optional && KNOWN_NV_ORIGINS_CRATES.contains(&d.name.as_str()))
                || pkg.origins_targets.iter().any(|target| {
                    let head = target.split('/').next().unwrap_or("");
                    let head = head.strip_prefix("dep:").unwrap_or(head).trim_end_matches('?');
                    KNOWN_NV_ORIGINS_CRATES.contains(&head)
                })
            {
                return Some(dist + 1);
            }
            for (next, _) in self.neighbors(pkg) {
                if visited.insert(next.id.as_str()) {
                    queue.push_back((next, dist + 1));
                }
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "origins_tests.rs"]
mod tests;
