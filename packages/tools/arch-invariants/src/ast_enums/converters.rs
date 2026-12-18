//! Workspace-wide duplicate `pub enum` and internal NV->NV enum/discriminant converter checks.
//!
//! Hardened across all production Rust files (`packages/`, `hosts/`, `examples/`):
//! - Detects exact-name duplicate `pub enum`s across ANY two workspace files (including non-core crates).
//! - Detects structural identical-unit-variant `pub enum` duplicates (`>= 4` unit variants) under different names.
//! - Detects `impl From`/`impl TryFrom` and body-matching enum/discriminant converters regardless of fn name,
//!   resolving `use ... as Alias;` / `type Alias = Enum;` through `ImportScope` and verifying actual
//!   enum-variant match bodies.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::{self, Visit};
use syn::{Item, Pat, Type, Visibility};

use crate::ast_layout::last_type_ident;
use crate::{is_cfg_test_attr, line_at, Violation};

use super::fingerprint::MIN_DUPLICATE_ARMS;
use super::patterns::{
    extract_arm_patterns_checked, is_compact_discriminant_set, PatternExpansion,
};
use super::scope::ImportScope;

const EXTERNAL_BRIDGE_FN_PREFIXES: &[&str] = &[
    "to_taffy_",
    "from_taffy_",
    "to_skia_",
    "from_skia_",
    "to_web_",
    "to_accesskit_",
    "to_winit_",
    "to_parley_",
    "to_cosmic_",
];

#[derive(Clone)]
struct EnumDefInfo {
    file: String,
    line: usize,
    name: String,
}

pub fn scan_duplicate_enums_and_converters(
    files: &[(String, &str, &syn::File)],
    out: &mut Vec<Violation>,
) {
    let mut by_name: BTreeMap<String, Vec<EnumDefInfo>> = BTreeMap::new();
    let mut by_variants: BTreeMap<Vec<String>, Vec<EnumDefInfo>> = BTreeMap::new();
    let mut internal_enum_names = BTreeSet::new();
    let mut embedded_variant_types: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for (rel, _, ast) in files {
        if is_cfg_test_attr(&ast.attrs) {
            continue;
        }
        let mut scope = ImportScope::default();
        scope.ingest_items(&ast.items);
        collect_pub_enums(
            rel,
            &ast.items,
            &scope,
            &mut by_name,
            &mut by_variants,
            &mut internal_enum_names,
            &mut embedded_variant_types,
        );
    }

    let mut reported_enum_locs = BTreeSet::new();
    for (name, defs) in &by_name {
        if name.ends_with("Error") {
            continue;
        }
        let distinct: BTreeSet<&str> = defs.iter().map(|d| d.file.as_str()).collect();
        if distinct.len() >= 2 {
            let summary = defs
                .iter()
                .map(|d| format!("{}:{}", d.file, d.line))
                .collect::<Vec<_>>()
                .join(", ");
            for d in defs {
                reported_enum_locs.insert((d.file.clone(), d.line));
                out.push(Violation::new(
                    &d.file,
                    d.line,
                    format!("pub enum {name} (duplicates: {summary})"),
                    format!(
                        "Duplicate internal `pub enum {name}` across {} workspace files; collapse into one canonical type",
                        distinct.len()
                    ),
                ));
            }
        }
    }

    for (variants, defs) in &by_variants {
        if variants.len() < MIN_DUPLICATE_ARMS {
            continue;
        }
        let distinct_names: BTreeSet<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        let distinct_files: BTreeSet<&str> = defs.iter().map(|d| d.file.as_str()).collect();
        if distinct_names.len() >= 2 && distinct_files.len() >= 2 {
            let summary = defs
                .iter()
                .map(|d| format!("{} ({}:{})", d.name, d.file, d.line))
                .collect::<Vec<_>>()
                .join(", ");
            for d in defs {
                if reported_enum_locs.contains(&(d.file.clone(), d.line)) {
                    continue;
                }
                out.push(Violation::new(
                    &d.file,
                    d.line,
                    format!("pub enum {} (structural duplicates: {summary})", d.name),
                    format!(
                        "Structurally identical `pub enum {}` ({} identical unit variants) duplicated across workspace; collapse into one canonical type",
                        d.name,
                        variants.len()
                    ),
                ));
            }
        }
    }

    for (rel, raw, ast) in files {
        if is_cfg_test_attr(&ast.attrs) {
            continue;
        }
        let mut scope = ImportScope::default();
        scope.ingest_items(&ast.items);
        scan_converters_in_items(
            rel,
            raw,
            &ast.items,
            &scope,
            &internal_enum_names,
            &embedded_variant_types,
            out,
        );
    }
}

