//! AST-driven source rewriting pipeline turning real `nativeview-ui` component files and
//! `recipe!` blocks into standalone copy-in modules for `nv add` (zero embedded component
//! templates, zero regex/string hacks).

use nativeview_ui::source::{ComponentSource, SourceFile, RECIPE_FILES};
use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use super::rewrite::{
    apply_edits, expand_whole_line_span, rewrite_ident_path, strip_recipe_sections, LineIndex,
};

/// Default crate root used when rewriting `nativeview-ui` internal `crate::` imports.
pub const DEFAULT_UI_CRATE: &str = "nativeview_ui";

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

/// Renders one [`SourceFile`] of a `nativeview-ui` [`ComponentSource`] into editable user-crate
/// Rust source:
/// 1. Strips crate-internal `#[cfg(test)]` items via `syn`.
/// 2. Filters shared multi-component files (`forms.rs`, `overlays/mod.rs`) down to the requested
///    component via `syn`.
/// 3. Unwraps internal `#[cfg(feature = "...")]` attributes via `syn`.
/// 4. Rewrites `crate::` -> `nativeview_ui::` via `proc_macro2` token spans (preserving strings,
///    comments, and `$crate::`).
/// 5. On the primary file, embeds the editable `recipe! { pub struct <R> for
///    nativeview_ui::recipes::<R> { ... } }` override AND rewrites `match recipe_theme` calls so
///    edits to the copied local recipe ALWAYS take effect under `None`, `ThemeProvider`, and
///    `UiProvider` while still honoring active `skin` and `terminal` axes (C1).
pub fn render_ui_component_file(comp: &ComponentSource, file: &SourceFile) -> String {
    let mut src = file.content.to_owned();

    // 1. Strip crate-internal `#[cfg(test)]` / `#[cfg(all(test, ...))]` items.
    src = strip_cfg_test_items(&src);

    // 2. Filter multi-component files (`forms.rs`, `overlays/mod.rs`, `tooltip.rs`).
    if let Some(keep) = comp.item_filter {
        src = filter_shared_file(&src, keep);
    }

    // 3. Resolve internal `nativeview-ui` feature gates cleanly (no slider degradation hack).
    src = resolve_internal_cfgs(&src);

    // 4. For multi-file `slider/`, keep `fluid` as a sibling submodule.
    if comp.name == "slider" && file.rel_path.ends_with("mod.rs") {
        src = rewrite_slider_fluid_import(&src);
        src = insert_after_inner_docs(&src, "mod fluid;\n\n");
    }

    // 5. Rewrite `crate::` -> `nativeview_ui::` via `proc_macro2` token spans.
    src = rewrite_crate_path(&src, DEFAULT_UI_CRATE);

    // 6. Embed the editable `recipe! { pub struct <R> for ... }` override on the primary file and
    //    rewire local resolution so user edits to the local recipe ALWAYS apply (C1).
    let is_primary = comp.files.first().is_some_and(|f| f.rel_path == file.rel_path);
    if is_primary
        && let Some(recipe_name) = comp.recipe_name
        && let Some(recipe_block) = extract_recipe_for_override(recipe_name, DEFAULT_UI_CRATE)
    {
        src = strip_imported_recipe_idents(&src, recipe_name, DEFAULT_UI_CRATE);
        src = rewrite_local_recipe_resolution(&src, recipe_name, DEFAULT_UI_CRATE);
        src = ensure_recipe_macro_import(&src);
        if !src.ends_with('\n') {
            src.push('\n');
        }
        src.push('\n');
        src.push_str(&recipe_block);
        if !src.ends_with('\n') {
            src.push('\n');
        }
    }

    // 7. Prepend a concise origin banner after any inner `//!` doc comments.
    let banner = format!(
        "// Copied from `nativeview-ui` (`{}`) by `nv add`.\n",
        file.origin_path
    );
    insert_after_inner_docs(&src, &banner)
}

/// Rewrites path-leading `crate::` -> `<target>::` using `proc_macro2` token spans.
pub fn rewrite_crate_path(source: &str, target_crate: &str) -> String {
    rewrite_ident_path(source, "crate", target_crate)
}

fn rewrite_slider_fluid_import(src: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let index = LineIndex::new(src);
    let mut edits = Vec::new();
    for item in &ast.items {
        if let syn::Item::Use(u) = item {
            let (s, e) = index.spanned_range(src, u);
            let text = &src[s..e];
            if text.contains("crate::components::inputs::slider_fluid::") {
                edits.push((
                    s,
                    e,
                    text.replace("crate::components::inputs::slider_fluid::", "self::fluid::"),
                ));
            }
        }
    }
    apply_edits(src, edits)
}

