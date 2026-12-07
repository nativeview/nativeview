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
use std::path::{Component, Path};

use guppy::graph::{BuildTargetId, PackageGraph, PackageMetadata};
use syn::visit::{self, Visit};

use crate::ast_layout::file_contains_ident;
use crate::dag::{self, TARGET_TRIPLES_ALL};
use crate::{RepoIndex, Violation};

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

fn check_readme_image_urls(readme_path: &str, text: &str, violations: &mut Vec<Violation>) {
    for (idx, line) in text.lines().enumerate() {
        let mut rest = line;
        while let Some(pos) = rest.find("![") {
            let after = &rest[pos + 2..];
            let Some(mid) = after.find("](") else { break };
            let url_part = &after[mid + 2..];
            let Some(end) = url_part.find(')') else { break };
            let url = url_part[..end].trim();
            if !url.is_empty() && !url.starts_with("https://") {
                violations.push(Violation::new(
                    readme_path,
                    idx + 1,
                    line,
                    format!("Publishable crate README image `{url}` must use an absolute `https://` URL for crates.io"),
                ));
            }
            rest = &url_part[end + 1..];
        }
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
    for rel in idx.rs_files_under(crate_dir) {
        let Some(src) = idx.read_text_arc(&rel) else {
            continue;
        };
        if !src.contains("include_str") && !src.contains("include_bytes") && !src.contains("path") {
            continue;
        }
        let rel_in_crate = rel
            .strip_prefix(crate_dir)
            .and_then(|s| s.strip_prefix('/'))
            .unwrap_or(&rel);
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

/// Returns `true` when joining `literal_path` onto `file_rel_in_crate`'s parent escapes the crate root.
pub fn relative_path_escapes_crate(file_rel_in_crate: &str, literal_path: &str) -> bool {
    let lit = Path::new(literal_path);
    if lit.is_absolute() {
        return true;
    }
    let parent = Path::new(file_rel_in_crate).parent().unwrap_or(Path::new(""));
    let mut depth: isize = 0;
    for comp in parent.components().chain(lit.components()) {
        match comp {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            Component::RootDir | Component::Prefix(_) => return true,
        }
    }
    false
}

/// Scans `build.rs` string literals for `..` parent-directory traversal outside the crate root.
pub fn scan_build_rs_escapes(rel: &str, src: &str, violations: &mut Vec<Violation>) {
    if !src.contains("..") {
        return;
    }
    let Ok(ast) = syn::parse_file(src) else {
        return;
    };
    struct BuildEscapeScan<'a> {
        rel: &'a str,
        violations: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for BuildEscapeScan<'_> {
        fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
            let val = node.value();
            let has_parent_segment = Path::new(&val)
                .components()
                .any(|c| matches!(c, Component::ParentDir));
            if has_parent_segment {
                self.violations.push(Violation::new(
                    self.rel,
                    node.span().start().line,
                    val,
                    "Publishable crate `build.rs` must not reference parent (`..`) paths outside its crate root",
                ));
            }
        }
    }
    let mut scan = BuildEscapeScan { rel, violations };
    scan.visit_file(&ast);
}

/// Memoized wrapper around [`scan_rust_include_and_path_escapes`] keyed by `(rel, rel_in_crate, src)`.
fn scan_rust_escapes_memoized(rel: &str, rel_in_crate: &str, src: &str) -> std::sync::Arc<[Violation]> {
    crate::source::memo::memo_file_scan_ctx(
        "publish_closure_escapes",
        rel,
        rel_in_crate,
        src,
        |r, s| {
            let mut local = Vec::new();
            scan_rust_include_and_path_escapes(r, rel_in_crate, s, &mut local);
            local
        },
    )
}

/// Scans a Rust file for `include_str!(...)`, `include_bytes!(...)`, or `#[path = "..."]`
/// literals that resolve outside the crate directory.
pub fn scan_rust_include_and_path_escapes(
    rel: &str,
    rel_in_crate: &str,
    src: &str,
    violations: &mut Vec<Violation>,
) {
    if !src.contains("include_str") && !src.contains("include_bytes") && !src.contains("path") {
        return;
    }
    let Ok(ast) = syn::parse_file(src) else {
        return;
    };
    struct EscapeScan<'a> {
        rel: &'a str,
        rel_in_crate: &'a str,
        violations: &'a mut Vec<Violation>,
    }
    impl<'ast> Visit<'ast> for EscapeScan<'_> {
        fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
            if attr.path().is_ident("path")
                && let syn::Meta::NameValue(nv) = &attr.meta
                && let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(s),
                    ..
                }) = &nv.value
                && relative_path_escapes_crate(self.rel_in_crate, &s.value())
            {
                self.violations.push(Violation::new(
                    self.rel,
                    s.span().start().line,
                    format!("#[path = \"{}\"]", s.value()),
                    "Publishable crate `#[path = ...]` attribute escapes crate directory",
                ));
            }
            visit::visit_attribute(self, attr);
        }

        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            let is_include = mac
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "include_str" || s.ident == "include_bytes");
            if is_include
                && let Ok(lit) = syn::parse2::<syn::LitStr>(mac.tokens.clone())
                && relative_path_escapes_crate(self.rel_in_crate, &lit.value())
            {
                let name = mac
                    .path
                    .segments
                    .last()
                    .map(|s| s.ident.to_string())
                    .unwrap_or_default();
                self.violations.push(Violation::new(
                    self.rel,
                    lit.span().start().line,
                    format!("{name}!(\"{}\")", lit.value()),
                    "Publishable crate `include_str!`/`include_bytes!` escapes crate directory (breaks `cargo package`)",
                ));
            }
            visit::visit_macro(self, mac);
        }
    }
    let mut scan = EscapeScan {
        rel,
        rel_in_crate,
        violations,
    };
    scan.visit_file(&ast);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_path_escape_allows_in_crate_readme_and_rejects_parent_escape() {
        assert!(!relative_path_escapes_crate("src/lib.rs", "../README.md"));
        assert!(!relative_path_escapes_crate(
            "src/frontend/stack.rs",
            "../../tests/fixtures/realistic_hybrid.rs"
        ));
        assert!(relative_path_escapes_crate(
            "src/lib.rs",
            "../../modules/clipboard/src/spec.rs"
        ));
        assert!(relative_path_escapes_crate(
            "tests/e2e.rs",
            "../../../other/fixture.rs"
        ));
        assert!(relative_path_escapes_crate("src/lib.rs", "/etc/passwd"));
    }

    #[test]
    fn detects_root_workspace_version_on_non_publishable_dep() {
        let toml = r#"
[workspace.dependencies]
nativeview-abi = { version = "0.1.0", path = "packages/core/abi" }
nativeview-test-support = { version = "0.1.0", path = "packages/tools/test-support" }
"#;
        let non_pub = BTreeSet::from(["nativeview-test-support".to_owned()]);
        let mut violations = Vec::new();
        check_root_workspace_dep_versions(toml, &non_pub, &mut violations);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].snippet.contains("nativeview-test-support"));
    }

    #[test]
    fn detects_build_rs_and_include_str_escapes() {
        let mut v_build = Vec::new();
        scan_build_rs_escapes(
            "packages/tools/cli/build.rs",
            r#"fn main() { let _ = std::path::Path::new("../../modules"); }"#,
            &mut v_build,
        );
        assert_eq!(v_build.len(), 1);

        let mut v_inc = Vec::new();
        scan_rust_include_and_path_escapes(
            "packages/core/codegen/tests/t.rs",
            "tests/t.rs",
            r#"
const OK: &str = include_str!("fixtures/spec.rs");
const BAD: &str = include_str!("../../../modules/clipboard/src/spec.rs");
#[path = "../../outside.rs"]
mod outside;
"#,
            &mut v_inc,
        );
        assert_eq!(v_inc.len(), 2);
    }

    #[test]
    fn publish_closure_memo_partitions_by_rel_in_crate() {
        let src = r#"const F: &str = include_str!("../data.txt");"#;
        // Same `rel` and identical `src`, but different `rel_in_crate` depths:
        // depth 1 (`src/lib.rs` -> `../data.txt` stays at crate root) vs
        // depth 0 (`lib.rs` -> `../data.txt` escapes crate root).
        let ok = scan_rust_escapes_memoized("packages/demo/src/lib.rs", "src/lib.rs", src);
        assert!(ok.is_empty(), "expected in-crate relative include to pass, got {ok:?}");
        let escaped = scan_rust_escapes_memoized("packages/demo/src/lib.rs", "lib.rs", src);
        assert_eq!(escaped.len(), 1, "memo must not collide across distinct rel_in_crate values");
    }

    #[test]
    fn rejects_relative_readme_images_and_allows_https() {
        let mut v = Vec::new();
        check_readme_image_urls(
            "packages/demo/README.md",
            "![ok](https://nativeview.org/assets/docs/hero.svg)\n![bad](./local.png)",
            &mut v,
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].line, 2);
    }
}
