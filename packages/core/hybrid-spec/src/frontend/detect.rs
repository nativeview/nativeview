//! Hardened AST-based detector for `#[...nativeview_hybrid_spec...]` attributes in Rust source files.
//!
//! Used by `nv codegen abi` discovery and `[INV:direct-ffi-specs-discovered]` guards to find every
//! Rust file that invokes `nativeview_hybrid_spec` — including aliased imports, `#[cfg_attr(...)]`, and
//! nested items inside `mod` / `fn` / `impl` / `trait` / `const` / `static` bodies — while ignoring
//! comments and string literals, and bounding parser recursion via [`super::stack::parse_on_stack`].

use std::collections::BTreeSet;

use proc_macro2::{TokenStream, TokenTree};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, Block, Expr, ForeignItem, ImplItem, Item, Meta, Path, Stmt, Token, TraitItem,
    UseTree,
};

use super::types::syn_error;
use super::{SPEC_ATTR, all_item_attrs, stack};

/// True if `source` parses as Rust invoking `nativeview_hybrid_spec` via any direct, qualified, aliased,
/// or `#[cfg_attr(...)]` attribute on any item (including inside `mod`, `fn`, `impl`, `trait`,
/// `const`, or `static` bodies), or mentions `nativeview_hybrid_spec` and fails to parse (so syntax errors
/// or oversized nesting in a spec file surface loudly). Comments and string literals return `false`.
pub fn source_has_hybrid_spec_attr(source: &str) -> bool {
    if !source.contains(SPEC_ATTR) {
        return false;
    }
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    let parsed = stack::parse_on_stack(body, |tokens| {
        let file: syn::File = syn::parse2(tokens).map_err(|e| syn_error(&e, body))?;
        let mut aliases = BTreeSet::new();
        collect_use_aliases(&file.items, &mut aliases);
        Ok(attrs_match(&file.attrs, &aliases) || items_match(&file.items, &aliases))
    });
    parsed.unwrap_or(true)
}

fn collect_use_tree(tree: &UseTree, aliases: &mut BTreeSet<String>) -> bool {
    match tree {
        UseTree::Path(p) => collect_use_tree(&p.tree, aliases),
        UseTree::Group(g) => {
            let mut changed = false;
            for item in &g.items {
                changed |= collect_use_tree(item, aliases);
            }
            changed
        }
        UseTree::Rename(r) => {
            let ident = r.ident.to_string();
            if ident == SPEC_ATTR || aliases.contains(&ident) {
                aliases.insert(r.rename.to_string())
            } else {
                false
            }
        }
        UseTree::Name(_) | UseTree::Glob(_) => false,
    }
}

fn collect_use_aliases(items: &[Item], aliases: &mut BTreeSet<String>) {
    loop {
        let mut changed = false;
        for item in items {
            if let Item::Use(u) = item {
                changed |= collect_use_tree(&u.tree, aliases);
            }
        }
        if !changed {
            break;
        }
    }
}

fn path_matches_spec(path: &Path, aliases: &BTreeSet<String>) -> bool {
    let Some(seg) = path.segments.last() else {
        return false;
    };
    seg.ident == SPEC_ATTR || (!aliases.is_empty() && aliases.contains(&seg.ident.to_string()))
}

