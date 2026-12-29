//! Mechanical `[INV:publish-closure-clean]` invariant for the Wave 1 crates.io publish closure:
//! 1. Every workspace crate explicitly sets `publish = false` OR satisfies crates.io metadata
//!    (`description`, `license`, `repository`, `homepage`, `readme` file, and `version`).
//! 2. Zero crates with `publish != false` have any direct or transitive normal, build, or optional
//!    dependency on any `publish = false` crate, and all normal/build workspace dependencies carry
//!    an explicit version requirement (`!= "*"`).
//! 3. Zero crates with `publish != false` have a `dev-dependency` on a `publish = false` crate
//!    carrying a version requirement (`!= "*"`), and root `[workspace.dependencies]` never sets
//!    `version` on a `publish = false` workspace crate.
//! 4. Zero crates with `publish != false` have `build.rs`, `[[bench]]`, `#[path = "..."]`, or
//!    `include_str!`/`include_bytes!` references escaping their own crate directory, or `[[bench]]`
//!    targets importing a `publish = false` workspace crate (such as `nativeview_test_support`).
//! 5. `nativeview-cli` has zero direct or transitive non-dev dependency on `skia-safe`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use guppy::graph::{BuildTargetId, PackageGraph, PackageMetadata};

mod escapes;
mod readme;
#[cfg(test)]
mod tests;

pub use escapes::{
    relative_path_escapes_crate, scan_build_rs_escapes, scan_rust_include_and_path_escapes,
};
use escapes::scan_rust_escapes_memoized;
use crate::ast_layout::file_contains_ident;
use crate::dag::{self, TARGET_TRIPLES_ALL};
use crate::{RepoIndex, Violation};
use readme::check_readme_image_urls;

const CLI_BANNED_CRATES: &[&str] = &["skia-safe"];

/// Enforces `[INV:publish-closure-clean]` across the entire Cargo workspace.
pub fn check_publish_closure_clean(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let graph = &idx.graph;

    let mut non_publishable_names: BTreeSet<String> = BTreeSet::new();
    let mut non_publishable_idents: BTreeMap<String, String> = BTreeMap::new();
    let mut publishable_pkgs: Vec<PackageMetadata<'_>> = Vec::new();

    for pkg in graph.workspace().iter() {
        if pkg.publish().is_never() {
            non_publishable_names.insert(pkg.name().to_owned());
            non_publishable_idents.insert(pkg.name().replace('-', "_"), pkg.name().to_owned());
        } else {
            publishable_pkgs.push(pkg);
        }
    }

    assert!(
        !publishable_pkgs.is_empty(),
        "expected publishable Wave 1 workspace crates for [INV:publish-closure-clean]"
    );

    // Check root `[workspace.dependencies]` does not stamp `version` onto `publish = false` crates.
    if let Some(root_toml) = idx.read_text("Cargo.toml") {
        check_root_workspace_dep_versions(&root_toml, &non_publishable_names, &mut violations);
    }

    for pkg in &publishable_pkgs {
        let Some(crate_dir) = dag::workspace_rel_dir(pkg) else {
            continue;
        };
        let manifest_rel = format!("{crate_dir}/Cargo.toml");

        check_crates_io_metadata(idx, pkg, &crate_dir, &manifest_rel, &mut violations);
        check_publishable_deps(graph, pkg, &manifest_rel, &mut violations);
        check_crate_source_escapes_and_benches(
            idx,
            pkg,
            &crate_dir,
            &non_publishable_idents,
            &mut violations,
        );

        if pkg.name() == "nativeview-cli" {
            check_cli_zero_skia(graph, pkg, &manifest_rel, &mut violations);
        }
    }

    violations
}

/// Checks root `[workspace.dependencies]` for any `publish = false` crate that declares `version`.
pub fn check_root_workspace_dep_versions(
    root_toml: &str,
    non_publishable: &BTreeSet<String>,
    violations: &mut Vec<Violation>,
) {
    let Ok(parsed) = toml::from_str::<toml::Value>(root_toml) else {
        return;
    };
    let Some(deps) = parsed
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table)
    else {
        return;
    };
    for (dep_key, spec) in deps {
        let pkg_name = spec
            .get("package")
            .and_then(toml::Value::as_str)
            .unwrap_or(dep_key.as_str());
        if non_publishable.contains(pkg_name)
            && spec.get("version").and_then(toml::Value::as_str).is_some()
        {
            violations.push(Violation::new(
                "Cargo.toml",
                1,
                format!("[workspace.dependencies] {dep_key}"),
                format!(
                    "`publish = false` workspace crate `{pkg_name}` must not set `version` in root `[workspace.dependencies]` (otherwise `cargo package` retains it as a crates.io dev-dependency)"
                ),
            ));
        }
    }
}

