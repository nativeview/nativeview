//! AST body and type inspection helpers for enum/discriminant converter detection.

use std::collections::BTreeSet;

use syn::visit::{self, Visit};
use syn::{Pat, Type};

use super::patterns::{
    extract_arm_patterns_checked, is_compact_discriminant_set, PatternExpansion,
};
use super::scope::ImportScope;

pub(super) fn resolve_type_canonical_name(ty: &Type, scope: &ImportScope) -> Option<String> {
    let Type::Path(tp) = ty else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    scope.resolve_type_path(&tp.path, None).map(|q| q.type_name)
}

pub(super) fn body_has_compact_int_match(block: &syn::Block, min_arms: usize) -> bool {
    struct Scan {
        min_arms: usize,
        found: bool,
    }
    impl<'ast> Visit<'ast> for Scan {
        fn visit_expr_match(&mut self, m: &'ast syn::ExprMatch) {
            let mut vals = Vec::new();
            for arm in &m.arms {
                if let Pat::Lit(l) = &arm.pat
                    && let syn::Lit::Int(i) = &l.lit
                    && let Ok(v) = i.base10_parse::<i128>()
                {
                    vals.push(v);
                }
            }
            if is_compact_discriminant_set(&vals, self.min_arms) {
                self.found = true;
            }
            if !self.found {
                visit::visit_expr_match(self, m);
            }
        }
    }
    let mut s = Scan {
        min_arms,
        found: false,
    };
    s.visit_block(block);
    s.found
}

/// Whether `block` matches sparse external protocol integers (e.g. HTTP status codes 200/404/500)
/// rather than a compact `0..N` enum discriminant set.
pub(super) fn body_has_non_compact_int_match(block: &syn::Block) -> bool {
    struct Scan {
        found: bool,
    }
    impl<'ast> Visit<'ast> for Scan {
        fn visit_expr_match(&mut self, m: &'ast syn::ExprMatch) {
            let mut vals = Vec::new();
            for arm in &m.arms {
                if let Pat::Lit(l) = &arm.pat
                    && let syn::Lit::Int(i) = &l.lit
                    && let Ok(v) = i.base10_parse::<i128>()
                {
                    vals.push(v);
                }
            }
            if vals.len() >= 3 && !is_compact_discriminant_set(&vals, 3) {
                self.found = true;
            }
            if !self.found {
                visit::visit_expr_match(self, m);
            }
        }
    }
    let mut s = Scan { found: false };
    s.visit_block(block);
    s.found
}

pub(super) fn body_has_enum_match(
    block: &syn::Block,
    scope: &ImportScope,
    self_ty: Option<&str>,
    min_arms: usize,
) -> bool {
    struct Scan<'a> {
        scope: &'a ImportScope,
        self_ty: Option<&'a str>,
        min_arms: usize,
        found: bool,
    }
    impl<'ast> Visit<'ast> for Scan<'_> {
        fn visit_expr_match(&mut self, m: &'ast syn::ExprMatch) {
            // Only one-variant arms that build a variant count: a converter maps variant to
            // variant, while an or-pattern arm (`A | B => Group`) classifies many variants into
            // one and a value arm (`A => tw!(..)`) computes data.
            let mut enum_arm_count = 0usize;
            let mut has_or_arm = false;
            let mut overflowed = false;
            for arm in &m.arms {
                match extract_arm_patterns_checked(&arm.pat, self.scope, self.self_ty) {
                    PatternExpansion::Ok(pats) => {
                        if pats.len() > 1 && pats.iter().any(|p| p.is_enum_variant) {
                            has_or_arm = true;
                        } else if let [p] = pats.as_slice()
                            && p.is_enum_variant
                            && builds_variant(&arm.body)
                        {
                            enum_arm_count += 1;
                        }
                    }
                    PatternExpansion::Overflow => {
                        overflowed = true;
                        break;
                    }
                }
            }
            if !overflowed && !has_or_arm && enum_arm_count >= self.min_arms {
                self.found = true;
            }
            if !self.found {
                visit::visit_expr_match(self, m);
            }
        }
    }
    let mut s = Scan {
        scope,
        self_ty,
        min_arms,
        found: false,
    };
    s.visit_block(block);
    s.found
}

/// Whether `block` delegates discriminant decoding to a derived `ReprEnum`/`WordEnum`/`nv_hybrid_enum`
/// decoder (`from_u8`, `try_from_u8`, `try_from_u32`, `try_from_word`, etc.) without a hand-written
/// compact integer-discriminant `match`.
pub(super) fn delegates_to_derived_decoder(block: &syn::Block) -> bool {
    if body_has_compact_int_match(block, 3) {
        return false;
    }
    struct Scan(bool);
    fn is_derived_decoder_name(name: &str) -> bool {
        matches!(
            name,
            "from_u8"
                | "try_from_u8"
                | "from_u16"
                | "try_from_u16"
                | "from_u32"
                | "try_from_u32"
                | "from_i32"
                | "try_from_i32"
                | "from_repr"
                | "try_from_word"
        )
    }
    impl<'ast> Visit<'ast> for Scan {
        fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
            if p.path.segments.len() >= 2
                && let Some(last) = p.path.segments.last()
                && is_derived_decoder_name(&last.ident.to_string())
            {
                self.0 = true;
            }
            if !self.0 {
                visit::visit_expr_path(self, p);
            }
        }
    }
    let mut s = Scan(false);
    s.visit_block(block);
    s.0
}