fn collect_pub_enums(
    rel: &str,
    items: &[Item],
    scope: &ImportScope,
    by_name: &mut BTreeMap<String, Vec<EnumDefInfo>>,
    by_variants: &mut BTreeMap<Vec<String>, Vec<EnumDefInfo>>,
    internal_names: &mut BTreeSet<String>,
    embedded_variant_types: &mut BTreeMap<String, BTreeSet<String>>,
) {
    for item in items {
        match item {
            Item::Enum(en)
                if !is_cfg_test_attr(&en.attrs) && matches!(en.vis, Visibility::Public(_)) =>
            {
                let name = en.ident.to_string();
                let line = en.ident.span().start().line;
                let all_unit = en
                    .variants
                    .iter()
                    .all(|v| matches!(v.fields, syn::Fields::Unit));
                let unit_variants: BTreeSet<String> = if all_unit {
                    en.variants.iter().map(|v| v.ident.to_string()).collect()
                } else {
                    BTreeSet::new()
                };
                let info = EnumDefInfo {
                    file: rel.to_string(),
                    line,
                    name: name.clone(),
                };
                by_name.entry(name.clone()).or_default().push(info.clone());
                if unit_variants.len() >= MIN_DUPLICATE_ARMS && !name.ends_with("Error") {
                    let key: Vec<String> = unit_variants.into_iter().collect();
                    by_variants.entry(key).or_default().push(info);
                }
                if !all_unit {
                    let entry = embedded_variant_types.entry(name.clone()).or_default();
                    for v in &en.variants {
                        for field in &v.fields {
                            if let Some(id) = resolve_type_canonical_name(&field.ty, scope)
                                .or_else(|| last_type_ident(&field.ty))
                            {
                                entry.insert(id);
                            }
                        }
                    }
                }
                if !name.ends_with("Error") {
                    internal_names.insert(name);
                }
            }
            Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                if let Some((_, sub)) = &m.content {
                    let child = ImportScope::child_for_inline_mod(scope, sub);
                    collect_pub_enums(
                        rel,
                        sub,
                        &child,
                        by_name,
                        by_variants,
                        internal_names,
                        embedded_variant_types,
                    );
                }
            }
            _ => {}
        }
    }
}

fn scan_converters_in_items(
    rel: &str,
    raw: &str,
    items: &[Item],
    scope: &ImportScope,
    internal_enums: &BTreeSet<String>,
    embedded_variant_types: &BTreeMap<String, BTreeSet<String>>,
    out: &mut Vec<Violation>,
) {
    for item in items {
        match item {
            Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                if let Some((_, sub)) = &m.content {
                    let child = ImportScope::child_for_inline_mod(scope, sub);
                    scan_converters_in_items(
                        rel,
                        raw,
                        sub,
                        &child,
                        internal_enums,
                        embedded_variant_types,
                        out,
                    );
                }
            }
            Item::Impl(imp) if !is_cfg_test_attr(&imp.attrs) => {
                let impl_ty = resolve_type_canonical_name(&imp.self_ty, scope)
                    .or_else(|| last_type_ident(&imp.self_ty));
                let mut flagged_from_impl = false;
                if let Some((_, trait_path, _)) = &imp.trait_
                    && let Some(seg) = trait_path.segments.last()
                    && (seg.ident == "From" || seg.ident == "TryFrom")
                    && let syn::PathArguments::AngleBracketed(args) = &seg.arguments
                    && let Some(syn::GenericArgument::Type(src_ty)) = args.args.first()
                    && !type_has_external_sdk(src_ty, scope)
                    && !type_has_external_sdk(&imp.self_ty, scope)
                    && let (Some(s), Some(d)) = (
                        resolve_type_canonical_name(src_ty, scope).or_else(|| last_type_ident(src_ty)),
                        impl_ty.clone(),
                    )
                    && s != d
                    && internal_enums.contains(&s)
                    && internal_enums.contains(&d)
                    && !embedded_variant_types
                        .get(&d)
                        .is_some_and(|fields| fields.contains(&s))
                {
                    flagged_from_impl = true;
                    let ln = imp.impl_token.span.start().line;
                    out.push(Violation::new(
                        rel,
                        ln,
                        line_at(raw, ln),
                        format!(
                            "Redundant internal NV-to-NV enum converter `impl {}<{s}> for {d}`; collapse into one canonical enum",
                            seg.ident
                        ),
                    ));
                }
                for ii in &imp.items {
                    if let syn::ImplItem::Fn(f) = ii
                        && !is_cfg_test_attr(&f.attrs)
                    {
                        if flagged_from_impl
                            && (f.sig.ident == "from" || f.sig.ident == "try_from")
                        {
                            continue;
                        }
                        check_converter_fn(
                            (rel, raw),
                            &f.sig,
                            &f.block,
                            impl_ty.as_deref(),
                            scope,
                            internal_enums,
                            embedded_variant_types,
                            out,
                        );
                    }
                }
            }
            Item::Fn(f) if !is_cfg_test_attr(&f.attrs) => {
                check_converter_fn(
                    (rel, raw),
                    &f.sig,
                    &f.block,
                    None,
                    scope,
                    internal_enums,
                    embedded_variant_types,
                    out,
                );
            }
            _ => {}
        }
    }
}

