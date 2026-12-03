//! Guards that `nve-camera`'s `native` OS camera core feature remains strictly opt-in:
//! - `nve-camera` declares `native` and does NOT enable it in `default`.
//! - Approved native desktop host shells (`hosts/skia-shell`) enable `nve-camera/native` across
//!   every native target triple (`TARGET_TRIPLES_NATIVE`).
//! - No other workspace crate enables `nve-camera/native` under any feature (default or optional,
//!   target or host).
//! - `packages/modules/camera/build.rs` reads `CARGO_FEATURE_NATIVE` via `env::var_os`/`env::var`
//!   and emits `cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE` (checked via `syn`, not comments).
//! - Standalone pure-spec app `packages/modules/camera/example/Cargo.toml` does not enable
//!   `nve-camera/native` in `[dependencies]`, `[target.*.dependencies]`, or `[features]` (parsed
//!   via `toml::Table`, handling single quotes, renamed aliases, weak `?/native`, and multiline tables).

use std::collections::BTreeSet;

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph};
use guppy::PackageId;
use proc_macro2::TokenTree;
use syn::visit::{self, Visit};

use crate::dag::{
    platform_spec, rel_manifest, workspace_rel_dir, TARGET_TRIPLES_ALL, TARGET_TRIPLES_NATIVE,
};
use crate::{RepoIndex, Violation};

const ALLOWED_CAMERA_NATIVE_CONSUMERS: &[&str] = &["hosts/skia-shell"];

fn cargo_set_enables_camera_native(cargo_set: &CargoSet<'_>, camera_id: &PackageId) -> bool {
    let target_hit = cargo_set
        .target_features()
        .features_for(camera_id)
        .ok()
        .flatten()
        .is_some_and(|feats| feats.named_features().any(|f| f == "native"));
    if target_hit {
        return true;
    }
    cargo_set
        .host_features()
        .features_for(camera_id)
        .ok()
        .flatten()
        .is_some_and(|feats| feats.named_features().any(|f| f == "native"))
}

fn enables_camera_native_on_triple(
    graph: &PackageGraph,
    root_id: &PackageId,
    camera_id: &PackageId,
    std_features: StandardFeatures,
    triple: &'static str,
) -> bool {
    let fg = graph.feature_graph();
    let Ok(root_set) = graph.resolve_ids([root_id]) else {
        return false;
    };
    let initials = root_set.to_feature_set(std_features);
    let features_only = fg.resolve_none();
    let host_linux = platform_spec("x86_64-unknown-linux-gnu");
    let mut opts = CargoOptions::new();
    opts.set_include_dev(false)
        .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
        .set_target_platform(platform_spec(triple))
        .set_host_platform(host_linux);
    let Ok(cargo_set) = CargoSet::new(initials, features_only, &opts) else {
        return false;
    };
    cargo_set_enables_camera_native(&cargo_set, camera_id)
}

