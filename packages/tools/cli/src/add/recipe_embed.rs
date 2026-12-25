//! Local `recipe! { pub struct <R> for ... }` embedding and resolution rewiring for `nv add` (C1).

use nativeview_ui::source::RECIPE_FILES;
use proc_macro2::{TokenStream, TokenTree};
use syn::visit::{self, Visit};

use super::rewrite::{
    apply_edits, expand_whole_line_span, insert_after_inner_docs, rewrite_ident_path,
    strip_recipe_sections, LineIndex,
};

/// Recipes whose `Props` carry declarative `skin` and `terminal` axes.
const TUNED_RECIPES: &[&str] = &[
    "ButtonRecipe",
    "IconButtonRecipe",
    "BadgeRecipe",
    "CardRecipe",
    "InputRecipe",
    "SelectRecipe",
    "ComboboxRecipe",
    "PopoverRecipe",
    "DropdownMenuRecipe",
    "ContextMenuRecipe",
];

/// Embeds the editable `recipe! { pub struct <R> for ... }` override on a copied component and
/// rewires `match recipe_theme` resolution so edits to the local recipe ALWAYS apply under `None`,
/// static `ThemeProvider`, reactive `ThemeProvider`, and `UiProvider` while honoring `skin` and
/// `terminal` axes (C1).
pub(super) fn embed_local_recipe(src: &str, recipe_name: &str, target_crate: &str) -> String {
    let Some(recipe_block) = extract_recipe_for_override(recipe_name, target_crate) else {
        return src.to_owned();
    };
    let mut out = strip_imported_recipe_idents(src, recipe_name, target_crate);
    out = rewrite_local_recipe_resolution(&out, recipe_name, target_crate);
    out = ensure_recipe_macro_import(&out);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
    out.push_str(&recipe_block);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Rewrites every `match recipe_theme { Some(sig) => ..., None => <recipe_name>.resolve_slots(arg) }`
/// in a copied component so edits to its local `recipe!` ALWAYS take effect under `None`, static
/// `ThemeProvider`, reactive `ThemeProvider`, and `UiProvider` while still honoring active `skin`
/// and `terminal` axes (C1).
fn rewrite_local_recipe_resolution(src: &str, recipe_name: &str, target_crate: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let index = LineIndex::new(src);
    let is_tuned = TUNED_RECIPES.contains(&recipe_name);

    struct MatchRewriter<'a> {
        src: &'a str,
        index: &'a LineIndex,
        recipe_name: &'a str,
        target_crate: &'a str,
        is_tuned: bool,
        edits: Vec<(usize, usize, String)>,
    }

    impl<'ast> Visit<'ast> for MatchRewriter<'_> {
        fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
            if let syn::Expr::Path(ep) = node.expr.as_ref()
                && ep.path.is_ident("recipe_theme")
                && node.arms.len() == 2
                && let Some(arg_expr) = extract_none_resolve_arg(&node.arms[1], self.recipe_name)
            {
                let (as_, ae) = self.index.spanned_range(self.src, arg_expr);
                let arg_text = self.src[as_..ae].trim();
                let replacement = if self.is_tuned {
                    let cloned_expr = match arg_expr {
                        syn::Expr::Reference(r) => {
                            let (is_, ie) = self.index.spanned_range(self.src, r.expr.as_ref());
                            let inner = self.src[is_..ie].trim();
                            if matches!(
                                r.expr.as_ref(),
                                syn::Expr::Path(_)
                                    | syn::Expr::Struct(_)
                                    | syn::Expr::Call(_)
                                    | syn::Expr::MethodCall(_)
                                    | syn::Expr::Field(_)
                            ) {
                                format!("{inner}.clone()")
                            } else {
                                format!("({inner}).clone()")
                            }
                        }
                        syn::Expr::Path(_) => format!("(*{arg_text}).clone()"),
                        _ => format!("(*({arg_text})).clone()"),
                    };
                    format!(
                        "{{\n    let mut __nv_props = {cloned_expr};\n    if let Some(sig) = recipe_theme {{\n        sig.with(|rt| {{\n            __nv_props.skin = rt.skin();\n            __nv_props.terminal = rt.is_terminal();\n        }});\n    }} else {{\n        let __nv_theme = {tc}::use_theme();\n        __nv_props.skin = __nv_theme.skin;\n        __nv_props.terminal = matches!(__nv_theme.look, {tc}::PlatformLook::Terminal);\n    }}\n    {rn}.resolve_slots(&__nv_props)\n}}",
                        tc = self.target_crate,
                        rn = self.recipe_name,
                    )
                } else {
                    format!(
                        "{{\n    let _ = recipe_theme;\n    {rn}.resolve_slots({arg_text})\n}}",
                        rn = self.recipe_name,
                    )
                };
                let (s, e) = self.index.spanned_range(self.src, node);
                self.edits.push((s, e, replacement));
                return;
            }
            visit::visit_expr_match(self, node);
        }
    }

    let mut rewriter = MatchRewriter {
        src,
        index: &index,
        recipe_name,
        target_crate,
        is_tuned,
        edits: Vec::new(),
    };
    rewriter.visit_file(&ast);
    apply_edits(src, rewriter.edits)
}

