//! `[INV:backend-no-capability-names]`: no directory, file or item name under
//! `packages/backends/*/src` contains a capability token. Items are every named kind at any depth
//! and any visibility: `mod`, `struct`, `enum`, `union`, `trait`, `type`, `fn`, `const`, `static`,
//! `macro_rules!`, and the `fn` / `const` / `type` items of `impl` and `trait` blocks (a `mod x;`
//! declaration is checked as its file). `#[cfg(test)]` items and test files are skipped.
//!
//! Tokens are every `packages/modules/*` directory name (so each new module extends the ban on its
//! own) plus [`STATIC_TOKENS`]. A token matches whole words of the name (`ImageCacheState` holds
//! `image_cache`; `retained` does not hold `tv`). Hits inside a `Pending` allowlist entry are
//! accepted until their slice moves them; every other accepted hit is a central
//! [`CAPABILITY_NAME_EXCEPTIONS`] entry keyed on `(path, token, count)` with a reason (and the
//! slice that retires it, if any); a grown or shrunk count and stale exceptions fail.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use syn::visit::Visit;

use super::backend_allowlist::{pending_entry_for, BackendSubmodule};
use super::backend_tree::BackendTree;
use super::{count_violation, identifier_words, matching_token, why_violations, Slice};
use crate::is_cfg_test_attr;
use crate::rust_modules::RustFileKind;
use crate::Violation;

/// Capability tokens that are not (yet) module directory names.
pub const STATIC_TOKENS: &[&str] = &[
    "image_cache", "golden", "deep_link", "inspector", "drag_state", "lru", "gamepad", "tv",
];

/// A reviewed set of name hits: `count` names in `path` holding `token`, either rendering that
/// only shares a word with a capability (`retired_by: None`), or a capability piece the plan
/// moves out in `retired_by`. More hits than `count` fail (a new name is a new decision); fewer
/// must lower it.
#[derive(Clone, Copy, Debug)]
pub struct CapabilityException {
    /// Repository-relative file, or directory with a trailing `/`.
    pub path: &'static str,
    /// The capability token (`image_cache`, `canvas`, …).
    pub token: &'static str,
    pub count: usize,
    pub retired_by: Option<Slice>,
    pub why: &'static str,
}

const fn shares_word(path: &'static str, token: &'static str, count: usize, why: &'static str) -> CapabilityException {
    CapabilityException { path, token, count, retired_by: None, why }
}

pub const CAPABILITY_NAME_EXCEPTIONS: &[CapabilityException] = &[
    shares_word("packages/backends/skia/src/gpu/cpu_surface.rs", "canvas", 1, "the raster surface hands out its SkCanvas; not the nve.canvas drawing capability"),
    shares_word("packages/backends/skia/src/gpu/renderer_cache.rs", "blur", 1, "caches Skia blur image filters for box-shadow painting, not the blur module"),
    shares_word("packages/backends/skia/src/gpu/shadow_geometry.rs", "blur", 4, "box-shadow blur sigma geometry of the core shadow style, not the blur module"),
    CapabilityException {
        path: "packages/backends/skia/src/gpu/skia_inspector.rs",
        token: "inspector",
        count: 2,
        retired_by: Some(Slice::S10),
        why: "GPU inspector overlay moves to packages/modules/inspector/skia behind PaintLayer",
    },
    shares_word("packages/backends/skia/src/gpu/skia_primitives.rs", "blur", 1, "scales shadow blur radii by the canvas transform; core shadow rendering"),
    shares_word("packages/backends/skia/src/gpu/skia_renderer.rs", "canvas", 1, "renders the scene onto an SkCanvas; not the nve.canvas drawing capability"),
    shares_word("packages/backends/skia/src/retained/replay_skia.rs", "canvas", 2, "replays retained layers onto an SkCanvas; not the nve.canvas capability"),
    shares_word("packages/backends/skia/src/table_system.rs", "canvas", 2, "the SkCanvas handle SkiaTableSystem leaves paint into; the paint seam itself"),
    shares_word("packages/backends/web/src/aria.rs", "accessibility", 3, "emits core semantics as ARIA for SSR and the DOM; backends cannot depend on modules"),
    shares_word("packages/backends/web/src/input_attrs.rs", "blur", 1, "cancels IME composition on the DOM blur event; focus glue, not the blur module"),
    shares_word("packages/backends/web/src/snapshot.rs", "storage", 7, "instant-snapshot persistence through window.localStorage, not the nve.storage capability"),
];

/// One capability-named directory, file or item.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NameHit {
    pub path: String,
    pub name: String,
    pub token: String,
}

/// Word sequences of every capability token: module directories plus [`STATIC_TOKENS`].
pub fn capability_tokens(module_dirs: &[String]) -> Vec<Vec<String>> {
    let mut tokens: BTreeSet<Vec<String>> = module_dirs.iter().map(|d| identifier_words(d)).collect();
    tokens.extend(STATIC_TOKENS.iter().map(|t| identifier_words(t)));
    tokens.into_iter().filter(|t| !t.is_empty()).collect()
}

