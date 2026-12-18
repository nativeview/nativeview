//! Mechanical `[INV:origin-proxy-covers-all-direct-modules]` guard.
//!
//! Verifies that every discovered Direct-FFI capability module (`packages/modules/<cap>/src/spec.rs`)
//! has an explicit policy classification entry with matching `interface_id` in
//! `packages/framework/guest-wasm/src/policy/mod.rs` (`ORIGIN_POLICY_TABLE`), and that
//! `packages/framework/guest-wasm/src/policy/rewrite.rs` retains a deny-by-default wildcard arm.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::{self, Visit};

use crate::{RepoIndex, Violation};

const POLICY_TABLE_FILE: &str = "packages/framework/guest-wasm/src/policy/mod.rs";
const POLICY_REWRITE_FILE: &str = "packages/framework/guest-wasm/src/policy/rewrite.rs";

/// Enforces `[INV:origin-proxy-covers-all-direct-modules]`.
pub fn check_origin_proxy_covers_all_direct_modules(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();

    // 1. Enumerate every workspace spec crate from Cargo metadata (`idx.graph`).
    let discovered = match crate::native::direct_ffi::workspace_spec_crates_from_graph(idx) {
        Ok(specs) => specs,
        Err(e) => {
            violations.push(Violation::new(
                "Cargo.toml",
                0,
                "workspace_spec_crates_from_graph",
                format!(
                    "cannot enumerate Direct-FFI workspace specs: {e} ([INV:origin-proxy-covers-all-direct-modules])"
                ),
            ));
            return violations;
        }
    };

    // Extract `(cap_dir, expected_id)` from each discovered spec using `idx` (overlay-aware).
    let mut expected_modules: BTreeMap<String, (String, u32)> = BTreeMap::new();
    for spec in &discovered {
        let Some(src) = idx.read_text(&spec.spec_rel) else {
            continue;
        };
        let parsed = match nativeview_codegen::parse_hybrid_rust_spec_file(&idx.fs_root.join(&spec.spec_rel)) {
            Ok(p) => p,
            Err(_) => match nativeview_codegen::parse_hybrid_rust_spec(&src) {
                Ok(p) => p,
                Err(_) => continue,
            },
        };
        if let Some(m) = parsed.modules.iter().find(|m| m.binding == nativeview_codegen::HybridBinding::Direct) {
            expected_modules.insert(spec.cap_dir.clone(), (spec.spec_rel.clone(), m.interface_id().raw()));
        }
    }
    assert!(
        !expected_modules.is_empty(),
        "expected discovered Direct-FFI specs under packages/modules/*/src/spec.rs"
    );

    // 2. Parse `ORIGIN_POLICY_TABLE` from `packages/framework/guest-wasm/src/policy/mod.rs`.
    let Some(policy_src) = idx.read_text(POLICY_TABLE_FILE) else {
        violations.push(Violation::new(
            POLICY_TABLE_FILE,
            1,
            POLICY_TABLE_FILE,
            "missing `packages/framework/guest-wasm/src/policy/mod.rs` ([INV:origin-proxy-covers-all-direct-modules])",
        ));
        return violations;
    };
    let entries = extract_origin_policy_entries(&policy_src);
    if entries.is_empty() {
        violations.push(Violation::new(
            POLICY_TABLE_FILE,
            1,
            "ORIGIN_POLICY_TABLE",
            "ORIGIN_POLICY_TABLE is missing or empty ([INV:origin-proxy-covers-all-direct-modules])",
        ));
        return violations;
    }

    let mut by_dir: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_exprs: BTreeSet<String> = BTreeSet::new();
    for (line, id_expr, is_literal, dir) in entries {
        if is_literal {
            violations.push(Violation::new(
                POLICY_TABLE_FILE,
                line,
                format!("interface_id: {id_expr}"),
                "ORIGIN_POLICY_TABLE must reference generated `NV_MOD_*_SERVICE_ID` / `SVC_*` constants, never integer literals ([INV:origin-proxy-covers-all-direct-modules])",
            ));
        }
        if !seen_exprs.insert(id_expr.clone()) {
            violations.push(Violation::new(
                POLICY_TABLE_FILE,
                line,
                format!("interface_id: {id_expr}"),
                "duplicate `interface_id` constant in ORIGIN_POLICY_TABLE ([INV:origin-proxy-covers-all-direct-modules])",
            ));
        }
        if by_dir.insert(dir.clone(), id_expr).is_some() {
            violations.push(Violation::new(
                POLICY_TABLE_FILE,
                line,
                format!("module_dir: \"{dir}\""),
                "duplicate `module_dir` in ORIGIN_POLICY_TABLE ([INV:origin-proxy-covers-all-direct-modules])",
            ));
        }
    }

    // 3. Verify every discovered Direct-FFI module is explicitly classified.
    for (cap_dir, (spec_rel, expected_id)) in &expected_modules {
        if !by_dir.contains_key(cap_dir) {
            violations.push(Violation::new(
                POLICY_TABLE_FILE,
                1,
                format!("{cap_dir} (0x{expected_id:08X})"),
                format!(
                    "Direct-FFI module `{cap_dir}` ({spec_rel}, interface_id=0x{expected_id:08X}) is missing from ORIGIN_POLICY_TABLE ([INV:origin-proxy-covers-all-direct-modules])"
                ),
            ));
        }
    }

    // 4. Verify deny-by-default wildcard arm exists in `OriginPolicyProxy::evaluate_call`.
    match idx.read_text(POLICY_REWRITE_FILE) {
        None => violations.push(Violation::new(
            POLICY_REWRITE_FILE,
            1,
            POLICY_REWRITE_FILE,
            "missing `packages/framework/guest-wasm/src/policy/rewrite.rs` ([INV:origin-proxy-covers-all-direct-modules])",
        )),
        Some(rewrite_src) => {
            if !has_deny_by_default_arm(&rewrite_src) {
                violations.push(Violation::new(
                    POLICY_REWRITE_FILE,
                    1,
                    "evaluate_call",
                    "OriginPolicyProxy::evaluate_call must keep a `_ => ProxyAction::Deny(...)` deny-by-default wildcard arm ([INV:origin-proxy-covers-all-direct-modules])",
                ));
            }
        }
    }

    violations
}