fn check_crates_io_metadata(
    idx: &RepoIndex,
    pkg: &PackageMetadata<'_>,
    crate_dir: &str,
    manifest_rel: &str,
    violations: &mut Vec<Violation>,
) {
    if pkg.description().is_none_or(|d| d.trim().is_empty()) {
        violations.push(Violation::new(
            manifest_rel,
            1,
            pkg.name(),
            "Publishable crate is missing non-empty `package.description` (or set `publish = false`)",
        ));
    }
    if pkg.license().is_none_or(|l| l.trim().is_empty()) {
        violations.push(Violation::new(
            manifest_rel,
            1,
            pkg.name(),
            "Publishable crate is missing `package.license` (or set `publish = false`)",
        ));
    }
    if pkg.repository().is_none_or(|r| r.trim().is_empty()) {
        violations.push(Violation::new(
            manifest_rel,
            1,
            pkg.name(),
            "Publishable crate is missing `package.repository` (or set `publish = false`)",
        ));
    }
    if pkg.homepage().is_none_or(|h| h.trim().is_empty()) {
        violations.push(Violation::new(
            manifest_rel,
            1,
            pkg.name(),
            "Publishable crate is missing `package.homepage` (or set `publish = false`)",
        ));
    }
    match pkg.readme() {
        None => {
            violations.push(Violation::new(
                manifest_rel,
                1,
                pkg.name(),
                "Publishable crate is missing `package.readme` (or set `publish = false`)",
            ));
        }
        Some(readme_rel) => {
            let full = format!("{crate_dir}/{}", readme_rel.as_str().replace('\\', "/"));
            match idx.read_text(&full) {
                None => {
                    violations.push(Violation::new(
                        manifest_rel,
                        1,
                        format!("readme = \"{}\"", readme_rel.as_str()),
                        format!("Publishable crate references missing readme `{full}`"),
                    ));
                }
                Some(readme_text) => check_readme_image_urls(&full, &readme_text, violations),
            }
        }
    }
    if idx
        .read_text(manifest_rel)
        .is_some_and(|raw| !raw.contains("[package.metadata.docs.rs]"))
    {
        violations.push(Violation::new(
            manifest_rel,
            1,
            pkg.name(),
            "Publishable crate is missing `[package.metadata.docs.rs]` configuration",
        ));
    }
}

fn check_publishable_deps(
    graph: &PackageGraph,
    pkg: &PackageMetadata<'_>,
    manifest_rel: &str,
    violations: &mut Vec<Violation>,
) {
    // 1. Direct links: check missing version on publishable workspace deps, and versioned dev-deps on `publish = false`.
    for link in pkg.direct_links() {
        let dep = link.to();
        if !dep.in_workspace() {
            continue;
        }
        let is_non_dev = link.normal().is_present() || link.build().is_present();
        let req_str = link.version_req().to_string();
        if is_non_dev && !dep.publish().is_never() && req_str == "*" {
            violations.push(Violation::new(
                manifest_rel,
                1,
                format!("{} -> {}", pkg.name(), dep.name()),
                format!(
                    "Publishable crate `{}` depends on workspace crate `{}` without an explicit `version` requirement",
                    pkg.name(),
                    dep.name()
                ),
            ));
        }
        if link.dev().is_present() && dep.publish().is_never() && req_str != "*" {
            violations.push(Violation::new(
                manifest_rel,
                1,
                format!("[dev-dependencies] {} = \"{req_str}\"", dep.name()),
                format!(
                    "Publishable crate `{}` has a versioned dev-dependency on `publish = false` crate `{}` (remove `version` so `cargo package` strips it)",
                    pkg.name(),
                    dep.name()
                ),
            ));
        }
        if link.dev().is_present() && dep.id() == pkg.id() && req_str != "*" {
            violations.push(Violation::new(
                manifest_rel,
                1,
                format!("[dev-dependencies] {} = \"{req_str}\"", dep.name()),
                format!(
                    "Publishable crate `{}` has a versioned self-dev-dependency (use `{{ path = \".\", features = [...] }}` without `version` so `cargo package` strips it)",
                    pkg.name()
                ),
            ));
        }
    }

    // 2. Direct + transitive normal/build/optional closure over workspace crates: zero `publish = false`.
    let mut visited: BTreeSet<&guppy::PackageId> = BTreeSet::new();
    let mut queue: VecDeque<(&guppy::PackageId, Vec<String>)> = VecDeque::new();
    visited.insert(pkg.id());
    queue.push_back((pkg.id(), vec![pkg.name().to_owned()]));

    while let Some((curr_id, chain)) = queue.pop_front() {
        let Ok(curr_pkg) = graph.metadata(curr_id) else {
            continue;
        };
        for link in curr_pkg.direct_links() {
            if link.dev_only() {
                continue;
            }
            let next = link.to();
            if !next.in_workspace() {
                continue;
            }
            if next.publish().is_never() {
                let mut bad_chain = chain.clone();
                bad_chain.push(next.name().to_owned());
                violations.push(Violation::new(
                    manifest_rel,
                    1,
                    bad_chain.join(" -> "),
                    format!(
                        "Publishable crate `{}` has a normal/build/optional dependency on `publish = false` crate `{}`",
                        pkg.name(),
                        next.name()
                    ),
                ));
                continue;
            }
            if visited.insert(next.id()) {
                let mut next_chain = chain.clone();
                next_chain.push(next.name().to_owned());
                queue.push_back((next.id(), next_chain));
            }
        }
    }
}

