//! Crate-root `use ... as ui;` / `use nativeview::ui;` / `use nativeview::ui::{self, ...};`
//! collision resolution when inserting `pub mod ui;` into `src/lib.rs` or `src/main.rs` (H5, M1,
//! B2.1, B2.2, B2.3).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_edit::{Patch, Project};
use proc_macro2::{Span, TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit;

use crate::add::rewrite::{is_preceded_by_path_sep, LineIndex};

use super::import_rewrite::{
    collect_explicit_imported_names, collect_local_defined_item_name, collect_ui_aliases,
    edits_to_patch, is_colons, items_have_glob_prefix, token_ident_occurs, DirectChildScopes,
};
use super::is_app_rust_file;

/// Result of resolving a crate-root `use` collision with `pub mod <root_seg>;`.
pub(super) struct RootAliasResolution {
    /// Byte-span edits to apply in `lib.rs` / `main.rs` alongside `pub mod <root_seg>;`.
    pub(super) entry_edits: Vec<(usize, usize, String)>,
    /// Fresh alias name (e.g. `__nv_ui_lib`) when a private library UI binding was displaced.
    pub(super) renamed_to: Option<String>,
}

enum RootUseClash {
    UiRename(Span),
    UmbrellaUiName(Span),
    UmbrellaUiSelf(Span),
    Other(Span),
}

fn find_bare_self_span(tree: &syn::UseTree) -> Option<Span> {
    match tree {
        syn::UseTree::Name(n) if n.ident == "self" => Some(n.ident.span()),
        syn::UseTree::Group(g) => g.items.iter().find_map(find_bare_self_span),
        _ => None,
    }
}

fn find_under_ui_self_clash(tree: &syn::UseTree, root_seg: &str) -> Option<RootUseClash> {
    match tree {
        syn::UseTree::Name(n) if n.ident == "self" && root_seg == "ui" => {
            Some(RootUseClash::UmbrellaUiSelf(n.ident.span()))
        }
        syn::UseTree::Rename(r) if r.ident == "self" && r.rename == root_seg => {
            Some(RootUseClash::UiRename(r.rename.span()))
        }
        syn::UseTree::Group(g) => g
            .items
            .iter()
            .find_map(|i| find_under_ui_self_clash(i, root_seg)),
        other => find_root_use_clash(other, root_seg),
    }
}

fn find_under_nativeview_clash(tree: &syn::UseTree, root_seg: &str) -> Option<RootUseClash> {
    match tree {
        syn::UseTree::Name(n) if n.ident == "ui" && root_seg == "ui" => {
            Some(RootUseClash::UmbrellaUiName(n.ident.span()))
        }
        syn::UseTree::Rename(r) if r.ident == "ui" && r.rename == root_seg => {
            Some(RootUseClash::UiRename(r.rename.span()))
        }
        syn::UseTree::Path(p) if p.ident == "ui" => find_under_ui_self_clash(&p.tree, root_seg),
        syn::UseTree::Group(g) => g
            .items
            .iter()
            .find_map(|i| find_under_nativeview_clash(i, root_seg)),
        other => find_root_use_clash(other, root_seg),
    }
}

fn find_under_nv_ui_self_clash(tree: &syn::UseTree, root_seg: &str) -> Option<RootUseClash> {
    match tree {
        syn::UseTree::Rename(r) if r.ident == "self" && r.rename == root_seg => {
            Some(RootUseClash::UiRename(r.rename.span()))
        }
        syn::UseTree::Group(g) => g
            .items
            .iter()
            .find_map(|i| find_under_nv_ui_self_clash(i, root_seg)),
        other => find_root_use_clash(other, root_seg),
    }
}

fn find_root_use_clash(tree: &syn::UseTree, root_seg: &str) -> Option<RootUseClash> {
    match tree {
        syn::UseTree::Rename(r) if r.rename == root_seg => {
            if r.ident == "nativeview_ui" {
                Some(RootUseClash::UiRename(r.rename.span()))
            } else {
                Some(RootUseClash::Other(r.rename.span()))
            }
        }
        syn::UseTree::Name(n) if n.ident == root_seg => Some(RootUseClash::Other(n.ident.span())),
        syn::UseTree::Path(p) if p.ident == "nativeview_ui" => {
            find_under_nv_ui_self_clash(&p.tree, root_seg)
        }
        syn::UseTree::Path(p) if p.ident == "nativeview" => {
            find_under_nativeview_clash(&p.tree, root_seg)
        }
        syn::UseTree::Path(p) => {
            if p.ident == root_seg
                && let Some(sp) = find_bare_self_span(&p.tree)
            {
                return Some(RootUseClash::Other(sp));
            }
            find_root_use_clash(&p.tree, root_seg)
        }
        syn::UseTree::Group(g) => g.items.iter().find_map(|i| find_root_use_clash(i, root_seg)),
        _ => None,
    }
}

/// Detects an already-present crate-root library UI alias (such as `__nv_ui_lib` created by an
/// earlier copy) when `pub mod <root_seg>;` is already declared in `src/lib.rs` / `src/main.rs`.
pub(super) fn detect_existing_root_ui_alias(src: &str, root_seg: &str) -> Option<String> {
    let ast = syn::parse_file(src).ok()?;
    let mut aliases = Vec::new();
    for item in &ast.items {
        if let syn::Item::Use(u) = item {
            collect_ui_aliases(&u.tree, None, &mut aliases);
        }
    }
    if aliases.iter().any(|a| a == "__nv_ui_lib") {
        return Some("__nv_ui_lib".to_owned());
    }
    aliases.into_iter().find(|a| a != root_seg)
}

/// Resolves a crate-root `use` binding that collides with inserting `pub mod <root_seg>;` (H5,
/// M1, B2.1, B2.2, B2.3):
/// - Private `use nativeview_ui as ui;`, `use nativeview_ui::{self as ui, ...};`,
///   `use nativeview::ui;`, `use nativeview::ui as ui;`, `use nativeview::ui::{self, ...};`, and
///   `use nativeview::{ui::{self, ...}};` are renamed cleanly to `__nv_ui_lib` along with
///   scope-correct bare `ui::`, `crate::ui`, and `super::ui` references.
/// - Public or unrelated `use ... as ui;` bindings return an actionable error instead of emitting
///   `E0255`.
pub(super) fn resolve_root_mod_alias_clash(
    src: &str,
    root_seg: &str,
    entry_path: &Path,
) -> Result<RootAliasResolution, String> {
    let Ok(ast) = syn::parse_file(src) else {
        return Ok(RootAliasResolution {
            entry_edits: Vec::new(),
            renamed_to: None,
        });
    };
    let index = LineIndex::new(src);
    let mut entry_edits = Vec::new();
    let mut skip_spans: Vec<(usize, usize)> = Vec::new();
    let mut fresh_alias: Option<String> = None;

    for item in &ast.items {
        let syn::Item::Use(u) = item else { continue };
        let Some(clash) = find_root_use_clash(&u.tree, root_seg) else {
            continue;
        };
        let is_private = matches!(u.vis, syn::Visibility::Inherited);
        match clash {
            RootUseClash::UiRename(sp) if is_private => {
                let alias = fresh_alias
                    .get_or_insert_with(|| pick_fresh_ui_alias(src))
                    .clone();
                let (s, e) = index.span_range(src, sp);
                entry_edits.push((s, e, alias));
                skip_spans.push(index.spanned_range(src, u));
            }
            RootUseClash::UmbrellaUiName(sp) if is_private => {
                let alias = fresh_alias
                    .get_or_insert_with(|| pick_fresh_ui_alias(src))
                    .clone();
                let (s, e) = index.span_range(src, sp);
                entry_edits.push((s, e, format!("ui as {alias}")));
                skip_spans.push(index.spanned_range(src, u));
            }
            RootUseClash::UmbrellaUiSelf(sp) if is_private => {
                let alias = fresh_alias
                    .get_or_insert_with(|| pick_fresh_ui_alias(src))
                    .clone();
                let (s, e) = index.span_range(src, sp);
                entry_edits.push((s, e, format!("self as {alias}")));
                skip_spans.push(index.spanned_range(src, u));
            }
            RootUseClash::UiRename(sp)
            | RootUseClash::UmbrellaUiName(sp)
            | RootUseClash::UmbrellaUiSelf(sp)
            | RootUseClash::Other(sp) => {
                let line = sp.start().line;
                return Err(format!(
                    "cannot declare `pub mod {root_seg};` in `{}:{line}` because `{root_seg}` is already imported there; rename that import or set `[ui].dir` to another module in nativeview.toml",
                    entry_path.display()
                ));
            }
        }
    }

    let Some(alias) = fresh_alias else {
        return Ok(RootAliasResolution {
            entry_edits: Vec::new(),
            renamed_to: None,
        });
    };

    let mut walker = AliasRenameWalker {
        src,
        index: &index,
        old_alias: root_seg,
        new_alias: &alias,
        skip_use_spans: &skip_spans,
        edits: &mut entry_edits,
    };
    walker.walk_items(&ast.items, 0, true);

    Ok(RootAliasResolution {
        entry_edits,
        renamed_to: Some(alias),
    })
}

/// Returns the primary Cargo crate target entry (`src/lib.rs` when present, else `src/main.rs`)
/// for `app_root`.
pub(super) fn detect_crate_entry_path(project: &Project, app_root: &Path) -> Option<PathBuf> {
    let lib_rs = canonicalize_preserving_missing(&app_root.join("src/lib.rs"));
    let main_rs = canonicalize_preserving_missing(&app_root.join("src/main.rs"));
    if project.contains(&lib_rs) || lib_rs.is_file() {
        Some(lib_rs)
    } else if project.contains(&main_rs) || main_rs.is_file() {
        Some(main_rs)
    } else {
        None
    }
}

/// Returns `true` when `path` belongs to the same Cargo crate target rooted at `entry_path`
/// (`src/lib.rs` or `src/main.rs`), excluding sibling binary/test/example/bench targets (`src/bin/*`,
/// `src/main.rs` when `lib.rs` is the target root, `tests/*`, `examples/*`, `benches/*`).
pub(super) fn is_same_crate_target_file(src_root: &Path, entry_path: &Path, path: &Path) -> bool {
    let entry_is_lib = entry_path.file_name().and_then(|n| n.to_str()) == Some("lib.rs");
    is_app_rust_file(path)
        && path.starts_with(src_root)
        && !path.starts_with(src_root.join("bin"))
        && !(entry_is_lib && path == src_root.join("main.rs"))
}

/// Returns `true` when `path` belongs to `app_root`'s primary Cargo crate target (`entry_path` if
/// provided, else [`detect_crate_entry_path`]), excluding sibling binary/test/example/bench files.
pub(super) fn is_primary_target_rust_file(
    project: &Project,
    app_root: &Path,
    entry_path: Option<&Path>,
    path: &Path,
) -> bool {
    let src_root = canonicalize_preserving_missing(&app_root.join("src"));
    if let Some(entry) = entry_path {
        return is_same_crate_target_file(&src_root, entry, path);
    }
    if let Some(entry) = detect_crate_entry_path(project, app_root) {
        return is_same_crate_target_file(&src_root, &entry, path);
    }
    let canon_root = canonicalize_preserving_missing(app_root);
    is_app_rust_file(path) && path.starts_with(&canon_root)
}

/// Rewrites `crate::<root_seg>` and `super::...::<root_seg>` references in every other tracked
/// `.rs` file inside `app_root`'s primary target when a crate-root `use ... as <root_seg>;` was
/// displaced to `new_alias` (B2.3).
pub(super) fn rewrite_sibling_files_for_displaced_root_alias(
    project: &Project,
    app_root: &Path,
    entry_path: &Path,
    root_seg: &str,
    new_alias: &str,
) -> Vec<(PathBuf, Patch)> {
    let src_root = canonicalize_preserving_missing(&app_root.join("src"));
    let mut out = Vec::new();
    for (path, doc) in project.documents() {
        if !is_same_crate_target_file(&src_root, entry_path, path) || path.as_path() == entry_path {
            continue;
        }
        let text = doc.text();
        let Ok(ast) = syn::parse_file(text) else { continue };
        let mod_depth = file_module_depth(&src_root, path);
        let bare_in_scope = !items_shadow_ident(&ast.items, root_seg)
            && ((mod_depth == 1 && items_have_glob_prefix(&ast.items, "super"))
                || items_have_glob_prefix(&ast.items, "crate"));
        let index = LineIndex::new(text);
        let mut edits = Vec::new();
        let mut walker = AliasRenameWalker {
            src: text,
            index: &index,
            old_alias: root_seg,
            new_alias,
            skip_use_spans: &[],
            edits: &mut edits,
        };
        walker.walk_items(&ast.items, mod_depth, bare_in_scope);
        if !edits.is_empty() {
            let (_, patch) = edits_to_patch(text, edits);
            if !patch.is_empty() {
                out.push((path.clone(), patch));
            }
        }
    }
    out
}

fn file_module_depth(src_root: &Path, path: &Path) -> usize {
    let Ok(rel) = path.strip_prefix(src_root) else {
        return 1;
    };
    let comps: Vec<_> = rel.components().collect();
    if comps.is_empty() {
        return 1;
    }
    let last_is_mod = rel.file_name().and_then(|s| s.to_str()) == Some("mod.rs");
    if last_is_mod {
        comps.len().saturating_sub(1).max(1)
    } else {
        comps.len()
    }
}

fn pick_fresh_ui_alias(src: &str) -> String {
    let base = "__nv_ui_lib";
    if !token_ident_occurs(src, base) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let cand = format!("{base}_{n}");
        if !token_ident_occurs(src, &cand) {
            return cand;
        }
        n += 1;
    }
}

