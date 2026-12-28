//! Per-scope AST- and token-span import rewriting for app files when a `nativeview-ui`
//! component (or opened closed library enum) is copied into the app's local UI module.

mod tokens;
pub(super) mod uses;

use std::collections::BTreeSet;

use nativeview_edit::Patch;
use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use crate::add::rewrite::LineIndex;

use self::tokens::collect_qualified_symbol_rewrites;
pub(super) use self::tokens::{is_colons, token_ident_occurs};
pub(super) use self::uses::{
    collect_explicit_imported_names, collect_local_defined_item_name, collect_ui_aliases,
    edits_to_patch, items_have_glob_prefix,
};
use self::uses::{format_local_use_stmt, rewrite_single_use_item};

/// Collects direct child lexical scopes (`Block`, inline `ItemMod`, `ItemFn`) nested inside an
/// expression, statement, or item without descending past them, together with their byte spans so
/// parent token scans never double-edit child scopes.
pub(super) struct DirectChildScopes<'ast, 's> {
    pub(super) blocks: Vec<&'ast syn::Block>,
    pub(super) mods: Vec<&'ast [syn::Item]>,
    pub(super) fns: Vec<&'ast syn::ItemFn>,
    pub(super) spans: Vec<(usize, usize)>,
    src: &'s str,
    index: &'s LineIndex,
}

impl<'s> DirectChildScopes<'_, 's> {
    pub(super) fn new(src: &'s str, index: &'s LineIndex) -> Self {
        Self {
            blocks: Vec::new(),
            mods: Vec::new(),
            fns: Vec::new(),
            spans: Vec::new(),
            src,
            index,
        }
    }
}

impl<'ast> Visit<'ast> for DirectChildScopes<'ast, '_> {
    fn visit_block(&mut self, b: &'ast syn::Block) {
        self.spans.push(self.index.spanned_range(self.src, b));
        self.blocks.push(b);
    }

    fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
        if let Some((_, items)) = &m.content {
            self.spans.push(self.index.spanned_range(self.src, m));
            self.mods.push(items.as_slice());
        }
    }

    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        self.spans.push(self.index.spanned_range(self.src, f));
        self.fns.push(f);
    }

    fn visit_item_use(&mut self, _u: &'ast syn::ItemUse) {}
}

/// Returns `true` when `src` genuinely imports or references `symbol` from `nativeview_ui` /
/// `nativeview::ui` (a glob import like `use nativeview::prelude::*;` counts ONLY when `symbol`
/// actually occurs in that scope's non-`use` code, solving H3).
pub(super) fn file_uses_ui_symbol(src: &str, symbol: &str) -> bool {
    !rewrite_app_file_for_copied_symbols(src, &[symbol], "__nv_probe")
        .1
        .is_empty()
}

struct ScopeCtx<'a> {
    src: &'a str,
    index: &'a LineIndex,
    exported_syms: &'a [&'a str],
    local_mod_path: &'a str,
    displaced_root_alias: Option<&'a str>,
    edits: Vec<(usize, usize, String)>,
}

/// Rewrites `use` / `pub use` statements and qualified `nativeview_ui::<Sym>` /
/// `nativeview::ui::<Sym>` / `<alias>::<Sym>` paths **per lexical scope** (file root, inline
/// `mod {}` blocks, function bodies, closures, `if`/`match`/`loop`, `impl`, and `trait` defaults).
pub(super) fn rewrite_app_file_for_copied_symbols(
    src: &str,
    exported_syms: &[&str],
    local_mod_path: &str,
) -> (String, Patch) {
    rewrite_app_file_for_copied_symbols_with_root_alias(src, exported_syms, local_mod_path, None)
}

