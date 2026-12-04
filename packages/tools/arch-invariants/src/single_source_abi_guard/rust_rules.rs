//! Rule B (Rust side) and Rule C `syn` AST scanners for `[INV:single-source-generated-abi]`.

use std::collections::BTreeMap;

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::Visit;
use syn::{Attribute, Item, Lit};

use crate::ast_layout::has_attr_list_ident;
use crate::is_cfg_test_attr;

use super::is_nv_type_name;

const RUST_REPR_INTS: &[&str] = &[
    "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize",
];

/// Rule B helper: collects every Rust `#[repr(C|transparent|<int>)]` `struct`/`enum`/`union`
/// name starting with `Nv` (plus any explicit `#[nativeview_abi(name = "Nv...")]` ABI name).
pub fn collect_rust_repr_nv_types(rel: &str, ast: &syn::File, out: &mut BTreeMap<String, String>) {
    if is_cfg_test_attr(&ast.attrs) {
        return;
    }
    collect_rust_repr_items(rel, &ast.items, out);
}

fn collect_rust_repr_items(rel: &str, items: &[Item], out: &mut BTreeMap<String, String>) {
    for item in items {
        match item {
            Item::Mod(m) if !is_cfg_test_attr(&m.attrs) => {
                if let Some((_, sub)) = &m.content {
                    collect_rust_repr_items(rel, sub, out);
                }
            }
            Item::Struct(s) if !is_cfg_test_attr(&s.attrs) && has_abi_repr(&s.attrs) => {
                record_rust_abi_names(rel, &s.ident.to_string(), &s.attrs, out);
            }
            Item::Enum(e) if !is_cfg_test_attr(&e.attrs) && has_abi_repr(&e.attrs) => {
                record_rust_abi_names(rel, &e.ident.to_string(), &e.attrs, out);
            }
            Item::Union(u) if !is_cfg_test_attr(&u.attrs) && has_abi_repr(&u.attrs) => {
                record_rust_abi_names(rel, &u.ident.to_string(), &u.attrs, out);
            }
            _ => {}
        }
    }
}

fn record_rust_abi_names(
    rel: &str,
    rust_name: &str,
    attrs: &[Attribute],
    out: &mut BTreeMap<String, String>,
) {
    if is_nv_type_name(rust_name) {
        out.entry(rust_name.to_owned()).or_insert_with(|| rel.to_owned());
    }
    if let Some(abi_name) = extract_nv_abi_name(attrs)
        && is_nv_type_name(&abi_name)
    {
        out.entry(abi_name).or_insert_with(|| rel.to_owned());
    }
}

fn has_abi_repr(attrs: &[Attribute]) -> bool {
    has_attr_list_ident(attrs, "repr", "C")
        || has_attr_list_ident(attrs, "repr", "transparent")
        || RUST_REPR_INTS
            .iter()
            .any(|int_ty| has_attr_list_ident(attrs, "repr", int_ty))
}

fn extract_nv_abi_name(attrs: &[Attribute]) -> Option<String> {
    for a in attrs {
        if !a.path().is_ident("nativeview_abi") {
            continue;
        }
        let mut found = None;
        let _ = a.parse_nested_meta(|meta| {
            if meta.path.is_ident("name")
                && let Ok(val) = meta.value()
                && let Ok(Lit::Str(s)) = val.parse::<Lit>()
            {
                found = Some(s.value());
            } else if meta.input.peek(syn::Token![=]) {
                let _: Result<syn::Expr, _> = meta.value().and_then(|v| v.parse());
            } else if meta.input.peek(syn::token::Paren) {
                let _ = meta.parse_nested_meta(|_| Ok(()));
            }
            Ok(())
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Rule C helper: extracts every `(struct_name, line)` referenced as the first argument of
/// `offset_of!(StructName, ...)` (including generic types and spaced `offset_of !(...)`) in
/// non-`#[cfg(test)]` Rust AST items.
pub fn extract_rust_offset_of_targets(ast: &syn::File) -> Vec<(String, usize)> {
    if is_cfg_test_attr(&ast.attrs) {
        return Vec::new();
    }
    struct OffsetOfVisitor {
        hits: Vec<(String, usize)>,
    }
    impl<'ast> Visit<'ast> for OffsetOfVisitor {
        fn visit_item_mod(&mut self, i: &'ast syn::ItemMod) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_mod(self, i);
            }
        }
        fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_fn(self, i);
            }
        }
        fn visit_item_const(&mut self, i: &'ast syn::ItemConst) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_const(self, i);
            }
        }
        fn visit_item_static(&mut self, i: &'ast syn::ItemStatic) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_static(self, i);
            }
        }
        fn visit_item_macro(&mut self, i: &'ast syn::ItemMacro) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_macro(self, i);
            }
        }
        fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_impl(self, i);
            }
        }
        fn visit_item_trait(&mut self, i: &'ast syn::ItemTrait) {
            if !is_cfg_test_attr(&i.attrs) {
                syn::visit::visit_item_trait(self, i);
            }
        }
        fn visit_macro(&mut self, m: &'ast syn::Macro) {
            if m.path.segments.last().is_some_and(|s| s.ident == "offset_of") {
                if let Some(ty) = first_type_ident_before_comma(m.tokens.clone()) {
                    let line = m.path.segments.last().map_or(1, |s| s.ident.span().start().line);
                    self.hits.push((ty, line));
                }
            } else {
                scan_token_stream_for_offset_of(m.tokens.clone(), &mut self.hits);
            }
        }
    }
    let mut visitor = OffsetOfVisitor { hits: Vec::new() };
    visitor.visit_file(ast);
    visitor.hits
}

fn scan_token_stream_for_offset_of(ts: TokenStream, hits: &mut Vec<(String, usize)>) {
    let trees: Vec<TokenTree> = ts.into_iter().collect();
    let mut i = 0usize;
    while i < trees.len() {
        match &trees[i] {
            TokenTree::Ident(id) if id == "offset_of" => {
                if matches!(trees.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!')
                    && let Some(TokenTree::Group(g)) = trees.get(i + 2)
                {
                    if let Some(ty) = first_type_ident_before_comma(g.stream()) {
                        hits.push((ty, id.span().start().line));
                    }
                    i += 3;
                    continue;
                }
            }
            TokenTree::Group(g) => {
                scan_token_stream_for_offset_of(g.stream(), hits);
            }
            _ => {}
        }
        i += 1;
    }
}

fn first_type_ident_before_comma(ts: TokenStream) -> Option<String> {
    let mut last_ident = None;
    let mut angle_depth = 0usize;
    for tt in ts {
        match tt {
            TokenTree::Punct(p) => match p.as_char() {
                '<' => angle_depth += 1,
                '>' => angle_depth = angle_depth.saturating_sub(1),
                ',' if angle_depth == 0 => break,
                _ => {}
            },
            TokenTree::Ident(id) if angle_depth == 0 => last_ident = Some(id.to_string()),
            _ => {}
        }
    }
    last_ident
}
