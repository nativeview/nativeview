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

    // 1. Discover every Direct-FFI spec under `packages/modules/*/src/spec.rs`.
    let discovered = match nativeview_codegen::discover_direct_specs(&idx.root) {
        Ok(specs) => specs,
        Err(e) => {
            violations.push(Violation::new(
                "packages/modules",
                0,
                "discover_direct_specs",
                format!(
                    "cannot discover Direct-FFI module specs: {e} ([INV:origin-proxy-covers-all-direct-modules])"
                ),
            ));
            return violations;
        }
    };

    // Extract `(cap_dir, interface_id)` from each discovered spec using `idx` (overlay-aware).
    let mut expected_modules: BTreeMap<String, (String, u32)> = BTreeMap::new();
    for spec in &discovered {
        let Some(src) = idx.read_text(&spec.spec_rel) else {
            continue;
        };
        if let Some(id) = extract_direct_interface_id(&src) {
            expected_modules.insert(spec.cap_dir.clone(), (spec.spec_rel.clone(), id));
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

    let mut by_dir: BTreeMap<String, u32> = BTreeMap::new();
    let mut seen_ids: BTreeSet<u32> = BTreeSet::new();
    for (line, id, dir) in entries {
        if !seen_ids.insert(id) {
            violations.push(Violation::new(
                POLICY_TABLE_FILE,
                line,
                format!("interface_id: 0x{id:04X}"),
                "duplicate `interface_id` in ORIGIN_POLICY_TABLE ([INV:origin-proxy-covers-all-direct-modules])",
            ));
        }
        if by_dir.insert(dir.clone(), id).is_some() {
            violations.push(Violation::new(
                POLICY_TABLE_FILE,
                line,
                format!("module_dir: \"{dir}\""),
                "duplicate `module_dir` in ORIGIN_POLICY_TABLE ([INV:origin-proxy-covers-all-direct-modules])",
            ));
        }
    }

    // 3. Verify every discovered Direct-FFI module is explicitly classified with matching ID.
    for (cap_dir, (spec_rel, expected_id)) in &expected_modules {
        match by_dir.get(cap_dir) {
            None => violations.push(Violation::new(
                POLICY_TABLE_FILE,
                1,
                format!("{cap_dir} (0x{expected_id:04X})"),
                format!(
                    "Direct-FFI module `{cap_dir}` ({spec_rel}, interface_id=0x{expected_id:04X}) is missing from ORIGIN_POLICY_TABLE ([INV:origin-proxy-covers-all-direct-modules])"
                ),
            )),
            Some(&actual_id) if actual_id != *expected_id => violations.push(Violation::new(
                POLICY_TABLE_FILE,
                1,
                format!("{cap_dir}: 0x{actual_id:04X} != 0x{expected_id:04X}"),
                format!(
                    "ORIGIN_POLICY_TABLE interface_id mismatch for `{cap_dir}`: table has 0x{actual_id:04X}, spec declares 0x{expected_id:04X} ([INV:origin-proxy-covers-all-direct-modules])"
                ),
            )),
            Some(_) => {}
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

fn extract_direct_interface_id(src: &str) -> Option<u32> {
    let ast = syn::parse_file(src).ok()?;
    struct Scan(Option<u32>);
    impl<'ast> Visit<'ast> for Scan {
        fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
            if self.0.is_some() || !attr.path().is_ident("nv_hybrid_module") {
                return;
            }
            let mut is_direct = false;
            let mut iface_id = None;
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("binding") {
                    let val: syn::LitStr = meta.value()?.parse()?;
                    if val.value() == "direct" {
                        is_direct = true;
                    }
                } else if meta.path.is_ident("interface_id") {
                    let val: syn::LitInt = meta.value()?.parse()?;
                    iface_id = val.base10_parse::<u32>().ok();
                } else if meta.input.peek(syn::Token![=]) {
                    let _ = meta.value()?.parse::<syn::Expr>()?;
                }
                Ok(())
            });
            if is_direct && let Some(id) = iface_id {
                self.0 = Some(id);
            }
        }
    }
    let mut scan = Scan(None);
    scan.visit_file(&ast);
    scan.0
}

fn extract_origin_policy_entries(src: &str) -> Vec<(usize, u32, String)> {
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
            let mut id: Option<u32> = None;
            let mut dir: Option<String> = None;
            let line = st.path.segments.first().map_or(1, |s| s.ident.span().start().line);
            for field in &st.fields {
                let syn::Member::Named(name) = &field.member else {
                    continue;
                };
                if name == "interface_id"
                    && let syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Int(li),
                        ..
                    }) = &field.expr
                {
                    id = li.base10_parse::<u32>().ok();
                } else if name == "module_dir"
                    && let syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(ls),
                        ..
                    }) = &field.expr
                {
                    dir = Some(ls.value());
                }
            }
            if let (Some(id), Some(dir)) = (id, dir) {
                out.push((line, id, dir));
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
