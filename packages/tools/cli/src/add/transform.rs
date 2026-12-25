//! AST-driven source rewriting pipeline turning real `nativeview-ui` component files and
//! `recipe!` blocks into standalone copy-in modules for `nv add` (zero embedded component
//! templates, zero regex/string hacks).

use nativeview_ui::source::{ComponentSource, SourceFile};
use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use super::recipe_embed::embed_local_recipe;
use super::rewrite::{
    apply_edits, expand_whole_line_span, insert_after_inner_docs, rewrite_ident_path, LineIndex,
};

/// Default crate root used when rewriting `nativeview-ui` internal `crate::` imports.
pub const DEFAULT_UI_CRATE: &str = "nativeview_ui";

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
    if is_primary && let Some(recipe_name) = comp.recipe_name {
        src = embed_local_recipe(&src, recipe_name, DEFAULT_UI_CRATE);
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

/// Removes top-level `#[cfg(test)]` / `#[cfg(all(test, ...))]` items via `syn`.
fn strip_cfg_test_items(src: &str) -> String {
    let Ok(ast) = syn::parse_file(src) else {
        return src.to_owned();
    };
    let index = LineIndex::new(src);
    let mut edits = Vec::new();
    for item in &ast.items {
        let is_test = match item {
            syn::Item::Mod(i) => is_cfg_test_attr(&i.attrs),
            syn::Item::Fn(i) => is_cfg_test_attr(&i.attrs),
            syn::Item::Use(i) => is_cfg_test_attr(&i.attrs),
            syn::Item::Struct(i) => is_cfg_test_attr(&i.attrs),
            syn::Item::Enum(i) => is_cfg_test_attr(&i.attrs),
            syn::Item::Const(i) => is_cfg_test_attr(&i.attrs),
            syn::Item::Static(i) => is_cfg_test_attr(&i.attrs),
            syn::Item::Impl(i) => is_cfg_test_attr(&i.attrs),
            syn::Item::Macro(i) => is_cfg_test_attr(&i.attrs),
            _ => false,
        };
        if is_test {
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

macro_rules! visit_cfg_items {
    ($($method:ident($ty:ty)),* $(,)?) => {
        $(
            fn $method(&mut self, node: &'ast $ty) {
                if self.handle_attrs(&node.attrs, node.span()) {
                    return;
                }
                visit::$method(self, node);
            }
        )*
    };
}

impl<'ast> Visit<'ast> for CfgResolver<'_> {
    visit_cfg_items!(
        visit_item_const(syn::ItemConst),
        visit_item_enum(syn::ItemEnum),
        visit_item_extern_crate(syn::ItemExternCrate),
        visit_item_fn(syn::ItemFn),
        visit_item_foreign_mod(syn::ItemForeignMod),
        visit_item_impl(syn::ItemImpl),
        visit_item_macro(syn::ItemMacro),
        visit_item_mod(syn::ItemMod),
        visit_item_static(syn::ItemStatic),
        visit_item_struct(syn::ItemStruct),
        visit_item_trait(syn::ItemTrait),
        visit_item_trait_alias(syn::ItemTraitAlias),
        visit_item_type(syn::ItemType),
        visit_item_union(syn::ItemUnion),
        visit_item_use(syn::ItemUse),
    );

    fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
        let attrs = match stmt {
            syn::Stmt::Local(l) => &l.attrs[..],
            syn::Stmt::Expr(e, _) => expr_attrs(e),
            syn::Stmt::Macro(m) => &m.attrs[..],
            syn::Stmt::Item(_) => {
                visit::visit_stmt(self, stmt);
                return;
            }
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