fn check_converter_fn(
    (rel, raw): (&str, &str),
    sig: &syn::Signature,
    block: &syn::Block,
    self_ty: Option<&str>,
    scope: &ImportScope,
    internal_enums: &BTreeSet<String>,
    embedded_variant_types: &BTreeMap<String, BTreeSet<String>>,
    out: &mut Vec<Violation>,
) {
    let name = sig.ident.to_string();
    if EXTERNAL_BRIDGE_FN_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return;
    }
    let syn::ReturnType::Type(_, ret_ty) = &sig.output else {
        return;
    };
    if type_has_external_sdk(ret_ty, scope) {
        return;
    }

    let mut takes_self = false;
    let mut param_tys = Vec::new();
    for input in &sig.inputs {
        match input {
            syn::FnArg::Receiver(_) => takes_self = true,
            syn::FnArg::Typed(pat_ty) => {
                if type_has_external_sdk(&pat_ty.ty, scope) {
                    return;
                }
                param_tys.push(&*pat_ty.ty);
            }
        }
    }

    let ok_ret = unwrap_option_or_result(ret_ty);
    if type_is_collection_or_ref(ok_ret) {
        return;
    }

    let mut param_enums = BTreeSet::new();
    if takes_self
        && let Some(st) = self_ty
        && internal_enums.contains(st)
    {
        param_enums.insert(st.to_string());
    }
    for ty in &param_tys {
        if let Some(en) = direct_internal_enum(ty, self_ty, scope, internal_enums) {
            param_enums.insert(en);
        }
    }
    let mut ret_enums = BTreeSet::new();
    if let Some(en) = direct_internal_enum(ok_ret, self_ty, scope, internal_enums) {
        ret_enums.insert(en);
    }

    // Borrowed `*View` / `*Ref` enum materializing its owned counterpart (`BoxShapeView::to_owned`,
    // `CanvasOpRef::to_owned`) is a zero-copy view conversion, not a redundant duplicate enum.
    if name == "to_owned"
        && takes_self
        && self_ty
            .and_then(|st| st.strip_suffix("View").or_else(|| st.strip_suffix("Ref")))
            .is_some_and(|owned| ret_enums.contains(owned))
    {
        return;
    }

    let total_args = param_tys.len() + usize::from(takes_self);
    let single_disc = param_tys.len() == 1 && is_discriminant_type(param_tys[0]);
    let is_named_converter = name.starts_with("decode_")
        || name.starts_with("map_")
        || name.starts_with("convert_")
        || name.starts_with("to_")
        || name.starts_with("from_")
        || matches!(name.as_str(), "from_u8" | "from_u32" | "to_u8");

    let is_self_disc_name = name.starts_with("from_u")
        || name.starts_with("from_i")
        || name.starts_with("from_word")
        || name.starts_with("from_code")
        || name.starts_with("decode_")
        || name.starts_with("map_")
        || name.starts_with("convert_");

    // `-> Self` only names an enum converter when `Self` is an internal enum: a struct's
    // `from_u32` (`ColorRgba`, packed word newtypes) unpacks bits, it decodes no discriminant.
    let self_is_internal_enum = self_ty.is_some_and(|st| internal_enums.contains(st));
    let delegates_derived = delegates_to_derived_decoder(block);
    let is_redundant_disc = !takes_self
        && !delegates_derived
        && single_disc
        && !body_has_non_compact_int_match(block)
        && ((self_is_internal_enum && type_mentions_self(ok_ret) && is_self_disc_name)
            || (!ret_enums.is_empty() && is_named_converter)
            || (!ret_enums.is_empty() && body_has_compact_int_match(block, 3)));

    // Projecting a payload-carrying tagged union to its unit tag enum (`Filter::kind -> FilterKind`)
    // or building a default payload from a unit tag (`FilterKind::identity -> Filter`) cannot be
    // collapsed into a single enum.
    let crosses_payload_unit = param_enums.len() == 1
        && ret_enums.len() == 1
        && (embedded_variant_types.contains_key(param_enums.iter().next().unwrap())
            != embedded_variant_types.contains_key(ret_enums.iter().next().unwrap()));

    let distinct_e2e = !param_enums.is_empty()
        && !ret_enums.is_empty()
        && param_enums != ret_enums
        && !crosses_payload_unit
        && !delegates_derived
        && total_args == 1
        && ((is_named_converter && !body_is_many_to_one_classification(block, scope, self_ty))
            || body_has_enum_match(block, scope, self_ty, 3));

    if is_redundant_disc || distinct_e2e {
        let ln = sig.ident.span().start().line;
        out.push(Violation::new(
            rel,
            ln,
            line_at(raw, ln),
            format!(
                "Manual internal enum/discriminant converter `fn {name}`; use canonical `#[derive(ReprEnum)]` / `#[derive(WordEnum)]` / `#[derive(NvCodec)]` type directly"
            ),
        ));
    }
}

