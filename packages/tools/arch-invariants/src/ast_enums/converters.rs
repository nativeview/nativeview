//! Workspace-wide duplicate `pub enum` and internal NV->NV enum/discriminant converter checks.
//!
//! Hardened across all production Rust files (`packages/`, `hosts/`, `examples/`):
//! - Detects exact-name duplicate `pub enum`s across ANY two workspace files (including non-core crates).
//! - Detects structural identical-unit-variant `pub enum` duplicates (`>= 4` unit variants) under different names.
//! - Detects `impl From`/`impl TryFrom` and body-matching enum/discriminant converters regardless of fn name,
//!   resolving `use ... as Alias;` / `type Alias = Enum;` through `ImportScope` and verifying actual
//!   enum-variant match bodies.

use std::collections::{BTreeMap, BTreeSet};

use syn::{Item, Visibility};

use crate::ast_layout::last_type_ident;
use crate::{is_cfg_test_attr, line_at, Violation};

use super::fingerprint::MIN_DUPLICATE_ARMS;
use super::inspect::{
    body_has_compact_int_match, body_has_enum_match, body_has_non_compact_int_match,
    body_is_many_to_one_classification, delegates_to_derived_decoder, direct_internal_enum,
    is_discriminant_type, resolve_type_canonical_name, type_has_external_sdk,
    type_is_collection_or_ref, type_mentions_self, unwrap_option_or_result,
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
    crate_root: String,
    line: usize,
    name: String,
    is_hybrid_enum: bool,
}

fn has_attr_ident(attrs: &[syn::Attribute], name: &str) -> bool {
    attrs
        .iter()
        .any(|a| a.path().segments.last().is_some_and(|s| s.ident == name))
}

fn crate_root_of(rel: &str) -> String {
    let take = if rel.starts_with("packages/") { 3 } else { 2 };
    rel.split('/').take(take).collect::<Vec<_>>().join("/")
}

fn report_enum_group(
    defs: &[&EnumDefInfo],
    variant_count: Option<usize>,
    reported_enum_locs: &mut BTreeSet<(String, usize)>,
    out: &mut Vec<Violation>,
) {
    let distinct_files: BTreeSet<&str> = defs.iter().map(|d| d.file.as_str()).collect();
    if distinct_files.len() < 2 {
        return;
    }
    if variant_count.is_some() {
        let distinct_names: BTreeSet<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        if distinct_names.len() < 2 {
            return;
        }
    }
    let summary = defs
        .iter()
        .map(|d| {
            if variant_count.is_some() {
                format!("{} ({}:{})", d.name, d.file, d.line)
            } else {
                format!("{}:{}", d.file, d.line)
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    for d in defs {
        if !reported_enum_locs.insert((d.file.clone(), d.line)) {
            continue;
        }
        let (snippet, reason) = match variant_count {
            Some(count) => (
                format!("pub enum {} (structural duplicates: {summary})", d.name),
                format!(
                    "Structurally identical `pub enum {}` ({count} identical unit variants) duplicated across workspace; collapse into one canonical type",
                    d.name
                ),
            ),
            None => (
                format!("pub enum {} (duplicates: {summary})", d.name),
                format!(
                    "Duplicate internal `pub enum {}` across {} workspace files; collapse into one canonical type",
                    d.name,
                    distinct_files.len()
                ),
            ),
        };
        out.push(Violation::new(&d.file, d.line, snippet, reason));
    }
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
            false,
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
        // Check non-hybrid enums workspace-wide, and ALSO check every crate internally (including
        // same-crate `#[nv_hybrid_enum]` vs domain enum duplicates). Cross-crate `#[nv_hybrid_enum]`
        // wire specs are self-contained per-module FFI schemas that cannot import core enums.
        let non_hybrid: Vec<&EnumDefInfo> = defs.iter().filter(|d| !d.is_hybrid_enum).collect();
        report_enum_group(&non_hybrid, None, &mut reported_enum_locs, out);
        let mut by_crate: BTreeMap<&str, Vec<&EnumDefInfo>> = BTreeMap::new();
        for d in defs {
            by_crate.entry(d.crate_root.as_str()).or_default().push(d);
        }
        for group in by_crate.values() {
            report_enum_group(group, None, &mut reported_enum_locs, out);
        }
    }

    for (variants, defs) in &by_variants {
        if variants.len() < MIN_DUPLICATE_ARMS {
            continue;
        }
        let non_hybrid: Vec<&EnumDefInfo> = defs.iter().filter(|d| !d.is_hybrid_enum).collect();
        report_enum_group(
            &non_hybrid,
            Some(variants.len()),
            &mut reported_enum_locs,
            out,
        );
        let mut by_crate: BTreeMap<&str, Vec<&EnumDefInfo>> = BTreeMap::new();
        for d in defs {
            by_crate.entry(d.crate_root.as_str()).or_default().push(d);
        }
        for group in by_crate.values() {
            report_enum_group(group, Some(variants.len()), &mut reported_enum_locs, out);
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
    in_hybrid_spec: bool,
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
                let is_hybrid_tagged = has_attr_ident(&en.attrs, "nv_hybrid_tagged_enum");
                let is_hybrid_enum =
                    !is_hybrid_tagged && (in_hybrid_spec || has_attr_ident(&en.attrs, "nv_hybrid_enum"));
                let all_unit = en
                    .variants
                    .iter()
                    .all(|v| matches!(v.fields, syn::Fields::Unit));
                let unit_variants: BTreeSet<String> = if all_unit {
                    en.variants.iter().map(|v| v.ident.to_string()).collect()
                } else {
                    BTreeSet::new()
                };
                if !is_hybrid_tagged {
                    let info = EnumDefInfo {
                        file: rel.to_string(),
                        crate_root: crate_root_of(rel),
                        line,
                        name: name.clone(),
                        is_hybrid_enum,
                    };
                    by_name.entry(name.clone()).or_default().push(info.clone());
                    if unit_variants.len() >= MIN_DUPLICATE_ARMS && !name.ends_with("Error") {
                        let key: Vec<String> = unit_variants.into_iter().collect();
                        by_variants.entry(key).or_default().push(info);
                    }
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
                    let child_hybrid =
                        in_hybrid_spec || has_attr_ident(&m.attrs, "nativeview_hybrid_spec");
                    collect_pub_enums(
                        rel,
                        sub,
                        &child,
                        child_hybrid,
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
                    && !carries(embedded_variant_types, &d, &s)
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

/// Whether a variant of `outer` holds an `inner`.
fn carries(
    embedded_variant_types: &BTreeMap<String, BTreeSet<String>>,
    outer: &str,
    inner: &str,
) -> bool {
    embedded_variant_types
        .get(outer)
        .is_some_and(|payloads| payloads.contains(inner))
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

    // An enum that carries the other one as a payload has more to say than it, so reading one from the other
    // (`Formula::Value(EntityValue)`, stored as an `EntityValue`) is a codec and not a copy to collapse.
    let one_carries_other = param_enums.iter().any(|param| {
        ret_enums.iter().any(|ret| {
            carries(embedded_variant_types, param, ret) || carries(embedded_variant_types, ret, param)
        })
    });

    let distinct_e2e = !param_enums.is_empty()
        && !ret_enums.is_empty()
        && param_enums != ret_enums
        && !crosses_payload_unit
        && !one_carries_other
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
