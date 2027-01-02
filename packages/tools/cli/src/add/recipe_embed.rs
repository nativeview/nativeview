//! Local `recipe! { pub struct <R> for ... }` embedding and resolution rewiring for `nv add` (C1).

use nativeview_ui::source::RECIPE_FILES;
use proc_macro2::{TokenStream, TokenTree};
use syn::visit::{self, Visit};

use super::rewrite::{
    apply_edits, expand_whole_line_span, insert_after_inner_docs, rewrite_ident_path,
    strip_recipe_sections, LineIndex,
};
use super::transform::rewrite_subcrates_for_ui_crate;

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
    if !src.contains(recipe_name) {
        return src.to_owned();
    }
    let Some(recipe_block) = extract_recipe_for_override(recipe_name, target_crate) else {
        return src.to_owned();
    };
    let mut out = strip_imported_recipe_idents(src, recipe_name, target_crate);
    out = rewrite_local_recipe_resolution(&out, recipe_name, target_crate);
    out = ensure_recipe_macro_import(&out, target_crate);
    out = ensure_slot_recipe_trait(&out, target_crate);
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

/// Lets a further file of a copied component resolve the recipe that [`embed_local_recipe`] put into
/// its primary file (`mod.rs`), so that an edit there reaches every part of the component.
pub(super) fn use_primary_recipe(src: &str, recipe_name: &str, target_crate: &str) -> String {
    let rewired = rewrite_local_recipe_resolution(src, recipe_name, target_crate);
    if rewired == src {
        return rewired;
    }
    let props_name = format!("{recipe_name}Props");
    let out = strip_imported_recipe_idents(&rewired, recipe_name, target_crate);
    let out = strip_private_imports(&out, target_crate, "parts", &[&shared_resolver(recipe_name)]);
    let import = if out.contains(&props_name) {
        format!("use super::{{{recipe_name}, {props_name}}};\n")
    } else {
        format!("use super::{recipe_name};\n")
    };
    insert_after_inner_docs(&ensure_slot_recipe_trait(&out, target_crate), &import)
}

/// Brings the trait of `<Recipe>.resolve_slots(..)` into scope where a file did not need it before, because a shared function
/// resolved the recipe.
fn ensure_slot_recipe_trait(src: &str, target_crate: &str) -> String {
    if !src.contains(".resolve_slots(") || src.contains("SlotRecipe") {
        return src.to_owned();
    }
    insert_after_inner_docs(src, &format!("use {}::SlotRecipe as _;\n", style_crate(target_crate)))
}

/// Where an app finds `nativeview-style`.
fn style_crate(target_crate: &str) -> &'static str {
    if target_crate == "nativeview::ui" { "nativeview::style" } else { "nativeview_style" }
}

/// The name of the shared function that resolves `recipe_name` (`TabsRecipe` -> `resolve_tabs_slots`).
fn shared_resolver(recipe_name: &str) -> String {
    let mut name = "resolve_".to_owned();
    for (i, ch) in recipe_name.trim_end_matches("Recipe").char_indices() {
        if ch.is_ascii_uppercase() && i > 0 {
            name.push('_');
        }
        name.push(ch.to_ascii_lowercase());
    }
    name.push_str("_slots");
    name
}

/// Rewrites every `match recipe_theme { Some(sig) => ..., None => <recipe_name>.resolve_slots(arg) }`
/// and every `resolve_<name>_slots(recipe_theme, arg)` in a copied component so edits to its local `recipe!` ALWAYS take effect under `None`, static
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
        resolver: String,
        edits: Vec<(usize, usize, String)>,
    }

    impl MatchRewriter<'_> {
        /// Resolves the local recipe for `arg_expr`.
        fn resolution(&self, arg_expr: &syn::Expr) -> String {
            let (as_, ae) = self.index.spanned_range(self.src, arg_expr);
            let arg_text = self.src[as_..ae].trim();
            if self.is_tuned {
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
            }
        }
    }

    impl<'ast> Visit<'ast> for MatchRewriter<'_> {
        fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
            if let syn::Expr::Path(func) = node.func.as_ref()
                && func.path.segments.last().is_some_and(|seg| seg.ident == self.resolver)
                && node.args.len() == 2
                && matches!(&node.args[0], syn::Expr::Path(theme) if theme.path.is_ident("recipe_theme"))
            {
                let replacement = self.resolution(&node.args[1]);
                let (s, e) = self.index.spanned_range(self.src, node);
                self.edits.push((s, e, replacement));
                return;
            }
            visit::visit_expr_call(self, node);
        }

        fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
            if let syn::Expr::Path(ep) = node.expr.as_ref()
                && ep.path.is_ident("recipe_theme")
                && node.arms.len() == 2
                && let Some(arg_expr) = extract_none_resolve_arg(&node.arms[1], self.recipe_name)
            {
                let replacement = self.resolution(arg_expr);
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
        resolver: shared_resolver(recipe_name),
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

/// Extracts the complete standalone `recipe! { pub struct <recipe_name> { ... } }` from
/// `nativeview_ui::source` (retaining `slots:` and `default_variants:`) with `crate::` rewritten
/// to `<target_crate>::`. Used when opening a closed library enum on a copied component.
pub fn extract_standalone_recipe(recipe_name: &str, target_crate: &str) -> Option<String> {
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
            let rewritten = rewrite_ident_path(raw_block, "crate", target_crate);
            return Some(rewrite_subcrates_for_ui_crate(&rewritten, target_crate));
        }
    }
    None
}

