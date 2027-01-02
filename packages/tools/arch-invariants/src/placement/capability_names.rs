//! `[INV:backend-no-capability-names]`: no directory, file or item name under
//! `packages/backends/*/src` contains a capability token. Items are every named kind at any depth
//! and any visibility: `mod`, `struct`, `enum`, `union`, `trait`, `type`, `fn`, `const`, `static`,
//! `macro_rules!`, and the `fn` / `const` / `type` items of `impl` and `trait` blocks (a `mod x;`
//! declaration is checked as its file). `#[cfg(test)]` items and test files are skipped.
//!
//! Tokens are every `packages/modules/*` directory name (so each new module extends the ban on its
//! own) plus [`STATIC_TOKENS`]. A token matches whole words of the name (`ImageCacheState` holds
//! `image_cache`; `retained` does not hold `tv`). Every accepted hit is a central
//! [`CAPABILITY_NAME_EXCEPTIONS`] entry keyed on `(path, token, count)` with a reason (and the
//! slice that retires it, if any); a grown or shrunk count and stale exceptions fail.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::Visit;

use super::backend_tree::BackendTree;
use super::{count_violation, identifier_words, matching_token, why_violations, Slice};
use crate::is_cfg_test_attr;
use crate::rust_modules::RustFileKind;
use crate::{SourceTree, Violation};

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
    shares_word("packages/backends/headless/src/interaction.rs", "gestures", 1, "forwards gesture timer ticks to nativeview_layout::LaidOutScene; zero module dep"),
    shares_word("packages/backends/skia/src/gpu/cpu_surface.rs", "canvas", 1, "the raster surface hands out its SkCanvas; not the nv.canvas drawing capability"),
    shares_word("packages/backends/skia/src/gpu/pso/disk_cache.rs", "shader", 1, "caches compiled Skia GPU pipeline shaders on disk, not the nv.shader module"),
    shares_word("packages/backends/skia/src/gpu/skia/filters.rs", "image", 1, "builds Skia SkImageFilter chains for core CSS filter styles, not the nv.image module"),
    shares_word("packages/backends/skia/src/gpu/skia/graphics.rs", "shader", 2, "builds core linear and radial gradient SkShader fills, not the nv.shader module"),
    shares_word("packages/backends/skia/src/gpu/skia/renderer.rs", "canvas", 1, "renders the scene onto an SkCanvas; not the nv.canvas drawing capability"),
    shares_word("packages/backends/skia/src/hit_test.rs", "gestures", 1, "forwards gesture timer ticks to nativeview_layout::LaidOutScene; zero module dep"),
    shares_word("packages/backends/skia/src/retained/replay/scope_stack.rs", "canvas", 1, "flushes retained compositor clip/opacity scopes onto an SkCanvas, not nv.canvas"),
    shares_word("packages/backends/skia/src/retained/replay/skia.rs", "canvas", 1, "replays retained layers onto an SkCanvas; not the nv.canvas capability"),
    shares_word("packages/backends/skia/src/scroll_physics.rs", "scroll_physics", 6, "thin delegation seam forwarding LaidOutScene::ScrollPhysicsEngine methods; zero module dep"),
    shares_word("packages/backends/skia/src/scroll_physics.rs", "text_input", 1, "dismisses active edit-host focus on drag-scroll; core focus glue with zero module dep"),
    shares_word("packages/backends/skia/src/table_system/paint_ctx.rs", "canvas", 2, "the SkCanvas handle SkiaTableSystem leaves paint into; the paint seam itself"),
    shares_word("packages/backends/skia-desktop/src/app/headless.rs", "ink", 1, "measures rendered non-background pixels in headless frames, unrelated to the ink module"),
    shares_word("packages/backends/skia-desktop/src/scroll/input.rs", "scroll_physics", 1, "forwards DesktopSession::set_scroll_physics to SkiaBackend's core ScrollPhysicsEngine seam"),
    shares_word("packages/backends/skia-desktop/src/scroll/tick/mod.rs", "gestures", 2, "schedules and ticks core LaidOutScene gesture timers on the desktop frame loop"),
    shares_word("packages/backends/svg/src/lib.rs", "svg", 6, "public vector export backend API (SvgBackend, export_svg*), not the nv.svg module"),
    shares_word("packages/backends/svg/src/paint/mod.rs", "svg", 2, "public vector replay sink API (SvgReplaySink, SvgDocumentBuffers), not the nv.svg module"),
    shares_word("packages/backends/svg/src/table_system/mod.rs", "svg", 1, "public plugin extension trait SvgTableSystem for vector export, not the nv.svg module"),
    shares_word("packages/backends/svg/src/table_system/painter.rs", "svg", 1, "public plugin painter handle SvgPainter for vector export, not the nv.svg module"),
    shares_word("packages/backends/svg/src/table_system/registry.rs", "svg", 3, "public plugin registry types SvgTableRegistry and iterators, not the nv.svg module"),
    shares_word("packages/backends/tui/src/cell/svg.rs", "svg", 2, "renders terminal cell grids as SVG snapshots for docs and golden verification, not nv.svg"),
    shares_word("packages/backends/tui/src/color.rs", "ink", 1, "picks a readable foreground text color for terminal cells, unrelated to the ink module"),
    shares_word("packages/backends/tui/src/table_system/store.rs", "svg", 1, "exposes terminal cell-grid SVG snapshot export on TuiBackend, not the nv.svg module"),
    shares_word("packages/backends/tui/src/terminal/input/dispatch.rs", "print", 1, "implements vtparse::VTActor::print for printable terminal bytes, not the nv.print module"),
    shares_word("packages/backends/web/src/aria.rs", "accessibility", 3, "emits core semantics as ARIA for SSR and the DOM; backends cannot depend on modules"),
    shares_word("packages/backends/web/src/css/filter/svg.rs", "svg", 4, "emits inline SVG <filter> data URLs for core CSS directional blur, not the nv.svg module"),
    shares_word("packages/backends/web/src/css/text.rs", "select", 1, "emits standard CSS user-select property from core Typography, not the nv.select module"),
    shares_word("packages/backends/web/src/events/keys.rs", "button", 1, "suppresses HTML <button> Enter/Space click synthesis when keydown is consumed, not nv.button"),
    shares_word("packages/backends/web/src/events/replay.rs", "island", 1, "replays pre-hydration DOM events across nested mount roots, not the nv.island module"),
    shares_word("packages/backends/web/src/snapshot/mod.rs", "storage", 7, "instant-snapshot persistence through window.localStorage, not the nv.storage capability"),
    shares_word("packages/backends/web/src/ssr/streaming.rs", "http", 1, "returns standard HTTP response headers for streaming SSR HTML, not the nv.http module"),
    shares_word("packages/backends/web/src/wasm/element.rs", "blur", 1, "takes the keyboard focus away from an element (HTMLElement.blur), not the nv.blur module"),
    shares_word("packages/backends/web-runtime/src/session/app.rs", "motion", 1, "forwards the browser's prefers-reduced-motion trait to the hosted app, not nv.motion"),
    shares_word("packages/backends/web-runtime/src/session/host_bridge.rs", "motion", 1, "forwards the browser's prefers-reduced-motion trait to the app and tick hooks, not nv.motion"),
    shares_word("packages/backends/web-runtime/src/wasm/window_env/live.rs", "motion", 1, "names the browser's prefers-reduced-motion media query, not the nv.motion module"),
    shares_word("packages/backends/web-runtime/src/wasm/window_env/mod.rs", "motion", 1, "names the signal of the browser's reduced-motion setting, not the nv.motion module"),
    shares_word("packages/backends/web-runtime/src/wasm/window_env/mod.rs", "print", 2, "names browser beforeprint/afterprint window signals for print: media, not the nv.print module"),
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
pub fn module_dirs(source: &dyn SourceTree) -> Vec<String> {
    source.dirs_in("packages/modules")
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
/// `source`.
pub fn scan_backend_name_hits(source: &dyn SourceTree, tree: &BackendTree, tokens: &[Vec<String>]) -> BTreeSet<NameHit> {
    let mut hits = BTreeSet::new();
    for (rel, f) in &tree.files {
        if f.kind == RustFileKind::Test {
            continue;
        }
        let Some(text) = source.read_text(rel) else { continue };
        let Ok(ast) = syn::parse_file(&text) else { continue };
        hits.extend(file_hits(tokens, rel, &ast));
    }
    hits
}

/// Rejects every hit not covered by a reviewed exception, and every exception whose
/// `(path, token)` hit count differs from its `count`.
pub fn check_capability_names(
    hits: &BTreeSet<NameHit>,
    exceptions: &[CapabilityException],
) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    let reason = |token: &str| {
        format!("backend name contains capability token `{token}`: put the capability in packages/modules/<cap> behind an extension point")
    };
    for hit in hits {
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