fn items_shadow_ident(items: &[syn::Item], ident: &str) -> bool {
    let mut names = BTreeSet::new();
    for item in items {
        match item {
            syn::Item::Use(u) => collect_explicit_imported_names(&u.tree, &mut names),
            other => collect_local_defined_item_name(other, &mut names),
        }
    }
    names.contains(ident)
}

fn block_shadows_ident(block: &syn::Block, ident: &str) -> bool {
    let mut names = BTreeSet::new();
    for stmt in &block.stmts {
        if let syn::Stmt::Item(item) = stmt {
            match item {
                syn::Item::Use(u) => collect_explicit_imported_names(&u.tree, &mut names),
                other => collect_local_defined_item_name(other, &mut names),
            }
        }
    }
    names.contains(ident)
}

struct AliasRenameWalker<'a> {
    src: &'a str,
    index: &'a LineIndex,
    old_alias: &'a str,
    new_alias: &'a str,
    skip_use_spans: &'a [(usize, usize)],
    edits: &'a mut Vec<(usize, usize, String)>,
}

impl AliasRenameWalker<'_> {
    fn walk_items(&mut self, items: &[syn::Item], mod_depth: usize, bare_in_scope: bool) {
        for item in items {
            match item {
                syn::Item::Use(u) => {
                    let (s, e) = self.index.spanned_range(self.src, u);
                    if self.skip_use_spans.iter().any(|&(ss, se)| s >= ss && e <= se) {
                        continue;
                    }
                    self.rewrite_use_tree(&u.tree, mod_depth, bare_in_scope);
                }
                syn::Item::Mod(m) => {
                    if let Some((_, inner)) = &m.content {
                        let child_depth = mod_depth + 1;
                        let child_bare = !items_shadow_ident(inner, self.old_alias)
                            && ((bare_in_scope && items_have_glob_prefix(inner, "super"))
                                || items_have_glob_prefix(inner, "crate"));
                        self.walk_items(inner, child_depth, child_bare);
                    }
                }
                syn::Item::Fn(f) => {
                    self.scan_span(f.sig.span(), mod_depth, bare_in_scope, &[]);
                    self.walk_block(&f.block, mod_depth, bare_in_scope);
                }
                other => {
                    let mut finder = DirectChildScopes::new(self.src, self.index);
                    visit::visit_item(&mut finder, other);
                    self.scan_span(other.span(), mod_depth, bare_in_scope, &finder.spans);
                    self.recurse_children(finder, mod_depth, bare_in_scope);
                }
            }
        }
    }

    fn walk_block(&mut self, block: &syn::Block, mod_depth: usize, bare_in_scope: bool) {
        let block_bare = bare_in_scope && !block_shadows_ident(block, self.old_alias);
        for stmt in &block.stmts {
            match stmt {
                syn::Stmt::Item(syn::Item::Use(u)) => {
                    self.rewrite_use_tree(&u.tree, mod_depth, block_bare);
                }
                syn::Stmt::Item(syn::Item::Mod(m)) => {
                    if let Some((_, inner)) = &m.content {
                        let child_depth = mod_depth + 1;
                        let child_bare = !items_shadow_ident(inner, self.old_alias)
                            && ((block_bare && items_have_glob_prefix(inner, "super"))
                                || items_have_glob_prefix(inner, "crate"));
                        self.walk_items(inner, child_depth, child_bare);
                    }
                }
                syn::Stmt::Item(syn::Item::Fn(f)) => {
                    self.scan_span(f.sig.span(), mod_depth, block_bare, &[]);
                    self.walk_block(&f.block, mod_depth, block_bare);
                }
                other => {
                    let mut finder = DirectChildScopes::new(self.src, self.index);
                    visit::visit_stmt(&mut finder, other);
                    self.scan_span(other.span(), mod_depth, block_bare, &finder.spans);
                    self.recurse_children(finder, mod_depth, block_bare);
                }
            }
        }
    }

    fn recurse_children(
        &mut self,
        finder: DirectChildScopes<'_, '_>,
        mod_depth: usize,
        bare_in_scope: bool,
    ) {
        for b in finder.blocks {
            self.walk_block(b, mod_depth, bare_in_scope);
        }
        for inner in finder.mods {
            let child_depth = mod_depth + 1;
            let child_bare = !items_shadow_ident(inner, self.old_alias)
                && ((bare_in_scope && items_have_glob_prefix(inner, "super"))
                    || items_have_glob_prefix(inner, "crate"));
            self.walk_items(inner, child_depth, child_bare);
        }
        for f in finder.fns {
            self.scan_span(f.sig.span(), mod_depth, bare_in_scope, &[]);
            self.walk_block(&f.block, mod_depth, bare_in_scope);
        }
    }

    fn rewrite_use_tree(&mut self, tree: &syn::UseTree, mod_depth: usize, bare_in_scope: bool) {
        match tree {
            syn::UseTree::Path(p) if p.ident == "crate" => {
                self.rewrite_target_use_tree(&p.tree);
            }
            syn::UseTree::Path(p) if p.ident == "super" && mod_depth >= 1 => {
                self.rewrite_super_use_tree(&p.tree, mod_depth - 1);
            }
            syn::UseTree::Path(p) if bare_in_scope && p.ident == self.old_alias => {
                let (s, e) = self.index.span_range(self.src, p.ident.span());
                self.edits.push((s, e, self.new_alias.to_owned()));
            }
            _ => {}
        }
    }

    fn rewrite_super_use_tree(&mut self, tree: &syn::UseTree, remaining_supers: usize) {
        if remaining_supers == 0 {
            self.rewrite_target_use_tree(tree);
            return;
        }
        match tree {
            syn::UseTree::Path(p) if p.ident == "super" => {
                self.rewrite_super_use_tree(&p.tree, remaining_supers - 1);
            }
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    self.rewrite_super_use_tree(item, remaining_supers);
                }
            }
            _ => {}
        }
    }

    fn rewrite_target_use_tree(&mut self, tree: &syn::UseTree) {
        match tree {
            syn::UseTree::Path(p) if p.ident == self.old_alias => {
                let (s, e) = self.index.span_range(self.src, p.ident.span());
                self.edits.push((s, e, self.new_alias.to_owned()));
                if let Some(sp) = find_bare_self_span(&p.tree) {
                    let (ss, se) = self.index.span_range(self.src, sp);
                    self.edits.push((ss, se, format!("self as {}", self.old_alias)));
                }
            }
            syn::UseTree::Name(n) if n.ident == self.old_alias => {
                let (s, e) = self.index.span_range(self.src, n.ident.span());
                self.edits
                    .push((s, e, format!("{} as {}", self.new_alias, self.old_alias)));
            }
            syn::UseTree::Rename(r) if r.ident == self.old_alias => {
                let (s, e) = self.index.span_range(self.src, r.ident.span());
                self.edits.push((s, e, self.new_alias.to_owned()));
            }
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    self.rewrite_target_use_tree(item);
                }
            }
            _ => {}
        }
    }

    fn scan_span(
        &mut self,
        span: Span,
        mod_depth: usize,
        bare_in_scope: bool,
        excluded: &[(usize, usize)],
    ) {
        let (base, end) = self.index.span_range(self.src, span);
        if base >= end || end > self.src.len() {
            return;
        }
        let slice = &self.src[base..end];
        let Ok(stream) = slice.parse::<TokenStream>() else {
            return;
        };
        let slice_idx = LineIndex::new(slice);
        self.scan_stream(slice, base, &slice_idx, stream, mod_depth, bare_in_scope, excluded);
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_stream(
        &mut self,
        slice: &str,
        base: usize,
        index: &LineIndex,
        stream: TokenStream,
        mod_depth: usize,
        bare_in_scope: bool,
        excluded: &[(usize, usize)],
    ) {
        let trees: Vec<TokenTree> = stream.into_iter().collect();
        let mut i = 0usize;
        while i < trees.len() {
            if let TokenTree::Group(g) = &trees[i] {
                self.scan_stream(slice, base, index, g.stream(), mod_depth, bare_in_scope, excluded);
                i += 1;
                continue;
            }
            if matches!(&trees[i], TokenTree::Ident(id) if id == "use") {
                while i < trees.len()
                    && !matches!(&trees[i], TokenTree::Punct(p) if p.as_char() == ';')
                {
                    i += 1;
                }
                i += 1;
                continue;
            }
            let preceded_by_sep = is_preceded_by_path_sep(&trees, i);
            if !preceded_by_sep {
                if i + 5 < trees.len()
                    && matches!(&trees[i], TokenTree::Ident(id) if id == "crate")
                    && is_colons(&trees, i + 1)
                    && matches!(&trees[i + 3], TokenTree::Ident(id) if id == self.old_alias)
                    && is_colons(&trees, i + 4)
                {
                    self.push_token_rename(slice, base, index, trees[i + 3].span(), excluded);
                    i += 6;
                    continue;
                }
                if mod_depth >= 1 {
                    let alias_idx = i + 3 * mod_depth;
                    if alias_idx + 2 < trees.len()
                        && (0..mod_depth).all(|k| {
                            matches!(&trees[i + 3 * k], TokenTree::Ident(id) if id == "super")
                                && is_colons(&trees, i + 3 * k + 1)
                        })
                        && matches!(&trees[alias_idx], TokenTree::Ident(id) if id == self.old_alias)
                        && is_colons(&trees, alias_idx + 1)
                    {
                        self.push_token_rename(slice, base, index, trees[alias_idx].span(), excluded);
                        i = alias_idx + 3;
                        continue;
                    }
                }
                if bare_in_scope
                    && matches!(&trees[i], TokenTree::Ident(id) if id == self.old_alias)
                    && is_colons(&trees, i + 1)
                {
                    self.push_token_rename(slice, base, index, trees[i].span(), excluded);
                    i += 3;
                    continue;
                }
            }
            i += 1;
        }
    }

    fn push_token_rename(
        &mut self,
        slice: &str,
        base: usize,
        index: &LineIndex,
        span: Span,
        excluded: &[(usize, usize)],
    ) {
        let s = base + index.offset(slice, span.start());
        let e = base + index.offset(slice, span.end());
        if !excluded.iter().any(|&(es, ee)| s >= es && e <= ee) {
            self.edits.push((s, e, self.new_alias.to_owned()));
        }
    }
}