fn tokens_mention_spec_or_alias(tokens: &TokenStream, aliases: &BTreeSet<String>) -> bool {
    tokens.clone().into_iter().any(|tt| match tt {
        TokenTree::Ident(id) => {
            id == SPEC_ATTR || (!aliases.is_empty() && aliases.contains(&id.to_string()))
        }
        TokenTree::Group(g) => tokens_mention_spec_or_alias(&g.stream(), aliases),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

fn meta_matches_spec(meta: &Meta, aliases: &BTreeSet<String>) -> bool {
    let path = meta.path();
    if path_matches_spec(path, aliases) {
        return true;
    }
    if path.segments.last().is_some_and(|s| s.ident == "cfg_attr")
        && let Meta::List(list) = meta
    {
        return cfg_attr_tokens_match(&list.tokens, aliases);
    }
    false
}

fn cfg_attr_tokens_match(tokens: &TokenStream, aliases: &BTreeSet<String>) -> bool {
    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
    match parser.parse2(tokens.clone()) {
        // Index 0 is the `cfg` predicate; indices 1.. are the conditionally applied attributes.
        Ok(metas) => metas.iter().skip(1).any(|m| meta_matches_spec(m, aliases)),
        // Fail closed if `cfg_attr(...)` has non-Meta syntax containing the spec name or an alias.
        Err(_) => tokens_mention_spec_or_alias(tokens, aliases),
    }
}

fn attrs_match(attrs: &[Attribute], aliases: &BTreeSet<String>) -> bool {
    attrs.iter().any(|attr| meta_matches_spec(&attr.meta, aliases))
}

fn items_match(items: &[Item], parent_aliases: &BTreeSet<String>) -> bool {
    let mut local_aliases;
    let aliases = if items.iter().any(|i| matches!(i, Item::Use(_))) {
        local_aliases = parent_aliases.clone();
        collect_use_aliases(items, &mut local_aliases);
        &local_aliases
    } else {
        parent_aliases
    };
    items.iter().any(|item| item_matches(item, aliases))
}

fn item_matches(item: &Item, aliases: &BTreeSet<String>) -> bool {
    if attrs_match(all_item_attrs(item), aliases) {
        return true;
    }
    match item {
        Item::Mod(m) => m
            .content
            .as_ref()
            .is_some_and(|(_, inner)| items_match(inner, aliases)),
        Item::Fn(f) => block_matches(&f.block, aliases),
        Item::Impl(imp) => imp.items.iter().any(|ii| match ii {
            ImplItem::Const(c) => attrs_match(&c.attrs, aliases) || expr_matches(&c.expr, aliases),
            ImplItem::Fn(f) => attrs_match(&f.attrs, aliases) || block_matches(&f.block, aliases),
            ImplItem::Type(t) => attrs_match(&t.attrs, aliases),
            ImplItem::Macro(m) => attrs_match(&m.attrs, aliases),
            _ => false,
        }),
        Item::Trait(t) => t.items.iter().any(|ti| match ti {
            TraitItem::Const(c) => {
                attrs_match(&c.attrs, aliases)
                    || c.default
                        .as_ref()
                        .is_some_and(|(_, e)| expr_matches(e, aliases))
            }
            TraitItem::Fn(f) => {
                attrs_match(&f.attrs, aliases)
                    || f.default
                        .as_ref()
                        .is_some_and(|b| block_matches(b, aliases))
            }
            TraitItem::Type(ty) => attrs_match(&ty.attrs, aliases),
            TraitItem::Macro(m) => attrs_match(&m.attrs, aliases),
            _ => false,
        }),
        Item::Const(c) => expr_matches(&c.expr, aliases),
        Item::Static(s) => expr_matches(&s.expr, aliases),
        Item::ForeignMod(fm) => fm.items.iter().any(|fi| match fi {
            ForeignItem::Fn(f) => attrs_match(&f.attrs, aliases),
            ForeignItem::Static(s) => attrs_match(&s.attrs, aliases),
            ForeignItem::Type(t) => attrs_match(&t.attrs, aliases),
            ForeignItem::Macro(m) => attrs_match(&m.attrs, aliases),
            _ => false,
        }),
        _ => false,
    }
}

fn block_matches(block: &Block, parent_aliases: &BTreeSet<String>) -> bool {
    let mut local_aliases;
    let aliases = if block
        .stmts
        .iter()
        .any(|s| matches!(s, Stmt::Item(Item::Use(_))))
    {
        local_aliases = parent_aliases.clone();
        loop {
            let mut changed = false;
            for stmt in &block.stmts {
                if let Stmt::Item(Item::Use(u)) = stmt {
                    changed |= collect_use_tree(&u.tree, &mut local_aliases);
                }
            }
            if !changed {
                break;
            }
        }
        &local_aliases
    } else {
        parent_aliases
    };
    block.stmts.iter().any(|stmt| match stmt {
        Stmt::Item(item) => item_matches(item, aliases),
        Stmt::Local(local) => {
            attrs_match(&local.attrs, aliases)
                || local.init.as_ref().is_some_and(|init| {
                    expr_matches(&init.expr, aliases)
                        || init
                            .diverge
                            .as_ref()
                            .is_some_and(|(_, e)| expr_matches(e, aliases))
                })
        }
        Stmt::Expr(expr, _) => expr_matches(expr, aliases),
        Stmt::Macro(mac) => attrs_match(&mac.attrs, aliases),
    })
}

fn expr_matches(expr: &Expr, aliases: &BTreeSet<String>) -> bool {
    match expr {
        Expr::Array(e) => attrs_match(&e.attrs, aliases) || e.elems.iter().any(|x| expr_matches(x, aliases)),
        Expr::Assign(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.left, aliases) || expr_matches(&e.right, aliases),
        Expr::Async(e) => attrs_match(&e.attrs, aliases) || block_matches(&e.block, aliases),
        Expr::Await(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.base, aliases),
        Expr::Binary(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.left, aliases) || expr_matches(&e.right, aliases),
        Expr::Block(e) => attrs_match(&e.attrs, aliases) || block_matches(&e.block, aliases),
        Expr::Break(e) => attrs_match(&e.attrs, aliases) || e.expr.as_ref().is_some_and(|x| expr_matches(x, aliases)),
        Expr::Call(e) => {
            attrs_match(&e.attrs, aliases)
                || expr_matches(&e.func, aliases)
                || e.args.iter().any(|x| expr_matches(x, aliases))
        }
        Expr::Cast(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases),
        Expr::Closure(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.body, aliases),
        Expr::Const(e) => attrs_match(&e.attrs, aliases) || block_matches(&e.block, aliases),
        Expr::Field(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.base, aliases),
        Expr::ForLoop(e) => {
            attrs_match(&e.attrs, aliases)
                || expr_matches(&e.expr, aliases)
                || block_matches(&e.body, aliases)
        }
        Expr::Group(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases),
        Expr::If(e) => {
            attrs_match(&e.attrs, aliases)
                || expr_matches(&e.cond, aliases)
                || block_matches(&e.then_branch, aliases)
                || e.else_branch
                    .as_ref()
                    .is_some_and(|(_, els)| expr_matches(els, aliases))
        }
        Expr::Index(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases) || expr_matches(&e.index, aliases),
        Expr::Let(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases),
        Expr::Loop(e) => attrs_match(&e.attrs, aliases) || block_matches(&e.body, aliases),
        Expr::Macro(e) => attrs_match(&e.attrs, aliases),
        Expr::Match(e) => {
            attrs_match(&e.attrs, aliases)
                || expr_matches(&e.expr, aliases)
                || e.arms.iter().any(|a| {
                    attrs_match(&a.attrs, aliases)
                        || a.guard.as_ref().is_some_and(|(_, g)| expr_matches(g, aliases))
                        || expr_matches(&a.body, aliases)
                })
        }
        Expr::MethodCall(e) => {
            attrs_match(&e.attrs, aliases)
                || expr_matches(&e.receiver, aliases)
                || e.args.iter().any(|x| expr_matches(x, aliases))
        }
        Expr::Paren(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases),
        Expr::Range(e) => {
            attrs_match(&e.attrs, aliases)
                || e.start.as_ref().is_some_and(|x| expr_matches(x, aliases))
                || e.end.as_ref().is_some_and(|x| expr_matches(x, aliases))
        }
        Expr::Reference(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases),
        Expr::Repeat(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases) || expr_matches(&e.len, aliases),
        Expr::Return(e) => attrs_match(&e.attrs, aliases) || e.expr.as_ref().is_some_and(|x| expr_matches(x, aliases)),
        Expr::Struct(e) => {
            attrs_match(&e.attrs, aliases)
                || e.fields.iter().any(|f| expr_matches(&f.expr, aliases))
                || e.rest.as_ref().is_some_and(|x| expr_matches(x, aliases))
        }
        Expr::Try(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases),
        Expr::TryBlock(e) => attrs_match(&e.attrs, aliases) || block_matches(&e.block, aliases),
        Expr::Tuple(e) => attrs_match(&e.attrs, aliases) || e.elems.iter().any(|x| expr_matches(x, aliases)),
        Expr::Unary(e) => attrs_match(&e.attrs, aliases) || expr_matches(&e.expr, aliases),
        Expr::Unsafe(e) => attrs_match(&e.attrs, aliases) || block_matches(&e.block, aliases),
        Expr::While(e) => {
            attrs_match(&e.attrs, aliases)
                || expr_matches(&e.cond, aliases)
                || block_matches(&e.body, aliases)
        }
        Expr::Yield(e) => attrs_match(&e.attrs, aliases) || e.expr.as_ref().is_some_and(|x| expr_matches(x, aliases)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::source_has_hybrid_spec_attr;

    #[test]
    fn detects_direct_and_qualified_spec_attrs() {
        assert!(source_has_hybrid_spec_attr(
            "#[nativeview_hybrid_spec(namespace = \"demo\")]\npub mod ffi {}\n"
        ));
        assert!(source_has_hybrid_spec_attr(
            "#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"demo\")]\npub mod ffi {}\n"
        ));
        // Works on non-mod item kinds too (`Impl`, `Const`, `Static`, `Type`, `Union`, `Use`, `Macro`).
        assert!(source_has_hybrid_spec_attr(
            "#[nativeview_hybrid_spec]\nconst X: u32 = 1;\n"
        ));
        assert!(source_has_hybrid_spec_attr(
            "#[nativeview_hybrid_spec]\ntype Alias = u32;\n"
        ));
        assert!(source_has_hybrid_spec_attr(
            "struct S;\n#[nativeview_hybrid_spec]\nimpl S {}\n"
        ));
    }

    #[test]
    fn detects_aliased_imports_including_nested_groups_and_renames() {
        assert!(source_has_hybrid_spec_attr(
            "use nativeview_hybrid_macros::nativeview_hybrid_spec as my_spec;\n#[my_spec(namespace = \"demo\")]\npub mod ffi {}\n"
        ));
        assert!(source_has_hybrid_spec_attr(
            "use nativeview_hybrid_macros::{self, sub::{nativeview_hybrid_spec as renamed_spec}};\n#[renamed_spec]\npub mod ffi {}\n"
        ));
        // Order-independent & chained renames.
        assert!(source_has_hybrid_spec_attr(
            "#[second]\npub mod ffi {}\nuse nativeview_hybrid_macros::nativeview_hybrid_spec as first;\nuse self::first as second;\n"
        ));
        // Unused alias without attribute must NOT trigger.
        assert!(!source_has_hybrid_spec_attr(
            "use nativeview_hybrid_macros::nativeview_hybrid_spec as my_spec;\npub fn plain() {}\n"
        ));
    }

    #[test]
    fn detects_cfg_attr_direct_qualified_aliased_and_nested() {
        assert!(source_has_hybrid_spec_attr(
            "#[cfg_attr(all(), nativeview_hybrid_spec(namespace = \"demo\"))]\npub mod ffi {}\n"
        ));
        assert!(source_has_hybrid_spec_attr(
            "#[cfg_attr(target_os = \"macos\", nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"demo\"))]\npub mod ffi {}\n"
        ));
        assert!(source_has_hybrid_spec_attr(
            "use nativeview_hybrid_macros::nativeview_hybrid_spec as hidden;\n#[cfg_attr(not(test), cfg_attr(all(), hidden(namespace = \"demo\")))]\npub mod ffi {}\n"
        ));
        // `cfg_attr` whose attribute is `doc = "nativeview_hybrid_spec"` must NOT trigger.
        assert!(!source_has_hybrid_spec_attr(
            "#[cfg_attr(all(), doc = \"#[nativeview_hybrid_spec]\")]\npub mod ffi {}\n"
        ));
    }

    #[test]
    fn detects_nested_mod_inside_fn_and_const_bodies() {
        assert!(source_has_hybrid_spec_attr(
            "fn wrapper() {\n    #[nativeview_hybrid_spec(namespace = \"hidden\")]\n    pub mod ffi {}\n}\n"
        ));
        assert!(source_has_hybrid_spec_attr(
            "fn wrapper() {\n    use nativeview_hybrid_macros::nativeview_hybrid_spec as local_spec;\n    if true {\n        #[local_spec]\n        pub mod ffi {}\n    }\n}\n"
        ));
        assert!(source_has_hybrid_spec_attr(
            "const _: () = {\n    #[nativeview_hybrid_spec]\n    mod hidden {}\n};\n"
        ));
    }

    #[test]
    fn ignores_comments_doc_comments_and_string_literals() {
        let src = r##"
// #[nativeview_hybrid_spec(namespace = "commented")]
/* #[nativeview_hybrid_macros::nativeview_hybrid_spec] pub mod ffi {} */
/// Mentions `#[nativeview_hybrid_spec]` in a doc comment.
pub const SAMPLE: &str = "#[nativeview_hybrid_spec(namespace = \"literal\")] pub mod ffi {}";
pub fn raw() -> &'static str {
    r#"use nativeview_hybrid_macros::nativeview_hybrid_spec as s; #[s] mod m {}"#
}
"##;
        assert!(!source_has_hybrid_spec_attr(src));
    }
}