fn enables_camera_native_any(
    graph: &PackageGraph,
    root_id: &PackageId,
    camera_id: &PackageId,
    std_features: StandardFeatures,
    triples: &[&'static str],
) -> bool {
    triples
        .iter()
        .any(|&t| enables_camera_native_on_triple(graph, root_id, camera_id, std_features, t))
}

fn enables_camera_native_all(
    graph: &PackageGraph,
    root_id: &PackageId,
    camera_id: &PackageId,
    std_features: StandardFeatures,
    triples: &[&'static str],
) -> bool {
    triples
        .iter()
        .all(|&t| enables_camera_native_on_triple(graph, root_id, camera_id, std_features, t))
}

/// Validates workspace feature-graph isolation for `nve-camera/native` plus `build.rs` and
/// standalone `packages/modules/camera/example/Cargo.toml` opt-in discipline.
pub fn check_camera_native_feature_opt_in(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    let Some(camera_pkg) = idx
        .graph
        .workspace()
        .iter()
        .find(|pkg| pkg.name() == "nve-camera")
    else {
        violations.push(Violation::new(
            "packages/modules/camera/Cargo.toml",
            1,
            "nve-camera",
            "vacuous pass guard: workspace crate `nve-camera` not found",
        ));
        return violations;
    };

    if !camera_pkg.named_features().any(|f| f == "native") {
        violations.push(Violation::new(
            rel_manifest(&camera_pkg),
            1,
            "[features]",
            "`nve-camera` must declare an opt-in `native` feature so pure-spec app dylibs do not compile/link native OS camera cores",
        ));
        return violations;
    }

    if enables_camera_native_any(
        &idx.graph,
        camera_pkg.id(),
        camera_pkg.id(),
        StandardFeatures::Default,
        TARGET_TRIPLES_ALL,
    ) {
        violations.push(Violation::new(
            rel_manifest(&camera_pkg),
            1,
            "default -> native",
            "`nve-camera` default features must NOT enable `native` (causes duplicate ObjC class warnings when app dylibs load inside `nve-skia-shell`)",
        ));
    }

    // Restrict `CargoSet::new` checks to workspace packages that transitively reach `nve-camera`
    // (plus `ALLOWED_CAMERA_NATIVE_CONSUMERS`) rather than scanning every unrelated workspace crate.
    let reverse_dependents: BTreeSet<&PackageId> = idx
        .graph
        .query_reverse([camera_pkg.id()])
        .map(|q| {
            q.resolve()
                .package_ids(DependencyDirection::Reverse)
                .collect()
        })
        .unwrap_or_default();

    let mut saw_allowed_host = false;
    for pkg in idx.graph.workspace().iter() {
        if pkg.id() == camera_pkg.id() {
            continue;
        }
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        let is_allowed = ALLOWED_CAMERA_NATIVE_CONSUMERS.contains(&dir.as_str());
        if !is_allowed && !reverse_dependents.contains(pkg.id()) {
            continue;
        }
        if is_allowed {
            saw_allowed_host = true;
            if !enables_camera_native_all(
                &idx.graph,
                pkg.id(),
                camera_pkg.id(),
                StandardFeatures::Default,
                TARGET_TRIPLES_NATIVE,
            ) {
                violations.push(Violation::new(
                    rel_manifest(&pkg),
                    1,
                    "nve-camera/native",
                    format!(
                        "native desktop host `{}` ({dir}) must enable `nve-camera` feature `native` across every native target triple",
                        pkg.name()
                    ),
                ));
            }
        } else if enables_camera_native_any(
            &idx.graph,
            pkg.id(),
            camera_pkg.id(),
            StandardFeatures::All,
            TARGET_TRIPLES_ALL,
        ) {
            violations.push(Violation::new(
                rel_manifest(&pkg),
                1,
                format!("{} -> nve-camera/native", pkg.name()),
                format!(
                    "pure-spec crate `{}` ({dir}) must NOT enable `nve-camera/native` in normal or optional dependencies (prevents duplicate ObjC runtime classes in dlopen'd app dylibs)",
                    pkg.name()
                ),
            ));
        }
    }

    if !saw_allowed_host {
        violations.push(Violation::new(
            "hosts/skia-shell/Cargo.toml",
            1,
            "nve-skia-shell",
            "vacuous pass guard: `hosts/skia-shell` not found in workspace graph",
        ));
    }

    let build_rel = "packages/modules/camera/build.rs";
    let example_rel = "packages/modules/camera/example/Cargo.toml";
    let build_rs = idx.read_text(build_rel).unwrap_or_default();
    let example_toml = idx.read_text(example_rel).unwrap_or_default();
    violations.extend(check_camera_native_manifest_and_build(
        build_rel,
        &build_rs,
        example_rel,
        &example_toml,
    ));

    violations
}

#[derive(Default)]
struct BuildScriptNativeGateVisitor {
    reads_feature_env: bool,
    emits_rerun_env: bool,
}

impl BuildScriptNativeGateVisitor {
    fn scan_macro_tokens(&mut self, tokens: proc_macro2::TokenStream) {
        for tt in tokens {
            match tt {
                TokenTree::Literal(lit) => {
                    if let Ok(parsed) = syn::parse_str::<syn::LitStr>(&lit.to_string())
                        && parsed
                            .value()
                            .contains("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE")
                    {
                        self.emits_rerun_env = true;
                    }
                }
                TokenTree::Group(g) => self.scan_macro_tokens(g.stream()),
                _ => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for BuildScriptNativeGateVisitor {
    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path_expr) = node.func.as_ref()
            && let Some(last) = path_expr.path.segments.last()
            && matches!(last.ident.to_string().as_str(), "var_os" | "var")
            && let Some(syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(lit),
                ..
            })) = node.args.first()
            && lit.value() == "CARGO_FEATURE_NATIVE"
        {
            self.reads_feature_env = true;
        }
        visit::visit_expr_call(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        self.scan_macro_tokens(node.tokens.clone());
        visit::visit_macro(self, node);
    }
}

fn inspect_dep_table(
    example_rel: &str,
    deps: &toml::Table,
    camera_aliases: &mut BTreeSet<String>,
    violations: &mut Vec<Violation>,
) {
    for (dep_key, val) in deps {
        let pkg_name = val
            .as_table()
            .and_then(|t| t.get("package"))
            .and_then(toml::Value::as_str)
            .unwrap_or(dep_key.as_str());
        if pkg_name != "nve-camera" {
            continue;
        }
        camera_aliases.insert(dep_key.clone());
        let has_native = val
            .as_table()
            .and_then(|t| t.get("features"))
            .and_then(toml::Value::as_array)
            .is_some_and(|arr| arr.iter().any(|f| f.as_str() == Some("native")));
        if has_native {
            violations.push(Violation::new(
                example_rel,
                1,
                format!("{dep_key} -> features = [\"native\"]"),
                "pure-spec app crate `packages/modules/camera/example` must NOT enable `nve-camera` feature `native`",
            ));
        }
    }
}

/// AST + TOML check for `packages/modules/camera/build.rs` and standalone
/// `packages/modules/camera/example/Cargo.toml` (unit-testable with synthetic fixtures).
pub fn check_camera_native_manifest_and_build(
    build_rel: &str,
    build_rs: &str,
    example_rel: &str,
    example_toml: &str,
) -> Vec<Violation> {
    let mut violations = Vec::new();

    match syn::parse_file(build_rs) {
        Ok(ast) => {
            let mut visitor = BuildScriptNativeGateVisitor::default();
            visitor.visit_file(&ast);
            if !visitor.reads_feature_env {
                violations.push(Violation::new(
                    build_rel,
                    1,
                    "env::var_os(\"CARGO_FEATURE_NATIVE\")",
                    "`packages/modules/camera/build.rs` must gate native OS camera core compilation by reading `CARGO_FEATURE_NATIVE` via `env::var_os` or `env::var`",
                ));
            }
            if !visitor.emits_rerun_env {
                violations.push(Violation::new(
                    build_rel,
                    1,
                    "cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE",
                    "`packages/modules/camera/build.rs` must emit `cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE`",
                ));
            }
        }
        Err(err) => {
            violations.push(Violation::new(
                build_rel,
                1,
                "build.rs",
                format!("failed to parse `{build_rel}`: {err}"),
            ));
        }
    }

    if example_toml.trim().is_empty() {
        violations.push(Violation::new(
            example_rel,
            1,
            "nve-camera",
            format!("vacuous pass guard: `{example_rel}` is missing or empty"),
        ));
        return violations;
    }

    let parsed: toml::Table = match example_toml.parse() {
        Ok(tbl) => tbl,
        Err(err) => {
            violations.push(Violation::new(
                example_rel,
                1,
                "Cargo.toml",
                format!("failed to parse `{example_rel}` as TOML: {err}"),
            ));
            return violations;
        }
    };

    let mut camera_aliases = BTreeSet::new();
    if let Some(deps) = parsed.get("dependencies").and_then(toml::Value::as_table) {
        inspect_dep_table(example_rel, deps, &mut camera_aliases, &mut violations);
    }
    if let Some(targets) = parsed.get("target").and_then(toml::Value::as_table) {
        for cfg_val in targets.values() {
            if let Some(deps) = cfg_val
                .as_table()
                .and_then(|t| t.get("dependencies"))
                .and_then(toml::Value::as_table)
            {
                inspect_dep_table(example_rel, deps, &mut camera_aliases, &mut violations);
            }
        }
    }

    if let Some(features) = parsed.get("features").and_then(toml::Value::as_table) {
        for (feat_name, feat_val) in features {
            let Some(entries) = feat_val.as_array() else {
                continue;
            };
            for entry in entries.iter().filter_map(toml::Value::as_str) {
                let Some((raw_dep, subfeat)) = entry.split_once('/') else {
                    continue;
                };
                if subfeat != "native" {
                    continue;
                }
                let dep_alias = raw_dep.strip_suffix('?').unwrap_or(raw_dep);
                if dep_alias == "nve-camera" || camera_aliases.contains(dep_alias) {
                    violations.push(Violation::new(
                        example_rel,
                        1,
                        format!("{feat_name} = [\"{entry}\"]"),
                        "pure-spec app crate `packages/modules/camera/example` must NOT forward `nve-camera/native` in `[features]`",
                    ));
                }
            }
        }
    }

    if camera_aliases.is_empty() {
        violations.push(Violation::new(
            example_rel,
            1,
            "nve-camera",
            format!("vacuous pass guard: `{example_rel}` does not declare a `nve-camera` dependency"),
        ));
    }

    violations
}