fn extract_origin_policy_entries(src: &str) -> Vec<(usize, String, bool, String)> {
    let Ok(ast) = syn::parse_file(src) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in &ast.items {
        let syn::Item::Const(c) = item else {
            continue;
        };
        if c.ident != "ORIGIN_POLICY_TABLE" {
            continue;
        }
        let array_expr = match &*c.expr {
            syn::Expr::Reference(r) => match &*r.expr {
                syn::Expr::Array(a) => Some(a),
                _ => None,
            },
            syn::Expr::Array(a) => Some(a),
            _ => None,
        };
        let Some(arr) = array_expr else { continue };
        for elem in &arr.elems {
            let syn::Expr::Struct(st) = elem else {
                continue;
            };
            let mut id_expr: Option<(String, bool)> = None;
            let mut dir: Option<String> = None;
            let line = st.path.segments.first().map_or(1, |s| s.ident.span().start().line);
            for field in &st.fields {
                let syn::Member::Named(name) = &field.member else {
                    continue;
                };
                if name == "interface_id" {
                    let is_lit = matches!(
                        &field.expr,
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Int(_),
                            ..
                        })
                    );
                    let rendered = quote::ToTokens::to_token_stream(&field.expr).to_string();
                    id_expr = Some((rendered, is_lit));
                } else if name == "module_dir"
                    && let syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(ls),
                        ..
                    }) = &field.expr
                {
                    dir = Some(ls.value());
                }
            }
            if let (Some((id_expr, is_lit)), Some(dir)) = (id_expr, dir) {
                out.push((line, id_expr, is_lit, dir));
            }
        }
    }
    out
}

fn has_deny_by_default_arm(src: &str) -> bool {
    let Ok(ast) = syn::parse_file(src) else {
        return false;
    };

    fn is_origin_policy_proxy_impl(imp: &syn::ItemImpl) -> bool {
        if imp.trait_.is_some() {
            return false;
        }
        let syn::Type::Path(tp) = &*imp.self_ty else {
            return false;
        };
        tp.path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "OriginPolicyProxy")
    }

    fn is_service_id_expr(expr: &syn::Expr) -> bool {
        let syn::Expr::Path(ep) = expr else {
            return false;
        };
        ep.qself.is_none() && ep.path.is_ident("service_id")
    }

    struct MatchScan(bool);
    impl<'ast> Visit<'ast> for MatchScan {
        fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
            if is_service_id_expr(&node.expr) {
                for arm in &node.arms {
                    if matches!(arm.pat, syn::Pat::Wild(_)) && arm.guard.is_none() {
                        let body = quote::ToTokens::to_token_stream(&arm.body).to_string();
                        if body.contains("Deny") && body.contains("PermissionDenied") {
                            self.0 = true;
                        }
                    }
                }
            }
            visit::visit_expr_match(self, node);
        }
    }

    for item in &ast.items {
        let syn::Item::Impl(imp) = item else {
            continue;
        };
        if !is_origin_policy_proxy_impl(imp) {
            continue;
        }
        for impl_item in &imp.items {
            let syn::ImplItem::Fn(func) = impl_item else {
                continue;
            };
            if func.sig.ident == "evaluate_call" {
                let mut scan = MatchScan(false);
                scan.visit_block(&func.block);
                if scan.0 {
                    return true;
                }
            }
        }
    }
    false
}
