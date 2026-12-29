//! `#[derive(NvTable)]` field hygiene, `Unset` sentinel enum variants, manual `SET_*` masks, and
//! Tier-1 `encode_bytes`/`decode_bytes` AST scanners.

use syn::{Attribute, Fields, ImplItem, Item, Type};

use crate::ast_layout::{has_attr_list_ident, last_type_ident};
use crate::{Violation, is_cfg_test_attr, line_at};

const MAGIC_SENTINEL_DEFAULTS: &[&str] = &[
    "default(u8::MAX)",
    "default(u16::MAX)",
    "default(u32::MAX)",
    "default(i16::MIN)",
    "default(i32::MIN)",
    "default(f32::NAN)",
    "default(f32::INFINITY)",
    "default(f32::NEG_INFINITY)",
];

/// Scans production Rust files under `packages/` for `#[derive(NvTable)]` field hygiene,
/// `Unset` sentinel enum variants, manual `SET_*` mask constants, Tier-1 `encode_bytes`/
/// and `decode_bytes` on `#[repr(C)]` files.
pub fn scan_table_and_codec_hygiene(
    rel: &str,
    raw: &str,
    ast: &syn::File,
    out: &mut Vec<Violation>,
) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }

    let check_unset = rel.starts_with("packages/core/tables/")
        || (rel.starts_with("packages/modules/") && rel.matches('/').count() >= 4);
    let check_set_masks = rel.starts_with("packages/core/tables/");
    let in_core = rel.starts_with("packages/core/");
    let has_repr_c = file_has_repr_c_struct(&ast.items);

    scan_table_items(
        rel,
        raw,
        &ast.items,
        check_unset,
        check_set_masks,
        in_core && has_repr_c,
        out,
    );
}

