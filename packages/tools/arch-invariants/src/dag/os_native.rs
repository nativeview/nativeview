//! Guards that EVERY OS-native capability module under `packages/modules/*` keeps its `native`
//! OS core feature strictly opt-in:
//! - Dynamically discovers every root module crate under `packages/modules/<cap>/` whose
//!   `build.rs` compiles an OS-native core (calls `nativeview_module_build::compile_*_core`, or uses
//!   `cc::Build` alongside `src/spec.rs`, excluding pure C++ algorithm/layout crates like
//!   `layout-yoga`).
//! - Each discovered module declares `native` and does NOT enable it in `default`.
//! - Each discovered module's `build.rs` reads `CARGO_FEATURE_NATIVE` via `env::var_os`/`env::var`
//!   and emits `cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE` (checked via `syn`, not comments).
//! - Approved native desktop host shells (`hosts/skia-shell`) enable `<mod>/native` across every
//!   native target triple (`TARGET_TRIPLES_NATIVE`) for every discovered OS-native module they
//!   depend on. Modules in `UNPROVEN_OS_NATIVE_MODULES` are the reverse: hosts must leave them off.
//! - No workspace crate outside `ALLOWED_OS_NATIVE_CONSUMERS` enables `<mod>/native` under any
//!   feature (`StandardFeatures::All`, target or host) across `TARGET_TRIPLES_ALL`.
//! - Every standalone example app under `packages/modules/*/example/Cargo.toml` never enables
//!   `native` on any discovered OS-native module in `[dependencies]`, `[target.*.dependencies]`,
//!   or `[features]` (parsed via `toml::Table`).

use std::collections::{BTreeMap, BTreeSet};

use guppy::graph::cargo::{CargoOptions, CargoSet, InitialsPlatform};
use guppy::graph::feature::StandardFeatures;
use guppy::graph::{DependencyDirection, PackageGraph, PackageMetadata};
use guppy::platform::PlatformSpec;
use guppy::PackageId;
use proc_macro2::TokenTree;
use syn::visit::{self, Visit};

use crate::dag::{
    platform_spec, rel_manifest, workspace_rel_dir, TARGET_TRIPLES_ALL, TARGET_TRIPLES_NATIVE,
};
use crate::{RepoIndex, Violation};

const ALLOWED_OS_NATIVE_CONSUMERS: &[&str] = &["hosts/skia-shell"];
/// Modules whose native core has not run on its operating system yet, so no host may ship it.
/// Remove the entry once it has; the host then has to enable `<mod>/native`.
const UNPROVEN_OS_NATIVE_MODULES: &[&str] = &["packages/modules/http"];
const MIN_EXPECTED_OS_NATIVE_MODULES: usize = 9;
const MIN_EXPECTED_MODULE_EXAMPLES: usize = 3;

const MODULE_BUILD_CORE_FNS: &[&str] = &[
    "compile_apple_core",
    "compile_win_core",
    "compile_linux_core",
    "compile_linux_pkg_core",
];

fn cargo_set_enables_native(cargo_set: &CargoSet<'_>, mod_id: &PackageId) -> bool {
    let target_hit = cargo_set
        .target_features()
        .features_for(mod_id)
        .ok()
        .flatten()
        .is_some_and(|feats| feats.named_features().any(|f| f == "native"));
    if target_hit {
        return true;
    }
    cargo_set
        .host_features()
        .features_for(mod_id)
        .ok()
        .flatten()
        .is_some_and(|feats| feats.named_features().any(|f| f == "native"))
}

fn resolve_cargo_set<'g>(
    graph: &'g PackageGraph,
    root_id: &PackageId,
    std_features: StandardFeatures,
    target: &PlatformSpec,
    host: &PlatformSpec,
) -> Option<CargoSet<'g>> {
    let fg = graph.feature_graph();
    let root_set = graph.resolve_ids([root_id]).ok()?;
    let initials = root_set.to_feature_set(std_features);
    let features_only = fg.resolve_none();
    let mut opts = CargoOptions::new();
    opts.set_include_dev(false)
        .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
        .set_target_platform(target.clone())
        .set_host_platform(host.clone());
    CargoSet::new(initials, features_only, &opts).ok()
}