/// Renders a standalone Level-2 recipe override module (`src/ui/recipes/<slot>.rs`) using
/// `recipe! { pub struct <recipe_name> for <target_crate>::recipes::<recipe_name> { ... } }`.
pub fn render_standalone_recipe_file(recipe_name: &str, target_crate: &str) -> Option<String> {
    let block = extract_recipe_for_override(recipe_name, target_crate)?;
    let style_crate = if target_crate == "nativeview::ui" {
        "nativeview::style"
    } else {
        "nativeview_style"
    };
    Some(format!(
        "//! Local `{recipe_name}` override copied from `nativeview-ui`.\n\nuse {style_crate}::recipe;\n\n{block}\n"
    ))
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
            converted = rewrite_subcrates_for_ui_crate(&converted, target_crate);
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

fn module_subtree<'a>(tree: &'a syn::UseTree, target_crate: &str, module: &str) -> Option<&'a syn::UseTree> {
    let mut cur = tree;
    for seg in target_crate.split("::") {
        let syn::UseTree::Path(p) = cur else {
            return None;
        };
        if p.ident != seg {
            return None;
        }
        cur = p.tree.as_ref();
    }
    let syn::UseTree::Path(rec) = cur else {
        return None;
    };
    (rec.ident == module).then_some(rec.tree.as_ref())
}

/// Removes `<RecipeName>` and `<RecipeName>Props` from `use <target_crate>::recipes::{ ... };`
/// because the embedded `recipe! { pub struct <RecipeName> for ... }` defines them locally.
fn strip_imported_recipe_idents(src: &str, recipe_name: &str, target_crate: &str) -> String {
    strip_private_imports(src, target_crate, "recipes", &[recipe_name, &format!("{recipe_name}Props")])
}

/// Removes `names` from every private `use <target_crate>::<module>::{ ... };`.
fn strip_private_imports(src: &str, target_crate: &str, module: &str, names: &[&str]) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let index = LineIndex::new(src);
    let mut edits = Vec::new();

    for item in &ast.items {
        let syn::Item::Use(u) = item else {
            continue;
        };
        if !matches!(u.vis, syn::Visibility::Inherited) {
            continue;
        }
        let Some(tree) = module_subtree(&u.tree, target_crate, module) else {
            continue;
        };
        let mut kept: Vec<String> = Vec::new();
        let mut removed_any = false;
        collect_kept_imports(tree, names, &mut kept, &mut removed_any);
        if !removed_any {
            continue;
        }
        let (s, e) = index.spanned_range(src, u);
        let (ws, we) = expand_whole_line_span(src, s, e);
        let replacement = match kept.as_slice() {
            [] => String::new(),
            [one] => format!("use {target_crate}::{module}::{one};\n"),
            many => format!("use {target_crate}::{module}::{{{}}};\n", many.join(", ")),
        };
        edits.push((ws, we, replacement));
    }

    apply_edits(src, edits)
}

fn collect_kept_imports(tree: &syn::UseTree, names: &[&str], kept: &mut Vec<String>, removed_any: &mut bool) {
    let mut keep = |ident: &syn::Ident, text: String| {
        if names.iter().any(|name| ident == name) {
            *removed_any = true;
        } else {
            kept.push(text);
        }
    };
    match tree {
        syn::UseTree::Name(n) => keep(&n.ident, n.ident.to_string()),
        syn::UseTree::Rename(r) => keep(&r.ident, format!("{} as {}", r.ident, r.rename)),
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_kept_imports(item, names, kept, removed_any);
            }
        }
        _ => {}
    }
}

fn ensure_recipe_macro_import(src: &str, target_crate: &str) -> String {
    let fallback = format!("use {}::recipe;\n", style_crate(target_crate));
    let Ok(ast) = syn::parse_file(src) else {
        return insert_after_inner_docs(src, &fallback);
    };
    let index = LineIndex::new(src);
    for item in &ast.items {
        let syn::Item::Use(u) = item else {
            continue;
        };
        let matches_style = match &u.tree {
            syn::UseTree::Path(p) if p.ident == "nativeview_style" => true,
            syn::UseTree::Path(p) if p.ident == "nativeview" => matches!(
                p.tree.as_ref(),
                syn::UseTree::Path(p2) if p2.ident == "style"
            ),
            _ => false,
        };
        if !matches_style {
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
    insert_after_inner_docs(src, &fallback)
}

#[cfg(test)]
mod tests {
    use nativeview_ui::source::COMPONENT_SOURCES;

    use crate::add::transform::render_ui_component_file;

    #[test]
    fn every_file_of_copied_tabs_resolves_the_recipe_next_to_it() {
        let tabs = COMPONENT_SOURCES.iter().find(|comp| comp.name == "tabs").expect("tabs");
        let primary = tabs.files[0].rel_path;
        for file in tabs.files {
            let copied = render_ui_component_file(tabs, file);
            assert!(!copied.contains("resolve_tabs_slots("), "{}:\n{copied}", file.rel_path);
            assert_eq!(
                copied.contains(".resolve_slots("),
                copied.contains("SlotRecipe as _;"),
                "the trait in {}:\n{copied}",
                file.rel_path
            );
            if file.rel_path == primary || !file.content.contains("resolve_tabs_slots(") {
                continue;
            }
            assert!(copied.contains("use super::{TabsRecipe, TabsRecipeProps};"), "{}:\n{copied}", file.rel_path);
            assert!(!copied.contains("resolve_tabs_slots"), "unused import in {}", file.rel_path);
        }
    }

    #[test]
    fn the_shared_resolver_is_named_after_the_recipe() {
        assert_eq!(super::shared_resolver("TabsRecipe"), "resolve_tabs_slots");
        assert_eq!(super::shared_resolver("DropdownMenuRecipe"), "resolve_dropdown_menu_slots");
    }
}