fn extract_none_resolve_arg<'a>(arm: &'a syn::Arm, recipe_name: &str) -> Option<&'a syn::Expr> {
    let syn::Pat::Ident(pat_id) = &arm.pat else {
        return None;
    };
    if pat_id.ident != "None" {
        return None;
    }
    let syn::Expr::MethodCall(mc) = arm.body.as_ref() else {
        return None;
    };
    if mc.method != "resolve_slots" || mc.args.len() != 1 {
        return None;
    }
    let syn::Expr::Path(recv) = mc.receiver.as_ref() else {
        return None;
    };
    if !recv.path.is_ident(recipe_name) {
        return None;
    }
    mc.args.first()
}

/// Extracts `recipe! { ... pub struct <recipe_name> { ... } }` from `nativeview_ui::source` and
/// converts it to `recipe! { pub struct <recipe_name> for <target_crate>::recipes::<recipe_name> { ... } }`
/// using `syn` + `proc_macro2` token spans.
pub fn extract_recipe_for_override(recipe_name: &str, target_crate: &str) -> Option<String> {
    for file in RECIPE_FILES {
        let Ok(ast) = syn::parse_file(file) else {
            continue;
        };
        let index = LineIndex::new(file);
        for item in &ast.items {
            let syn::Item::Macro(m) = item else {
                continue;
            };
            if !m.mac.path.is_ident("recipe") {
                continue;
            }
            if !macro_defines_struct(m.mac.tokens.clone(), recipe_name) {
                continue;
            }
            let (s, e) = index.spanned_range(file, &m.mac);
            let raw_block = &file[s..e];
            let header_needle = format!("pub struct {recipe_name} {{");
            let mut converted = raw_block.replacen(
                &header_needle,
                &format!("pub struct {recipe_name} for {target_crate}::recipes::{recipe_name} {{"),
                1,
            );
            converted = strip_recipe_sections(&converted, &["slots", "default_variants"]);
            converted = rewrite_ident_path(&converted, "crate", target_crate);
            return Some(converted);
        }
    }
    None
}

fn macro_defines_struct(stream: TokenStream, name: &str) -> bool {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    for w in trees.windows(2) {
        if let (TokenTree::Ident(kw), TokenTree::Ident(id)) = (&w[0], &w[1])
            && kw == "struct"
            && id == name
        {
            return true;
        }
    }
    false
}

/// Removes `<RecipeName>` and `<RecipeName>Props` from `use <target_crate>::recipes::{ ... };`
/// because the embedded `recipe! { pub struct <RecipeName> for ... }` defines them locally.
fn strip_imported_recipe_idents(src: &str, recipe_name: &str, target_crate: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let props_name = format!("{recipe_name}Props");
    let index = LineIndex::new(src);
    let mut edits = Vec::new();

    for item in &ast.items {
        let syn::Item::Use(u) = item else {
            continue;
        };
        let syn::UseTree::Path(p1) = &u.tree else {
            continue;
        };
        if p1.ident != target_crate {
            continue;
        }
        let syn::UseTree::Path(p2) = p1.tree.as_ref() else {
            continue;
        };
        if p2.ident != "recipes" {
            continue;
        }
        let mut kept: Vec<String> = Vec::new();
        let mut removed_any = false;
        collect_kept_recipe_imports(&p2.tree, recipe_name, &props_name, &mut kept, &mut removed_any);
        if !removed_any {
            continue;
        }
        let (s, e) = index.spanned_range(src, u);
        let (ws, we) = expand_whole_line_span(src, s, e);
        let replacement = if kept.is_empty() {
            String::new()
        } else if kept.len() == 1 {
            format!("use {target_crate}::recipes::{};\n", kept[0])
        } else {
            format!("use {target_crate}::recipes::{{{}}};\n", kept.join(", "))
        };
        edits.push((ws, we, replacement));
    }

    apply_edits(src, edits)
}

fn collect_kept_recipe_imports(
    tree: &syn::UseTree,
    recipe_name: &str,
    props_name: &str,
    kept: &mut Vec<String>,
    removed_any: &mut bool,
) {
    match tree {
        syn::UseTree::Name(n) => {
            let s = n.ident.to_string();
            if s == recipe_name || s == props_name {
                *removed_any = true;
            } else {
                kept.push(s);
            }
        }
        syn::UseTree::Rename(r) => {
            let s = r.ident.to_string();
            if s == recipe_name || s == props_name {
                *removed_any = true;
            } else {
                kept.push(format!("{s} as {}", r.rename));
            }
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_kept_recipe_imports(item, recipe_name, props_name, kept, removed_any);
            }
        }
        _ => {}
    }
}

fn ensure_recipe_macro_import(src: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return insert_after_inner_docs(src, "use nativeview_style::recipe;\n");
    };
    let index = LineIndex::new(src);
    for item in &ast.items {
        let syn::Item::Use(u) = item else {
            continue;
        };
        let syn::UseTree::Path(p) = &u.tree else {
            continue;
        };
        if p.ident != "nativeview_style" {
            continue;
        }
        let (s, e) = index.spanned_range(src, u);
        let stmt = &src[s..e];
        if stmt.contains("recipe") {
            return src.to_owned();
        }
        if let Some(open) = stmt.find('{') {
            let insert_at = s + open + 1;
            return apply_edits(src, vec![(insert_at, insert_at, "recipe, ".to_owned())]);
        }
    }
    insert_after_inner_docs(src, "use nativeview_style::recipe;\n")
}