#[derive(Default)]
struct BuildScriptVisitor {
    compiles_module_build_core: bool,
    uses_cc_build: bool,
    reads_feature_env: bool,
    emits_rerun_env: bool,
}

impl BuildScriptVisitor {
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

impl<'ast> Visit<'ast> for BuildScriptVisitor {
    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path_expr) = node.func.as_ref() {
            let segs: Vec<String> = path_expr
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            if let Some(last) = segs.last().map(String::as_str) {
                if MODULE_BUILD_CORE_FNS.contains(&last) {
                    self.compiles_module_build_core = true;
                }
                if last == "native_feature_enabled" && node.args.is_empty() {
                    self.reads_feature_env = true;
                    self.emits_rerun_env = true;
                }
                if matches!(last, "var_os" | "var")
                    && let Some(syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(lit),
                        ..
                    })) = node.args.first()
                    && lit.value() == "CARGO_FEATURE_NATIVE"
                {
                    self.reads_feature_env = true;
                }
            }
            if segs.windows(2).any(|w| w[0] == "cc" && w[1] == "Build") {
                self.uses_cc_build = true;
            }
        }
        visit::visit_expr_call(self, node);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        let segs: Vec<String> = node.segments.iter().map(|s| s.ident.to_string()).collect();
        if segs.windows(2).any(|w| w[0] == "cc" && w[1] == "Build") {
            self.uses_cc_build = true;
        }
        visit::visit_path(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        self.scan_macro_tokens(node.tokens.clone());
        visit::visit_macro(self, node);
    }
}

/// Returns `true` when `build_rs` compiles a native OS capability core: either via
/// `nativeview_module_build::compile_*_core` or via `cc::Build` in a Direct-FFI spec module
/// (`has_spec_rs == true`). Pure C++ algorithm crates (e.g. `layout-yoga`) have no `src/spec.rs`
/// and do not call `nativeview_module_build::compile_*_core`.
pub fn is_os_native_module_build_script(build_rs: &str, has_spec_rs: bool) -> bool {
    let Ok(ast) = syn::parse_file(build_rs) else {
        return false;
    };
    let mut visitor = BuildScriptVisitor::default();
    visitor.visit_file(&ast);
    visitor.compiles_module_build_core || (visitor.uses_cc_build && has_spec_rs)
}