fn resolve_type_canonical_name(ty: &Type, scope: &ImportScope) -> Option<String> {
    let Type::Path(tp) = ty else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    scope.resolve_type_path(&tp.path, None).map(|q| q.type_name)
}

fn body_has_compact_int_match(block: &syn::Block, min_arms: usize) -> bool {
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
fn body_has_non_compact_int_match(block: &syn::Block) -> bool {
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

fn body_has_enum_match(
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

/// Whether `block` is a single direct delegation to a derived `ReprEnum`/`WordEnum` decoder
/// (e.g. `impl BytePref for T { fn from_byte(b: u8) -> Self { Self::from_u8(b) } }`).
fn delegates_to_derived_decoder(block: &syn::Block) -> bool {
    let [syn::Stmt::Expr(syn::Expr::Call(call), None)] = block.stmts.as_slice() else {
        return false;
    };
    let syn::Expr::Path(p) = &*call.func else {
        return false;
    };
    let Some(last) = p.path.segments.last() else {
        return false;
    };
    matches!(
        last.ident.to_string().as_str(),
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

/// Whether `block` is a single `match` that classifies multiple variants into fewer variants via
/// or-patterns (e.g. `A | B => Group::One`) rather than a 1-to-1 enum mirror.
fn body_is_many_to_one_classification(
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
            syn::Expr::Path(f)
                if f.path.is_ident("Some") || f.path.is_ident("Ok") =>
            {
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

fn is_discriminant_type(ty: &Type) -> bool {
    matches!(ty, Type::Path(tp) if tp.qself.is_none() && tp.path.segments.len() == 1
        && matches!(tp.path.segments[0].ident.to_string().as_str(), "u8" | "u16" | "u32" | "i32"))
}

fn unwrap_option_or_result(ty: &Type) -> &Type {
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

fn type_is_collection_or_ref(ty: &Type) -> bool {
    match ty {
        Type::Reference(_) | Type::Slice(_) | Type::Array(_) => true,
        Type::Path(tp) => tp.path.segments.last().is_some_and(|s| s.ident == "Vec"),
        _ => false,
    }
}

fn type_has_external_sdk(ty: &Type, scope: &ImportScope) -> bool {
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

fn type_mentions_self(ty: &Type) -> bool {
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
fn direct_internal_enum(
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