fn check_crate_source_escapes_and_benches(
    idx: &RepoIndex,
    pkg: &PackageMetadata<'_>,
    crate_dir: &str,
    non_publishable_idents: &BTreeMap<String, String>,
    violations: &mut Vec<Violation>,
) {
    // 1. Check `build.rs` for parent-directory (`..`) path escapes.
    let build_rs_rel = format!("{crate_dir}/build.rs");
    if let Some(src) = idx.read_text(&build_rs_rel) {
        scan_build_rs_escapes(&build_rs_rel, &src, violations);
    }

    // 2. Check all `.rs` files inside `crate_dir` for escaping `include_str!`, `include_bytes!`, and `#[path = "..."]`.
    //    Skip files that belong to a nested sub-package with its own `Cargo.toml` (Cargo excludes
    //    sub-packages automatically during `cargo package`).
    for rel in idx.rs_files_under(crate_dir) {
        let rel_in_crate = rel
            .strip_prefix(crate_dir)
            .and_then(|s| s.strip_prefix('/'))
            .unwrap_or(&rel);
        let in_nested_pkg = Path::new(rel_in_crate)
            .ancestors()
            .skip(1)
            .any(|anc| {
                let s = anc.to_string_lossy();
                !s.is_empty() && idx.read_text(&format!("{crate_dir}/{s}/Cargo.toml")).is_some()
            });
        if in_nested_pkg {
            continue;
        }
        let Some(src) = idx.read_text_arc(&rel) else {
            continue;
        };
        if !src.contains("include_str") && !src.contains("include_bytes") && !src.contains("path") {
            continue;
        }
        let hits = scan_rust_escapes_memoized(&rel, rel_in_crate, &src);
        violations.extend(hits.iter().cloned());
    }

    // 3. Check `[[bench]]` targets (both declared build targets and `benches/*.rs`) for imports of `publish = false` crates.
    let mut bench_files: BTreeSet<String> = idx.rs_files_under(&format!("{crate_dir}/benches")).into_iter().collect();
    let ws_root = idx.graph.workspace().root().as_std_path();
    for target in pkg.build_targets() {
        if matches!(target.id(), BuildTargetId::Benchmark(_)) {
            let p = target.path().as_str().replace('\\', "/");
            let rel = crate::rel_path(ws_root, Path::new(&p));
            bench_files.insert(rel);
        }
    }
    for bench_rel in bench_files {
        if !bench_rel.starts_with(&format!("{crate_dir}/")) {
            violations.push(Violation::new(
                &bench_rel,
                1,
                bench_rel.clone(),
                format!(
                    "Publishable crate `{}` declares `[[bench]]` target outside `{crate_dir}/`",
                    pkg.name()
                ),
            ));
            continue;
        }
        if let Some(src) = idx.read_text_arc(&bench_rel) {
            for (ident, crate_name) in non_publishable_idents {
                if src.contains(ident.as_str()) && file_contains_ident(&src, ident) {
                    violations.push(Violation::new(
                        &bench_rel,
                        1,
                        format!("{ident} ({crate_name})"),
                        format!(
                            "Publishable crate `{}` has `[[bench]]` target importing `publish = false` crate `{crate_name}` (relocate into `packages/tools/bench`)",
                            pkg.name()
                        ),
                    ));
                }
            }
        }
    }
}

fn check_cli_zero_skia(
    graph: &PackageGraph,
    cli_pkg: &PackageMetadata<'_>,
    manifest_rel: &str,
    violations: &mut Vec<Violation>,
) {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (dep_id, chain) in dag::transitive_chains(graph, cli_pkg.id(), false, TARGET_TRIPLES_ALL) {
        if let Ok(dep) = graph.metadata(dep_id)
            && CLI_BANNED_CRATES.contains(&dep.name())
        {
            let snippet = chain.join(" -> ");
            if seen.insert(snippet.clone()) {
                violations.push(Violation::new(
                    manifest_rel,
                    1,
                    snippet,
                    format!(
                        "`nativeview-cli` must remain slim/pure-Rust with zero direct or transitive `{}` dependency (move workspace-only tooling to `nativeview-xtask`)",
                        dep.name()
                    ),
                ));
            }
        }
    }
}