/// Like [`rewrite_app_file_for_copied_symbols`], also recognizing `crate::<da>` and
/// `super::...::<da>` paths when a crate-root `use ... as ui;` was displaced to `<da>` (B2.3).
pub(super) fn rewrite_app_file_for_copied_symbols_with_root_alias(
    src: &str,
    exported_syms: &[&str],
    local_mod_path: &str,
    displaced_root_alias: Option<&str>,
) -> (String, Patch) {
    let Ok(ast) = syn::parse_file(src) else {
        return (src.to_owned(), Patch::default());
    };
    let index = LineIndex::new(src);
    let mut ctx = ScopeCtx {
        src,
        index: &index,
        exported_syms,
        local_mod_path,
        displaced_root_alias,
        edits: Vec::new(),
    };
    ctx.rewrite_items_scope(&ast.items, &[]);
    if ctx.edits.is_empty() {
        return (src.to_owned(), Patch::default());
    }
    edits_to_patch(src, ctx.edits)
}

use self::uses::items_shadow_ident as scope_shadows_sym;

fn child_mod_uses_sym_via_super_glob(
    src: &str,
    index: &LineIndex,
    items: &[syn::Item],
    sym: &str,
) -> bool {
    if !items_have_glob_prefix(items, "super") || scope_shadows_sym(items, sym) {
        return false;
    }
    for item in items {
        match item {
            syn::Item::Use(_) => {}
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content
                    && child_mod_uses_sym_via_super_glob(src, index, inner, sym)
                {
                    return true;
                }
            }
            other => {
                let (s, e) = index.spanned_range(src, other);
                if token_ident_occurs(&src[s..e], sym) {
                    return true;
                }
            }
        }
    }
    false
}