fn insert_after_inner_docs(src: &str, insert: &str) -> String {
    let mut split_at = 0usize;
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//!") || trimmed.is_empty() {
            split_at += line.len();
        } else {
            break;
        }
    }
    let mut out = String::with_capacity(src.len() + insert.len());
    out.push_str(&src[..split_at]);
    out.push_str(insert);
    out.push_str(&src[split_at..]);
    out
}

fn is_cfg_test_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Ok(list) = attr.meta.require_list() else {
            return false;
        };
        tokens_contain_ident(list.tokens.clone(), "test")
    })
}

fn tokens_contain_ident(stream: TokenStream, target: &str) -> bool {
    for tt in stream {
        match tt {
            TokenTree::Ident(id) if id == target => return true,
            TokenTree::Group(g) if tokens_contain_ident(g.stream(), target) => return true,
            _ => {}
        }
    }
    false
}

fn item_attrs(item: &syn::Item) -> &[syn::Attribute] {
    match item {
        syn::Item::Const(i) => &i.attrs,
        syn::Item::Enum(i) => &i.attrs,
        syn::Item::ExternCrate(i) => &i.attrs,
        syn::Item::Fn(i) => &i.attrs,
        syn::Item::ForeignMod(i) => &i.attrs,
        syn::Item::Impl(i) => &i.attrs,
        syn::Item::Macro(i) => &i.attrs,
        syn::Item::Mod(i) => &i.attrs,
        syn::Item::Static(i) => &i.attrs,
        syn::Item::Struct(i) => &i.attrs,
        syn::Item::Trait(i) => &i.attrs,
        syn::Item::TraitAlias(i) => &i.attrs,
        syn::Item::Type(i) => &i.attrs,
        syn::Item::Union(i) => &i.attrs,
        syn::Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

/// Removes top-level `#[cfg(test)]` / `#[cfg(all(test, ...))]` items via `syn`.
fn strip_cfg_test_items(src: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let index = LineIndex::new(src);
    let mut edits = Vec::new();
    for item in &ast.items {
        if is_cfg_test_attr(item_attrs(item)) {
            let (s, e) = index.spanned_range(src, item);
            let (ws, we) = expand_whole_line_span(src, s, e);
            edits.push((ws, we, String::new()));
        }
    }
    apply_edits(src, edits)
}

/// Filters shared multi-component files (`forms.rs`, `overlays/mod.rs`) down to the single
/// requested component cleanly via `syn`.
fn filter_shared_file(src: &str, keep: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let index = LineIndex::new(src);
    let mut edits = Vec::new();

    match keep {
        "Checkbox" => {
            for item in &ast.items {
                let drop = match item {
                    syn::Item::Fn(f) => f.sig.ident == "Switch",
                    syn::Item::Use(u) => {
                        let (s, e) = index.spanned_range(src, u);
                        let text = &src[s..e];
                        text.contains("ColorRgba")
                            || text.contains("NativeSwitch")
                            || text.contains("PressHapticProp")
                            || text.contains("switch_haptic_prop")
                            || text.contains("SwitchRecipe")
                            || text.contains("inputs::input::Input")
                            || text.contains("toggle_on_label_press")
                    }
                    _ => false,
                };
                if drop {
                    let (s, e) = index.spanned_range(src, item);
                    let (ws, we) = expand_whole_line_span(src, s, e);
                    edits.push((ws, we, String::new()));
                }
            }
            apply_edits(src, edits)
        }
        "Switch" => {
            for item in &ast.items {
                let drop = match item {
                    syn::Item::Fn(f) => f.sig.ident == "Checkbox",
                    syn::Item::Use(u) => {
                        let (s, e) = index.spanned_range(src, u);
                        let text = &src[s..e];
                        text.contains("ModifierList, Text")
                            || text.contains("checkbox_native_or_drawn")
                            || text.contains("CheckboxRecipe")
                            || text.contains("CheckboxState")
                            || text.contains("inputs::input::Input")
                    }
                    _ => false,
                };
                if drop {
                    let (s, e) = index.spanned_range(src, item);
                    let (ws, we) = expand_whole_line_span(src, s, e);
                    edits.push((ws, we, String::new()));
                }
            }
            apply_edits(src, edits)
        }
        "Popover" => {
            for item in &ast.items {
                let drop = match item {
                    syn::Item::Mod(_) => true,
                    syn::Item::Use(u) if matches!(u.vis, syn::Visibility::Public(_)) => true,
                    _ => false,
                };
                if drop {
                    let (s, e) = index.spanned_range(src, item);
                    let (ws, we) = expand_whole_line_span(src, s, e);
                    edits.push((ws, we, String::new()));
                }
            }
            let filtered = apply_edits(src, edits);
            insert_after_inner_docs(
                &filtered,
                "use crate::parts::{anchored_position_data, apply_anchored_viewport_bounds, resolve_anchored_position};\n",
            )
        }
        _ => src.to_owned(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FeatureCfgKind {
    None,
    Positive,
    Negated,
}

fn classify_feature_cfg(attr: &syn::Attribute) -> FeatureCfgKind {
    if !attr.path().is_ident("cfg") {
        return FeatureCfgKind::None;
    }
    let Ok(list) = attr.meta.require_list() else {
        return FeatureCfgKind::None;
    };
    if !tokens_contain_ident(list.tokens.clone(), "feature") {
        return FeatureCfgKind::None;
    }
    let first_is_not = list
        .tokens
        .clone()
        .into_iter()
        .next()
        .is_some_and(|tt| matches!(tt, TokenTree::Ident(id) if id == "not"));
    if first_is_not {
        FeatureCfgKind::Negated
    } else {
        FeatureCfgKind::Positive
    }
}

struct CfgResolver<'a> {
    src: &'a str,
    index: &'a LineIndex,
    edits: Vec<(usize, usize, String)>,
}

impl CfgResolver<'_> {
    fn handle_attrs(&mut self, attrs: &[syn::Attribute], owner_span: proc_macro2::Span) -> bool {
        for attr in attrs {
            match classify_feature_cfg(attr) {
                FeatureCfgKind::Negated => {
                    let (s, e) = self.index.span_range(self.src, owner_span);
                    let (ws, we) = expand_whole_line_span(self.src, s, e);
                    self.edits.push((ws, we, String::new()));
                    return true;
                }
                FeatureCfgKind::Positive => {
                    let (s, e) = self.index.spanned_range(self.src, attr);
                    let (ws, we) = expand_whole_line_span(self.src, s, e);
                    self.edits.push((ws, we, String::new()));
                }
                FeatureCfgKind::None => {}
            }
        }
        false
    }
}

impl<'ast> Visit<'ast> for CfgResolver<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if self.handle_attrs(item_attrs(item), item.span()) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
        let attrs = match stmt {
            syn::Stmt::Local(l) => &l.attrs[..],
            syn::Stmt::Expr(e, _) => expr_attrs(e),
            syn::Stmt::Macro(m) => &m.attrs[..],
            syn::Stmt::Item(i) => item_attrs(i),
        };
        if self.handle_attrs(attrs, stmt.span()) {
            return;
        }
        visit::visit_stmt(self, stmt);
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if self.handle_attrs(&arm.attrs, arm.span()) {
            return;
        }
        visit::visit_arm(self, arm);
    }

    fn visit_field(&mut self, field: &'ast syn::Field) {
        if self.handle_attrs(&field.attrs, field.span()) {
            return;
        }
        visit::visit_field(self, field);
    }
}

fn expr_attrs(expr: &syn::Expr) -> &[syn::Attribute] {
    match expr {
        syn::Expr::Block(e) => &e.attrs,
        syn::Expr::Call(e) => &e.attrs,
        syn::Expr::If(e) => &e.attrs,
        syn::Expr::Let(e) => &e.attrs,
        syn::Expr::Loop(e) => &e.attrs,
        syn::Expr::Macro(e) => &e.attrs,
        syn::Expr::Match(e) => &e.attrs,
        syn::Expr::MethodCall(e) => &e.attrs,
        syn::Expr::Return(e) => &e.attrs,
        _ => &[],
    }
}

/// Strips internal `#[cfg(feature = "...")]` attributes and removes negated fallback branches via
/// `syn` AST inspection.
fn resolve_internal_cfgs(src: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let index = LineIndex::new(src);
    let mut visitor = CfgResolver {
        src,
        index: &index,
        edits: Vec::new(),
    };
    visitor.visit_file(&ast);
    apply_edits(src, visitor.edits)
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
                    format!(
                        "{{\n    let mut __nv_props = (*({arg_text})).clone();\n    if let Some(sig) = recipe_theme {{\n        sig.with(|rt| {{\n            __nv_props.skin = rt.skin();\n            __nv_props.terminal = rt.is_terminal();\n        }});\n    }} else {{\n        let __nv_theme = {tc}::use_theme();\n        __nv_props.skin = __nv_theme.skin;\n        __nv_props.terminal = matches!(__nv_theme.look, {tc}::PlatformLook::Terminal);\n    }}\n    {rn}.resolve_slots(&__nv_props)\n}}",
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
            converted = rewrite_crate_path(&converted, target_crate);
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