/// Whether `block` is a single `match` that classifies multiple variants into fewer variants via
/// or-patterns (e.g. `A | B => Group::One`) rather than a 1-to-1 enum mirror.
pub(super) fn body_is_many_to_one_classification(
    block: &syn::Block,
    scope: &ImportScope,
    self_ty: Option<&str>,
) -> bool {
    let [syn::Stmt::Expr(syn::Expr::Match(m), None)] = block.stmts.as_slice() else {
        return false;
    };
    let mut has_or_arm = false;
    for arm in &m.arms {
        if let PatternExpansion::Ok(pats) = extract_arm_patterns_checked(&arm.pat, scope, self_ty)
            && pats.len() > 1
            && pats.iter().any(|p| p.is_enum_variant)
        {
            has_or_arm = true;
            break;
        }
    }
    has_or_arm
}

/// Whether `expr` constructs an enum variant (`E::V`, `E::V(..)`, `E::V { .. }`, `Self::V`),
/// optionally wrapped in `Some` / `Ok` or a one-expression block.
fn builds_variant(expr: &syn::Expr) -> bool {
    let is_variant_path = |path: &syn::Path| path.segments.len() >= 2;
    match expr {
        syn::Expr::Path(p) => is_variant_path(&p.path),
        syn::Expr::Struct(s) => is_variant_path(&s.path),
        syn::Expr::Call(c) => match &*c.func {
            syn::Expr::Path(f) if is_variant_path(&f.path) => true,
            syn::Expr::Path(f) if f.path.is_ident("Some") || f.path.is_ident("Ok") => {
                c.args.len() == 1 && builds_variant(&c.args[0])
            }
            _ => false,
        },
        syn::Expr::Block(b) => match b.block.stmts.as_slice() {
            [syn::Stmt::Expr(e, None)] => builds_variant(e),
            _ => false,
        },
        syn::Expr::Paren(p) => builds_variant(&p.expr),
        _ => false,
    }
}

pub(super) fn is_discriminant_type(ty: &Type) -> bool {
    matches!(ty, Type::Path(tp) if tp.qself.is_none() && tp.path.segments.len() == 1
        && matches!(tp.path.segments[0].ident.to_string().as_str(), "u8" | "u16" | "u32" | "i32"))
}

pub(super) fn unwrap_option_or_result(ty: &Type) -> &Type {
    if let Type::Path(tp) = ty
        && let Some(last) = tp.path.segments.last()
        && matches!(last.ident.to_string().as_str(), "Result" | "Option")
        && let syn::PathArguments::AngleBracketed(args) = &last.arguments
        && let Some(syn::GenericArgument::Type(inner)) = args.args.first()
    {
        return inner;
    }
    ty
}

pub(super) fn type_is_collection_or_ref(ty: &Type) -> bool {
    match ty {
        Type::Reference(_) | Type::Slice(_) | Type::Array(_) => true,
        Type::Path(tp) => tp.path.segments.last().is_some_and(|s| s.ident == "Vec"),
        _ => false,
    }
}

pub(super) fn type_has_external_sdk(ty: &Type, scope: &ImportScope) -> bool {
    struct ExtScan<'a>(&'a ImportScope, bool);
    impl<'ast> Visit<'ast> for ExtScan<'_> {
        fn visit_path(&mut self, p: &'ast syn::Path) {
            if self.0.is_external_sdk_path(p) {
                self.1 = true;
            }
            visit::visit_path(self, p);
        }
    }
    let mut s = ExtScan(scope, false);
    s.visit_type(ty);
    s.1
}

pub(super) fn type_mentions_self(ty: &Type) -> bool {
    struct SelfScan(bool);
    impl<'ast> Visit<'ast> for SelfScan {
        fn visit_ident(&mut self, i: &'ast syn::Ident) {
            if i == "Self" {
                self.0 = true;
            }
        }
    }
    let mut s = SelfScan(false);
    s.visit_type(ty);
    s.0
}

/// Extracts an internal enum name ONLY when `ty` directly names an enum (or `&Enum` / `Option<Enum>` /
/// `Result<Enum, _>`), resolving `use ... as Alias;` and `type Alias = Enum;` through `ImportScope`
/// and never walking into container/slice/generic parameters like `&[Align]` or `BTreeMap<Align, u32>`.
pub(super) fn direct_internal_enum(
    ty: &Type,
    self_ty: Option<&str>,
    scope: &ImportScope,
    internal_enums: &BTreeSet<String>,
) -> Option<String> {
    let unwrapped = match ty {
        Type::Reference(r) => {
            if matches!(&*r.elem, Type::Slice(_) | Type::Array(_)) {
                return None;
            }
            unwrap_option_or_result(&r.elem)
        }
        other => unwrap_option_or_result(other),
    };
    let Type::Path(tp) = unwrapped else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    let last = tp.path.segments.last()?;
    if !matches!(last.arguments, syn::PathArguments::None) {
        return None;
    }
    let resolved = scope
        .resolve_type_path(&tp.path, self_ty)
        .map(|q| q.type_name)
        .unwrap_or_else(|| last.ident.to_string());
    internal_enums.contains(&resolved).then_some(resolved)
}