/// Directory names under `packages/modules/`.
pub fn module_dirs(root: &Path) -> Vec<String> {
    let Ok(dir) = fs::read_dir(root.join("packages/modules")) else { return Vec::new() };
    let mut out: Vec<String> = dir
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

/// Capability-named path components and items of one backend source file.
pub fn file_hits(tokens: &[Vec<String>], rel: &str, ast: &syn::File) -> Vec<NameHit> {
    let mut hits = Vec::new();
    let mut push = |path: String, name: &str| {
        if let Some(token) = matching_token(tokens, name) {
            hits.push(NameHit { path, name: name.to_string(), token });
        }
    };
    if let Some(src_at) = rel.find("/src/") {
        let base = &rel[..src_at + 5];
        let mut prefix = base.to_string();
        let parts: Vec<&str> = rel[src_at + 5..].split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            if i + 1 == parts.len() {
                push(rel.to_string(), part.trim_end_matches(".rs"));
            } else {
                prefix.push_str(part);
                prefix.push('/');
                push(prefix.clone(), part);
            }
        }
    }
    let mut names = ItemNames::default();
    names.visit_file(ast);
    for name in names.0 {
        push(rel.to_string(), &name);
    }
    hits
}

/// Names of every non-`#[cfg(test)]` item at any depth (declared `mod x;` names are files).
#[derive(Default)]
struct ItemNames(Vec<String>);

impl<'ast> Visit<'ast> for ItemNames {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        use syn::Item as I;
        let (attrs, name) = match item {
            I::Mod(m) => (&m.attrs, m.content.as_ref().map(|_| &m.ident)),
            I::Struct(s) => (&s.attrs, Some(&s.ident)),
            I::Enum(e) => (&e.attrs, Some(&e.ident)),
            I::Union(u) => (&u.attrs, Some(&u.ident)),
            I::Trait(t) => (&t.attrs, Some(&t.ident)),
            I::TraitAlias(t) => (&t.attrs, Some(&t.ident)),
            I::Type(t) => (&t.attrs, Some(&t.ident)),
            I::Fn(f) => (&f.attrs, Some(&f.sig.ident)),
            I::Const(c) => (&c.attrs, Some(&c.ident)),
            I::Static(s) => (&s.attrs, Some(&s.ident)),
            I::Macro(m) => (&m.attrs, m.ident.as_ref()),
            I::Impl(i) => (&i.attrs, None),
            _ => return syn::visit::visit_item(self, item),
        };
        if is_cfg_test_attr(attrs) {
            return;
        }
        self.0.extend(name.map(ToString::to_string));
        syn::visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        let (attrs, name) = match item {
            syn::ImplItem::Fn(f) => (&f.attrs, &f.sig.ident),
            syn::ImplItem::Const(c) => (&c.attrs, &c.ident),
            syn::ImplItem::Type(t) => (&t.attrs, &t.ident),
            _ => return,
        };
        if !is_cfg_test_attr(attrs) {
            self.0.push(name.to_string());
            syn::visit::visit_impl_item(self, item);
        }
    }

    fn visit_foreign_item(&mut self, item: &'ast syn::ForeignItem) {
        let (attrs, name) = match item {
            syn::ForeignItem::Fn(f) => (&f.attrs, &f.sig.ident),
            syn::ForeignItem::Static(s) => (&s.attrs, &s.ident),
            syn::ForeignItem::Type(t) => (&t.attrs, &t.ident),
            _ => return,
        };
        if !is_cfg_test_attr(attrs) {
            self.0.push(name.to_string());
        }
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        let (attrs, name) = match item {
            syn::TraitItem::Fn(f) => (&f.attrs, &f.sig.ident),
            syn::TraitItem::Const(c) => (&c.attrs, &c.ident),
            syn::TraitItem::Type(t) => (&t.attrs, &t.ident),
            _ => return,
        };
        if !is_cfg_test_attr(attrs) {
            self.0.push(name.to_string());
            syn::visit::visit_trait_item(self, item);
        }
    }
}

/// Every capability-named hit in the backend files of `tree` that are not test code, read from
/// `root`.
pub fn scan_backend_name_hits(root: &Path, tree: &BackendTree, tokens: &[Vec<String>]) -> BTreeSet<NameHit> {
    let mut hits = BTreeSet::new();
    for (rel, f) in &tree.files {
        if f.kind == RustFileKind::Test {
            continue;
        }
        let Ok(text) = fs::read_to_string(root.join(rel)) else { continue };
        let Ok(ast) = syn::parse_file(&text) else { continue };
        hits.extend(file_hits(tokens, rel, &ast));
    }
    hits
}

/// Rejects every hit not covered by a `Pending` allowlist entry or a reviewed exception, and every
/// exception whose `(path, token)` hit count differs from its `count`.
pub fn check_capability_names(
    hits: &BTreeSet<NameHit>,
    allowlist: &[BackendSubmodule],
    exceptions: &[CapabilityException],
) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    let reason = |token: &str| {
        format!("backend name contains capability token `{token}`: put the capability in packages/modules/<cap> behind an extension point")
    };
    for hit in hits {
        if pending_entry_for(allowlist, &hit.path).is_some() {
            continue;
        }
        match exceptions.iter().position(|e| e.path == hit.path && e.token == hit.token) {
            Some(i) => *counts.entry(i).or_default() += 1,
            None => v.push(Violation::new(&hit.path, 0, &hit.name, reason(&hit.token))),
        }
    }
    for (i, e) in exceptions.iter().enumerate() {
        v.extend(why_violations(e.path, e.token, e.why, None));
        match counts.get(&i) {
            None => v.push(Violation::new(e.path, 0, e.token, "stale CAPABILITY_NAME_EXCEPTIONS entry: the names are gone, delete it")),
            Some(&n) => v.extend(count_violation(e.path, e.token, n, e.count, "CAPABILITY_NAME_EXCEPTIONS", || reason(e.token))),
        }
    }
    v
}
