//! `build.rs` AST and standalone `example/Cargo.toml` scanners for OS-native capability modules.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenTree;
use syn::visit::{self, Visit};

use crate::Violation;

const MODULE_BUILD_CORE_FNS: &[&str] = &[
    "compile_apple_core",
    "compile_win_core",
    "compile_linux_core",
    "compile_linux_pkg_core",
];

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