fn scan_table_items(
    rel: &str,
    raw: &str,
    items: &[Item],
    check_unset: bool,
    check_set_masks: bool,
    check_tier1_bytes: bool,
    out: &mut Vec<Violation>,
) {
    for item in items {
        match item {
            Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                if let Some((_, sub)) = &m.content {
                    scan_table_items(
                        rel,
                        raw,
                        sub,
                        check_unset,
                        check_set_masks,
                        check_tier1_bytes,
                        out,
                    );
                }
            }
            Item::Struct(st)
                if !is_cfg_test_attr(&st.attrs)
                    && has_attr_list_ident(&st.attrs, "derive", "NvTable") =>
            {
                if let Fields::Named(named) = &st.fields {
                    let all_names: Vec<String> = named
                        .named
                        .iter()
                        .filter_map(|f| f.ident.as_ref().map(ToString::to_string))
                        .collect();
                    for field in &named.named {
                        let Some(ident) = &field.ident else { continue };
                        let fname = ident.to_string();
                        let ln = ident.span().start().line;
                        let ty_name = last_type_ident(&field.ty).unwrap_or_default();

                        if let Some(bits_n) = extract_bits_attr(&field.attrs)
                            && !is_valid_narrowing_bits(&field.ty, bits_n)
                        {
                            out.push(Violation::new(
                                rel,
                                ln,
                                line_at(raw, ln),
                                format!(
                                    "Redundant/invalid `#[bits({bits_n})]` on `{fname}: {ty_name}` in #[derive(NvTable)]; only valid when strictly narrowing an integer primitive (`u8`/`u16`/`u32`/`i8`/`i16`/`i32`)"
                                ),
                            ));
                        }
                        for attr in &field.attrs {
                            let compact: String = quote_attr_compact(attr);
                            for &sentinel in MAGIC_SENTINEL_DEFAULTS {
                                if compact.contains(sentinel) {
                                    out.push(Violation::new(
                                        rel,
                                        ln,
                                        line_at(raw, ln),
                                        format!(
                                            "Magic sentinel `#[{sentinel}]` in NvTable is banned; use `Option<T>`"
                                        ),
                                    ));
                                }
                            }
                        }
                        if is_split_bool_sentinel(&fname, &field.ty, &all_names) {
                            out.push(Violation::new(
                                rel,
                                ln,
                                line_at(raw, ln),
                                format!(
                                    "Split boolean presence sentinel `{fname}` in NvTable is banned; fold into `Option<T>`"
                                ),
                            ));
                        }
                    }
                }
            }
            Item::Enum(en) if check_unset && !is_cfg_test_attr(&en.attrs) => {
                for variant in &en.variants {
                    if variant.ident == "Unset" {
                        let ln = variant.ident.span().start().line;
                        out.push(Violation::new(
                            rel,
                            ln,
                            line_at(raw, ln),
                            format!(
                                "Hand-rolled `Unset` sentinel variant in enum `{}` is banned; model optionality with `Option<{}>`",
                                en.ident, en.ident
                            ),
                        ));
                    }
                }
            }
            Item::Const(c)
                if check_set_masks
                    && !is_cfg_test_attr(&c.attrs)
                    && c.ident.to_string().starts_with("SET_") =>
            {
                let ln = c.ident.span().start().line;
                out.push(Violation::new(
                    rel,
                    ln,
                    line_at(raw, ln),
                    "Manual `SET_*` mask constants are banned; use `#[nv_table(inherited)]`",
                ));
            }
            Item::Fn(f) if !is_cfg_test_attr(&f.attrs) => {
                if check_tier1_bytes
                    && matches!(f.sig.ident.to_string().as_str(), "encode_bytes" | "decode_bytes")
                {
                    let ln = f.sig.ident.span().start().line;
                    out.push(Violation::new(
                        rel,
                        ln,
                        line_at(raw, ln),
                        "Hand-written `encode_bytes`/`decode_bytes` on Tier 1 `#[repr(C)]` POD is banned; pass typed memory or derive `#[derive(NvCodec)]`",
                    ));
                }
            }
            Item::Impl(imp) if !is_cfg_test_attr(&imp.attrs) => {
                for ii in &imp.items {
                    match ii {
                        ImplItem::Const(c)
                            if check_set_masks
                                && !is_cfg_test_attr(&c.attrs)
                                && c.ident.to_string().starts_with("SET_") =>
                        {
                            let ln = c.ident.span().start().line;
                            out.push(Violation::new(
                                rel,
                                ln,
                                line_at(raw, ln),
                                "Manual `SET_*` mask constants are banned; use `#[nv_table(inherited)]`",
                            ));
                        }
                        ImplItem::Fn(f)
                            if !is_cfg_test_attr(&f.attrs)
                                && check_tier1_bytes
                                && matches!(
                                    f.sig.ident.to_string().as_str(),
                                    "encode_bytes" | "decode_bytes"
                                ) =>
                        {
                            let ln = f.sig.ident.span().start().line;
                            out.push(Violation::new(
                                rel,
                                ln,
                                line_at(raw, ln),
                                "Hand-written `encode_bytes`/`decode_bytes` on Tier 1 `#[repr(C)]` POD is banned; pass typed memory or derive `#[derive(NvCodec)]`",
                            ));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

fn file_has_repr_c_struct(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        Item::Struct(st) if !is_cfg_test_attr(&st.attrs) => {
            has_attr_list_ident(&st.attrs, "repr", "C")
        }
        Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => m
            .content
            .as_ref()
            .is_some_and(|(_, sub)| file_has_repr_c_struct(sub)),
        _ => false,
    })
}

fn quote_attr_compact(attr: &Attribute) -> String {
    match &attr.meta {
        syn::Meta::List(list) => {
            let mut s = format!(
                "{}({})",
                list.path
                    .segments
                    .last()
                    .map(|p| p.ident.to_string())
                    .unwrap_or_default(),
                list.tokens
            );
            s.retain(|c| !c.is_whitespace());
            s
        }
        _ => String::new(),
    }
}

fn extract_bits_attr(attrs: &[Attribute]) -> Option<usize> {
    for attr in attrs {
        if attr.path().is_ident("bits")
            && let Ok(syn::Lit::Int(int)) = attr.parse_args::<syn::Lit>()
            && let Ok(n) = int.base10_parse::<usize>()
        {
            return Some(n);
        }
    }
    None
}

fn is_valid_narrowing_bits(ty: &Type, bits_n: usize) -> bool {
    let Type::Path(tp) = ty else {
        return false;
    };
    if tp.qself.is_some() || tp.path.segments.len() != 1 {
        return false;
    }
    let natural = match tp.path.segments[0].ident.to_string().as_str() {
        "u8" | "i8" => 8,
        "u16" | "i16" => 16,
        "u32" | "i32" => 32,
        _ => return false,
    };
    bits_n > 0 && bits_n < natural
}

fn is_split_bool_sentinel(fname: &str, ty: &Type, all_fields: &[String]) -> bool {
    if last_type_ident(ty).as_deref() != Some("bool") {
        return false;
    }
    if fname.ends_with("_enabled")
        || fname.ends_with("_set")
        || fname.ends_with("_present")
        || fname.ends_with("_specified")
    {
        return true;
    }
    fname
        .strip_prefix("has_")
        .is_some_and(|stem| all_fields.iter().any(|other| other == stem))
}