/// Checks a module's `build.rs` AST for the `CARGO_FEATURE_NATIVE` read + rerun directive.
pub fn check_os_native_build_script(build_rel: &str, build_rs: &str) -> Vec<Violation> {
    let mut violations = Vec::new();
    match syn::parse_file(build_rs) {
        Ok(ast) => {
            let mut visitor = BuildScriptVisitor::default();
            visitor.visit_file(&ast);
            if !visitor.reads_feature_env {
                violations.push(Violation::new(
                    build_rel,
                    1,
                    "env::var_os(\"CARGO_FEATURE_NATIVE\")",
                    format!(
                        "`{build_rel}` must gate native OS core compilation by reading `CARGO_FEATURE_NATIVE` via `env::var_os` or `env::var`"
                    ),
                ));
            }
            if !visitor.emits_rerun_env {
                violations.push(Violation::new(
                    build_rel,
                    1,
                    "cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE",
                    format!(
                        "`{build_rel}` must emit `cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE`"
                    ),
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
    violations
}

fn inspect_dep_table(
    example_rel: &str,
    deps: &toml::Table,
    os_mod_names: &BTreeSet<String>,
    matched_aliases: &mut BTreeMap<String, String>,
    violations: &mut Vec<Violation>,
) {
    for (dep_key, val) in deps {
        let pkg_name = val
            .as_table()
            .and_then(|t| t.get("package"))
            .and_then(toml::Value::as_str)
            .unwrap_or(dep_key.as_str());
        if !os_mod_names.contains(pkg_name) {
            continue;
        }
        matched_aliases.insert(dep_key.clone(), pkg_name.to_string());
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
                format!(
                    "pure-spec example manifest `{example_rel}` must NOT enable `{pkg_name}` feature `native`"
                ),
            ));
        }
    }
}

/// Validates a standalone example `Cargo.toml` against every OS-native module in `os_mod_names`.
/// When `required_self_dep` is `Some(name)`, also enforces a vacuous-pass check that the example
/// actually depends on `name`.
pub fn check_os_native_example_manifest(
    example_rel: &str,
    example_toml: &str,
    os_mod_names: &BTreeSet<String>,
    required_self_dep: Option<&str>,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    if example_toml.trim().is_empty() {
        violations.push(Violation::new(
            example_rel,
            1,
            "Cargo.toml",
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

    let mut matched_aliases: BTreeMap<String, String> = BTreeMap::new();
    if let Some(deps) = parsed.get("dependencies").and_then(toml::Value::as_table) {
        inspect_dep_table(
            example_rel,
            deps,
            os_mod_names,
            &mut matched_aliases,
            &mut violations,
        );
    }
    if let Some(targets) = parsed.get("target").and_then(toml::Value::as_table) {
        for cfg_val in targets.values() {
            if let Some(deps) = cfg_val
                .as_table()
                .and_then(|t| t.get("dependencies"))
                .and_then(toml::Value::as_table)
            {
                inspect_dep_table(
                    example_rel,
                    deps,
                    os_mod_names,
                    &mut matched_aliases,
                    &mut violations,
                );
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
                let target_pkg = matched_aliases
                    .get(dep_alias)
                    .map(String::as_str)
                    .or_else(|| os_mod_names.contains(dep_alias).then_some(dep_alias));
                if let Some(pkg_name) = target_pkg {
                    violations.push(Violation::new(
                        example_rel,
                        1,
                        format!("{feat_name} = [\"{entry}\"]"),
                        format!(
                            "pure-spec example manifest `{example_rel}` must NOT forward `{pkg_name}/native` in `[features]`"
                        ),
                    ));
                }
            }
        }
    }

    if let Some(self_dep) = required_self_dep
        && !matched_aliases.values().any(|p| p == self_dep)
    {
        violations.push(Violation::new(
            example_rel,
            1,
            self_dep,
            format!(
                "vacuous pass guard: `{example_rel}` does not declare a `{self_dep}` dependency"
            ),
        ));
    }

    violations
}

/// Validates workspace feature-graph isolation for EVERY OS-native capability module plus each
/// module's `build.rs` and every standalone `packages/modules/*/example/Cargo.toml`.
pub fn check_os_native_features_opt_in(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    // 1. Dynamically discover every OS-native root module crate under `packages/modules/<cap>/`.
    let mut os_modules: Vec<(PackageMetadata<'_>, String, String)> = Vec::new();
    for pkg in idx.graph.workspace().iter() {
        let Some(dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        if !dir.starts_with("packages/modules/") || dir.matches('/').count() != 2 {
            continue;
        }
        let build_rel = format!("{dir}/build.rs");
        let Some(build_rs) = idx.read_text(&build_rel) else {
            continue;
        };
        let has_spec_rs = idx.is_file(&format!("{dir}/src/spec.rs"));
        if is_os_native_module_build_script(&build_rs, has_spec_rs) {
            os_modules.push((pkg, dir, build_rs));
        }
    }
    os_modules.sort_by(|a, b| a.1.cmp(&b.1));

    if os_modules.len() < MIN_EXPECTED_OS_NATIVE_MODULES {
        violations.push(Violation::new(
            "packages/modules",
            1,
            format!("discovered {} OS-native modules", os_modules.len()),
            format!(
                "vacuous pass guard: expected at least {MIN_EXPECTED_OS_NATIVE_MODULES} OS-native capability modules under `packages/modules/*`"
            ),
        ));
        return violations;
    }

    for unproven in UNPROVEN_OS_NATIVE_MODULES {
        if !os_modules.iter().any(|(_, dir, _)| dir == unproven) {
            violations.push(Violation::new(
                *unproven,
                1,
                "UNPROVEN_OS_NATIVE_MODULES",
                format!("stale entry: `{unproven}` is not an OS-native capability module"),
            ));
        }
    }
    let unproven_ids: BTreeSet<&PackageId> = os_modules
        .iter()
        .filter(|(_, dir, _)| UNPROVEN_OS_NATIVE_MODULES.contains(&dir.as_str()))
        .map(|(pkg, _, _)| pkg.id())
        .collect();

    let mut os_mod_names = BTreeSet::new();
    let mut os_mod_by_cap = BTreeMap::new();
    for (pkg, dir, _) in &os_modules {
        os_mod_names.insert(pkg.name().to_string());
        if let Some(cap) = dir.strip_prefix("packages/modules/") {
            os_mod_by_cap.insert(cap.to_string(), pkg.name().to_string());
        }
    }

    let host_linux = platform_spec("x86_64-unknown-linux-gnu");
    let target_specs_all: Vec<PlatformSpec> = TARGET_TRIPLES_ALL
        .iter()
        .map(|&t| platform_spec(t))
        .collect();
    let target_specs_native: Vec<PlatformSpec> = TARGET_TRIPLES_NATIVE
        .iter()
        .map(|&t| platform_spec(t))
        .collect();

    // Map each workspace dependent crate to all OS-native modules it transitively reaches so
    // `CargoSet::new` runs once per `(dependent, triple)` instead of once per `(dependent, module, triple)`.
    let mut mods_by_dependent: BTreeMap<&PackageId, Vec<&PackageMetadata<'_>>> = BTreeMap::new();

    for (mod_pkg, dir, build_rs) in &os_modules {
        let mod_name = mod_pkg.name();
        let build_rel = format!("{dir}/build.rs");
        violations.extend(check_os_native_build_script(&build_rel, build_rs));

        if !mod_pkg.named_features().any(|f| f == "native") {
            violations.push(Violation::new(
                rel_manifest(mod_pkg),
                1,
                "[features]",
                format!(
                    "`{mod_name}` must declare an opt-in `native` feature so pure-spec app dylibs do not compile/link native OS cores"
                ),
            ));
            continue;
        }

        let default_enables_native = target_specs_all.iter().any(|target| {
            resolve_cargo_set(
                &idx.graph,
                mod_pkg.id(),
                StandardFeatures::Default,
                target,
                &host_linux,
            )
            .is_some_and(|cs| cargo_set_enables_native(&cs, mod_pkg.id()))
        });
        if default_enables_native {
            violations.push(Violation::new(
                rel_manifest(mod_pkg),
                1,
                "default -> native",
                format!(
                    "`{mod_name}` default features must NOT enable `native` (causes duplicate ObjC class warnings when app dylibs load inside `nativeview-skia-shell`)"
                ),
            ));
        }

        if let Ok(q) = idx.graph.query_reverse([mod_pkg.id()]) {
            for dep_id in q.resolve().package_ids(DependencyDirection::Reverse) {
                if dep_id != mod_pkg.id() {
                    mods_by_dependent.entry(dep_id).or_default().push(mod_pkg);
                }
            }
        }
    }

    let mut saw_allowed_host = false;
    let mut allowed_host_checked_mods = 0usize;

    for pkg in idx.graph.workspace().iter() {
        let Some(pkg_dir) = workspace_rel_dir(&pkg) else {
            continue;
        };
        let is_allowed = ALLOWED_OS_NATIVE_CONSUMERS.contains(&pkg_dir.as_str());
        if is_allowed {
            saw_allowed_host = true;
        }
        let Some(reached_mods) = mods_by_dependent.get(pkg.id()) else {
            continue;
        };

        if is_allowed {
            allowed_host_checked_mods += reached_mods.len();
            let cargo_sets: Vec<Option<CargoSet<'_>>> = target_specs_native
                .iter()
                .map(|target| {
                    resolve_cargo_set(
                        &idx.graph,
                        pkg.id(),
                        StandardFeatures::Default,
                        target,
                        &host_linux,
                    )
                })
                .collect();
            for mod_pkg in reached_mods {
                let mod_name = mod_pkg.name();
                let enables = |cs: &Option<CargoSet<'_>>| {
                    cs.as_ref()
                        .is_some_and(|set| cargo_set_enables_native(set, mod_pkg.id()))
                };
                if unproven_ids.contains(mod_pkg.id()) {
                    if cargo_sets.iter().any(enables) {
                        violations.push(Violation::new(
                            rel_manifest(&pkg),
                            1,
                            format!("{mod_name}/native"),
                            format!(
                                "native desktop host `{}` ({pkg_dir}) must NOT enable `{mod_name}/native`: it is listed in `UNPROVEN_OS_NATIVE_MODULES` because it has not run on its operating system yet",
                                pkg.name()
                            ),
                        ));
                    }
                } else if !cargo_sets.iter().all(enables) {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        format!("{mod_name}/native"),
                        format!(
                            "native desktop host `{}` ({pkg_dir}) depends on `{mod_name}` and must enable `{mod_name}/native` across every native target triple",
                            pkg.name()
                        ),
                    ));
                }
            }
        } else {
            let cargo_sets: Vec<Option<CargoSet<'_>>> = target_specs_all
                .iter()
                .map(|target| {
                    resolve_cargo_set(
                        &idx.graph,
                        pkg.id(),
                        StandardFeatures::All,
                        target,
                        &host_linux,
                    )
                })
                .collect();
            for mod_pkg in reached_mods {
                let mod_name = mod_pkg.name();
                let any_enabled = cargo_sets.iter().any(|cs| {
                    cs.as_ref()
                        .is_some_and(|set| cargo_set_enables_native(set, mod_pkg.id()))
                });
                if any_enabled {
                    violations.push(Violation::new(
                        rel_manifest(&pkg),
                        1,
                        format!("{} -> {mod_name}/native", pkg.name()),
                        format!(
                            "pure-spec crate `{}` ({pkg_dir}) must NOT enable `{mod_name}/native` in normal or optional dependencies (prevents duplicate ObjC runtime classes in dlopen'd app dylibs)",
                            pkg.name()
                        ),
                    ));
                }
            }
        }
    }

    if !saw_allowed_host || allowed_host_checked_mods < MIN_EXPECTED_OS_NATIVE_MODULES {
        violations.push(Violation::new(
            "hosts/skia-shell/Cargo.toml",
            1,
            format!("checked {allowed_host_checked_mods} OS-native modules in hosts/skia-shell"),
            format!(
                "vacuous pass guard: `hosts/skia-shell` must be present and depend on at least {MIN_EXPECTED_OS_NATIVE_MODULES} OS-native capability modules"
            ),
        ));
    }

    // 2. Dynamically discover and validate every standalone `packages/modules/*/example/Cargo.toml`.
    let mut checked_examples = 0usize;
    for cap in idx.dirs_in("packages/modules") {
        let example_rel = format!("packages/modules/{cap}/example/Cargo.toml");
        if !idx.is_file(&example_rel) {
            continue;
        }
        checked_examples += 1;
        let example_toml = idx.read_text(&example_rel).unwrap_or_default();
        let required_self = os_mod_by_cap.get(&cap).map(String::as_str);
        violations.extend(check_os_native_example_manifest(
            &example_rel,
            &example_toml,
            &os_mod_names,
            required_self,
        ));
    }
    if checked_examples < MIN_EXPECTED_MODULE_EXAMPLES {
        violations.push(Violation::new(
            "packages/modules",
            1,
            format!("checked {checked_examples} module examples"),
            format!(
                "vacuous pass guard: expected at least {MIN_EXPECTED_MODULE_EXAMPLES} standalone `packages/modules/*/example/Cargo.toml` manifests"
            ),
        ));
    }

    violations
}