impl ScopeCtx<'_> {
    fn rewrite_scope_uses(
        &mut self,
        uses: &[&syn::ItemUse],
        local_defs: &BTreeSet<String>,
        body_spans: &[(usize, usize)],
        child_mods: &[&[syn::Item]],
        inherited_aliases: &[String],
    ) -> Vec<String> {
        let mut aliases = inherited_aliases.to_vec();
        let mut blocked = local_defs.clone();
        for u in uses {
            collect_ui_aliases(&u.tree, self.displaced_root_alias, &mut aliases);
            collect_explicit_imported_names(&u.tree, &mut blocked);
        }
        let mut glob_insert: Option<(usize, String, String)> = None;
        for u in uses {
            rewrite_single_use_item(
                self.src,
                self.index,
                u,
                self.exported_syms,
                &aliases,
                self.displaced_root_alias,
                self.local_mod_path,
                &mut glob_insert,
                &mut self.edits,
            );
        }
        if let Some((pos, indent, vis_prefix)) = glob_insert {
            let needed: Vec<String> = self
                .exported_syms
                .iter()
                .filter(|&&sym| {
                    !blocked.contains(sym)
                        && (body_spans
                            .iter()
                            .any(|&(s, e)| token_ident_occurs(&self.src[s..e], sym))
                            || child_mods.iter().any(|inner| {
                                child_mod_uses_sym_via_super_glob(self.src, self.index, inner, sym)
                            }))
                })
                .map(|&s| s.to_owned())
                .collect();
            if !needed.is_empty() {
                let stmt = format_local_use_stmt(&vis_prefix, self.local_mod_path, &needed);
                let nl = if pos > 0 && !self.src[..pos].ends_with('\n') {
                    "\n"
                } else {
                    ""
                };
                self.edits.push((pos, pos, format!("{nl}{indent}{stmt}\n")));
            }
        }
        aliases
    }

    fn rewrite_qualified_excluding(
        &mut self,
        span: Span,
        aliases: &[String],
        excluded: &[(usize, usize)],
    ) {
        let (base, end) = self.index.span_range(self.src, span);
        if base >= end || end > self.src.len() {
            return;
        }
        let slice = &self.src[base..end];
        let Ok(stream) = slice.parse::<proc_macro2::TokenStream>() else {
            return;
        };
        let slice_idx = LineIndex::new(slice);
        collect_qualified_symbol_rewrites(
            slice,
            base,
            &slice_idx,
            stream,
            self.exported_syms,
            aliases,
            self.displaced_root_alias,
            self.local_mod_path,
            excluded,
            &mut self.edits,
        );
    }

    fn recurse_child_scopes(&mut self, finder: DirectChildScopes<'_, '_>, aliases: &[String]) {
        for b in finder.blocks {
            self.rewrite_block_scope(b, aliases);
        }
        for inner in finder.mods {
            let child_aliases = if items_have_glob_prefix(inner, "super") {
                aliases
            } else {
                &[]
            };
            self.rewrite_items_scope(inner, child_aliases);
        }
        for f in finder.fns {
            self.rewrite_fn_item(f, aliases);
        }
    }

    fn rewrite_fn_item(&mut self, f: &syn::ItemFn, aliases: &[String]) {
        self.rewrite_qualified_excluding(f.sig.span(), aliases, &[]);
        self.rewrite_block_scope(&f.block, aliases);
    }

    fn rewrite_items_scope(&mut self, items: &[syn::Item], inherited_aliases: &[String]) {
        let mut uses = Vec::new();
        let mut local_defs = BTreeSet::new();
        let mut body_spans = Vec::new();
        let mut child_mods = Vec::new();
        for item in items {
            collect_local_defined_item_name(item, &mut local_defs);
            match item {
                syn::Item::Use(u) => uses.push(u),
                syn::Item::Mod(m) => {
                    if let Some((_, inner)) = &m.content {
                        child_mods.push(inner.as_slice());
                    }
                }
                other => body_spans.push(self.index.spanned_range(self.src, other)),
            }
        }
        let aliases = self.rewrite_scope_uses(
            &uses,
            &local_defs,
            &body_spans,
            &child_mods,
            inherited_aliases,
        );

        for item in items {
            match item {
                syn::Item::Use(_) => {}
                syn::Item::Mod(m) => {
                    if let Some((_, inner)) = &m.content {
                        let child_aliases = if items_have_glob_prefix(inner, "super") {
                            &aliases[..]
                        } else {
                            &[]
                        };
                        self.rewrite_items_scope(inner, child_aliases);
                    }
                }
                syn::Item::Fn(f) => self.rewrite_fn_item(f, &aliases),
                other => {
                    let mut finder = DirectChildScopes::new(self.src, self.index);
                    visit::visit_item(&mut finder, other);
                    self.rewrite_qualified_excluding(other.span(), &aliases, &finder.spans);
                    self.recurse_child_scopes(finder, &aliases);
                }
            }
        }
    }

    fn rewrite_block_scope(&mut self, block: &syn::Block, inherited_aliases: &[String]) {
        let mut uses = Vec::new();
        let mut local_defs = BTreeSet::new();
        let mut body_spans = Vec::new();
        let mut child_mods = Vec::new();
        for stmt in &block.stmts {
            match stmt {
                syn::Stmt::Item(item) => {
                    collect_local_defined_item_name(item, &mut local_defs);
                    match item {
                        syn::Item::Use(u) => uses.push(u),
                        syn::Item::Mod(m) => {
                            if let Some((_, inner)) = &m.content {
                                child_mods.push(inner.as_slice());
                            }
                        }
                        other => body_spans.push(self.index.spanned_range(self.src, other)),
                    }
                }
                other => body_spans.push(self.index.spanned_range(self.src, other)),
            }
        }
        let aliases = self.rewrite_scope_uses(
            &uses,
            &local_defs,
            &body_spans,
            &child_mods,
            inherited_aliases,
        );

        for stmt in &block.stmts {
            match stmt {
                syn::Stmt::Item(syn::Item::Use(_)) => {}
                syn::Stmt::Item(syn::Item::Mod(m)) => {
                    if let Some((_, inner)) = &m.content {
                        let child_aliases = if items_have_glob_prefix(inner, "super") {
                            &aliases[..]
                        } else {
                            &[]
                        };
                        self.rewrite_items_scope(inner, child_aliases);
                    }
                }
                syn::Stmt::Item(syn::Item::Fn(f)) => self.rewrite_fn_item(f, &aliases),
                other => {
                    let mut finder = DirectChildScopes::new(self.src, self.index);
                    visit::visit_stmt(&mut finder, other);
                    self.rewrite_qualified_excluding(other.span(), &aliases, &finder.spans);
                    self.recurse_child_scopes(finder, &aliases);
                }
            }
        }
    }
}
