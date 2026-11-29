//! `[INV:backend-submodule-allowlist]`: every top-level `src/<name>.rs` and `src/<name>/` of every
//! `packages/backends/*` crate is listed in [`BACKEND_SUBMODULES`] with its kind and a reason.
//! Unknown entries fail, so a new backend file is a reviewed decision, never the default.
//!
//! `*_tests.rs` / `tests.rs` are exempt only when a top-level file declares them as a
//! `#[cfg(test)] mod`. [`SubmoduleKind::Pending`] marks code the plan moves out; their count is
//! held by [`PENDING_CEILING`], which may only decrease, and an entry whose path is gone must be
//! deleted (as must any stale entry).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::{Backend, MIN_WHY_CHARS, Slice};
use crate::{is_cfg_test_attr, Violation};

use Backend::{Headless, Skia, Web};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmoduleKind {
    /// Turns the scene into pixels, DOM or HTML.
    Rendering,
    /// Binds the scene to one platform's event, DOM or OS APIs.
    PlatformGlue,
    /// A seam modules plug into (`SkiaTableSystem`, `WebTableSystem`, crate roots).
    ExtensionInfra,
    /// Policy or tooling the plan moves to `target` in `slice`.
    Pending { slice: Slice, target: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct BackendSubmodule {
    pub krate: Backend,
    /// `name.rs` for a file, `name/` for a directory, relative to the crate's `src/`.
    pub path: &'static str,
    pub kind: SubmoduleKind,
    pub why: &'static str,
}

const fn render(krate: Backend, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::Rendering, why }
}
const fn glue(krate: Backend, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::PlatformGlue, why }
}
const fn infra(krate: Backend, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::ExtensionInfra, why }
}
const fn pending(
    krate: Backend,
    path: &'static str,
    slice: Slice,
    target: &'static str,
    why: &'static str,
) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::Pending { slice, target }, why }
}

/// Number of [`SubmoduleKind::Pending`] entries. May only decrease.
pub const PENDING_CEILING: usize = 16;

/// The allowlist. Sorted by crate, then path.
pub const BACKEND_SUBMODULES: &[BackendSubmodule] = &[
    render(Headless, "commit.rs", "StoreBackend commit, diff and lifecycle of the headless renderer"),
    glue(Headless, "hit_test.rs", "forwards hit-test geometry to nve_layout::LaidOutScene"),
    glue(Headless, "interaction.rs", "forwards pseudo-state and cursor queries to LaidOutScene"),
    infra(Headless, "lib.rs", "crate root: the generic headless StoreBackend over any layout engine"),
    glue(Headless, "semantics.rs", "exposes the live SemanticTree through the scene style cascade"),
    render(Skia, "display_list.rs", "builds the flat display list the Skia raster and GPU paths replay"),
    pending(Skia, "focus.rs", Slice::S12, "nve-engine::editing", "caret, selection and IME state are editing policy, not rendering"),
    render(Skia, "font.rs", "embedded bitmap fallback font for headless text rendering"),
    pending(Skia, "frame_hook.rs", Slice::S6, "nve-runtime::ext::frame", "frame clock participants belong to the runtime, skia keeps an adapter"),
    pending(Skia, "golden/", Slice::S1, "packages/tools/golden", "golden pixel diffing is test tooling shared by every renderer"),
    render(Skia, "gpu/", "Metal, Vulkan, D3D12 and Ganesh presenters with context-loss handling"),
    glue(Skia, "hit_test.rs", "thin hit-test delegate to nve_layout::LaidOutScene geometry"),
    pending(Skia, "image_cache/", Slice::S7, "nve-resources", "image cache state machine and decoders are shared policy for every host"),
    pending(Skia, "inspector.rs", Slice::S10, "packages/modules/inspector/skia", "the layout inspector is an optional capability behind PaintLayer"),
    pending(Skia, "inspector_build.rs", Slice::S10, "packages/modules/inspector/skia", "inspector tree building moves with the inspector module"),
    pending(Skia, "interaction.rs", Slice::S11, "nve-layout::interaction", "pseudo-state and capture ownership are platform-agnostic layout state"),
    infra(Skia, "lib.rs", "crate root: module tree, renderer API and SkiaTableSystem wiring"),
    pending(Skia, "oracle_display_list.rs", Slice::S1, "packages/backends/skia/tests/support", "cfg(test) oracle belongs in test support, not in src"),
    render(Skia, "paint_op.rs", "flat paint operations shared by the software and GPU paths"),
    render(Skia, "pixel_buffer.rs", "pixel image read back from Skia surfaces for presenters and tests"),
    render(Skia, "retained/", "retained compositor: layer sync, damage tracking and replay"),
    glue(Skia, "scroll.rs", "scroll offsets as thin delegates to LaidOutScene scroll geometry"),
    glue(Skia, "scroll_physics.rs", "momentum and overscroll stepping for the Skia scroll containers"),
    pending(Skia, "slab_lru.rs", Slice::S7, "nve-store::lru", "a generic slab LRU container used by gpu, text and image caches"),
    infra(Skia, "table_system.rs", "SkiaTableSystem: the paint seam module leaves register into"),
    render(Skia, "text.rs", "text run painting and decoration emission for the display list"),
    pending(Skia, "text_bidi.rs", Slice::S12, "nve-engine::editing", "BiDi caret navigation is editing policy over a TextGeometry trait"),
    render(Skia, "text_cache.rs", "text shaping cache keys, entries and the shared layout_text helper"),
    pending(Skia, "text_grapheme.rs", Slice::S12, "nve-engine::editing", "grapheme caret stepping is editing policy over a TextGeometry trait"),
    render(Skia, "text_input.rs", "TextInput display-list emission: placeholder, masking, caret paint"),
    render(Skia, "text_paragraph/", "cosmic-text paragraph shaping and line layout glue"),
    glue(Web, "aria.rs", "emits ARIA attributes for SSR and the live DOM without optional modules"),
    render(Web, "css/", "CSS emission for the core visual and layout tables"),
    render(Web, "css.rs", "CSS module root: declaration builders shared by SSR and live DOM"),
    glue(Web, "dom_move.rs", "state-preserving DOM moves through ParentNode.moveBefore"),
    glue(Web, "drag_dom.rs", "DOM drag-and-drop listeners attached lazily per drag node"),
    glue(Web, "drag_dom_targets.rs", "DOM drop-target hit resolution for the drag listeners"),
    pending(Web, "drag_state.rs", Slice::S9, "nve-engine::drag", "drag accept mask and enter/leave diffing are platform-agnostic policy"),
    glue(Web, "event_replay.rs", "pre-hydration event capture and atomic replay into the runtime"),
    glue(Web, "events.rs", "maps DOM events onto validated engine interaction events"),
    glue(Web, "events_dom.rs", "wasm32 DOM event listener registration and dispatch"),
    glue(Web, "focus_recovery.rs", "applies nve_engine focus recovery results to the live DOM"),
    render(Web, "html.rs", "HTML escaping and serialization shared by SSR and the table systems"),
    glue(Web, "hydrate.rs", "hydration entry: adopts server-rendered DOM into the live store"),
    glue(Web, "hydrate_native.rs", "native-side hydration planning used by SSR round-trip tests"),
    glue(Web, "hydrate_native_parse.rs", "arena-backed HTML and declarative shadow DOM parser for hydration"),
    glue(Web, "hydrate_wasm.rs", "wasm32 hydration against the live document"),
    glue(Web, "input_attrs.rs", "DOM input attribute sync with the IME composition guard"),
    pending(Web, "inspector.rs", Slice::S10, "packages/modules/inspector/web", "the layout inspector is an optional capability behind DomOverlayLayer"),
    pending(Web, "inspector_dom.rs", Slice::S10, "packages/modules/inspector/web", "inspector DOM overlay moves with the inspector module"),
    pending(Web, "inspector_dom_view.rs", Slice::S10, "packages/modules/inspector/web", "inspector DOM view moves with the inspector module"),
    glue(Web, "key_events.rs", "DOM keydown listener and preventDefault guard; policy moves in S3"),
    render(Web, "layout_ext_css.rs", "CSS emission and structural hashing for layout extensions"),
    infra(Web, "lib.rs", "crate root: WebStoreRenderer and the WebTableSystem wiring"),
    render(Web, "media_css.rs", "@media and @container rule emission for responsive styles"),
    glue(Web, "microtask.rs", "re-entrant-safe browser microtask queue for DOM flushes"),
    glue(Web, "native_events.rs", "bridges plugin-declared native DOM events into the runtime"),
    glue(Web, "overlay_anchor.rs", "CSS anchor positioning with a cross-browser fallback"),
    render(Web, "patch_css.rs", "CSS declaration emission for table-generic row patches"),
    glue(Web, "pointer_dom.rs", "DOM pointer listeners and target-local coordinate reads"),
    render(Web, "sanitize.rs", "sanitizes URLs, custom tags and attributes before emission"),
    glue(Web, "scroll_dom.rs", "DOM scroll listeners and scroll offset synchronization"),
    pending(Web, "select_parity.rs", Slice::S1, "nve-test-support::web_fixtures", "select parity fixtures are test tooling, not renderer code"),
    glue(Web, "snapshot.rs", "instant snapshot and state restore of the live document"),
    render(Web, "ssg.rs", "static site generation over the SSR renderer"),
    render(Web, "ssr.rs", "server-side rendering of the store to HTML"),
    render(Web, "ssr_stream.rs", "streaming SSR chunk emission"),
    render(Web, "ssr_variants.rs", "appearance variants emitted by static SSR"),
    render(Web, "state_css.rs", "pseudo-state rule emission (:hover, :focus-visible, ...)"),
    render(Web, "streaming.rs", "declarative shadow DOM slot streaming and live updates"),
    render(Web, "stylesheet.rs", "stylesheet assembly and rule deduplication"),
    glue(Web, "stylesheet_wasm.rs", "mounts and flushes constructable stylesheets on wasm32"),
    infra(Web, "table_system.rs", "WebTableSystem: the DOM seam module leaves register into"),
    infra(Web, "table_system_ctx.rs", "per-commit context handed to WebTableSystem hooks"),
    infra(Web, "table_system_registry.rs", "ordered WebTableSystem registry and tag resolution"),
    infra(Web, "table_system_ssr.rs", "SSR rendering path of the WebTableSystem registry"),
    glue(Web, "visual_viewport.rs", "visualViewport soft-keyboard inset tracking"),
    glue(Web, "wasm_dom.rs", "wasm32 DOM reconciliation of store commits"),
    glue(Web, "wasm_dom_anchors.rs", "wasm32 overlay anchor-target ownership reconciliation"),
    glue(Web, "wasm_dom_inline.rs", "wasm32 inline paragraph text node reconciliation"),
];

/// The live top-level `src/` entries of every backend.
#[derive(Debug, Default)]
pub struct BackendTree {
    /// `(crate, "name.rs" | "name/")`.
    pub entries: BTreeSet<(Backend, String)>,
    /// Top-level files a top-level `src` file declares as `#[cfg(test)] mod`.
    pub cfg_test_files: BTreeSet<(Backend, String)>,
}

/// Reads the top-level `src/` entries of every `packages/backends/*` crate from the file system
/// (untracked files included, so a new file fails before it is committed).
pub fn scan_backend_tree(root: &Path) -> BackendTree {
    let mut tree = BackendTree::default();
    for krate in Backend::ALL {
        let src = root.join(krate.src_prefix());
        let Ok(dir) = fs::read_dir(&src) else { continue };
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if path.is_dir() {
                tree.entries.insert((krate, format!("{name}/")));
            } else if name.ends_with(".rs") {
                if let Ok(text) = fs::read_to_string(&path)
                    && let Ok(ast) = syn::parse_file(&text)
                {
                    for file in cfg_test_mod_files(&ast.items) {
                        tree.cfg_test_files.insert((krate, file));
                    }
                }
                tree.entries.insert((krate, name));
            }
        }
    }
    tree
}

/// File names of `#[cfg(test)] mod x;` declarations (`x.rs`, or the `#[path]` file name).
pub fn cfg_test_mod_files(items: &[syn::Item]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let syn::Item::Mod(m) = item else { continue };
        if m.content.is_some() || !is_cfg_test_attr(&m.attrs) {
            continue;
        }
        let path_attr = m.attrs.iter().find_map(|a| {
            let syn::Meta::NameValue(nv) = &a.meta else { return None };
            let syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) = &nv.value else {
                return None;
            };
            nv.path.is_ident("path").then(|| s.value())
        });
        out.push(match path_attr {
            Some(p) => p.rsplit('/').next().unwrap_or(&p).to_string(),
            None => format!("{}.rs", m.ident),
        });
    }
    out
}

fn is_test_named(path: &str) -> bool {
    path == "tests.rs" || path.ends_with("_tests.rs")
}

fn display(krate: Backend, path: &str) -> String {
    format!("{}{path}", krate.src_prefix())
}

/// The allowlist check over `tree`.
pub fn check_backend_submodules(
    table: &[BackendSubmodule],
    tree: &BackendTree,
    pending_ceiling: usize,
) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut listed = BTreeSet::new();
    for e in table {
        let at = display(e.krate, e.path);
        if !listed.insert((e.krate, e.path.to_string())) {
            v.push(Violation::new(&at, 0, "", "duplicate BACKEND_SUBMODULES entry"));
        }
        if e.why.trim().chars().count() < MIN_WHY_CHARS {
            v.push(Violation::new(&at, 0, e.why, "`why` must justify the entry in >= 24 characters"));
        }
        if !tree.entries.contains(&(e.krate, e.path.to_string())) {
            v.push(Violation::new(&at, 0, "", "stale BACKEND_SUBMODULES entry: the path is gone, delete the entry (and lower PENDING_CEILING for a Pending one)"));
        }
    }
    for (krate, path) in &tree.entries {
        if listed.contains(&(*krate, path.clone())) {
            continue;
        }
        if is_test_named(path) && tree.cfg_test_files.contains(&(*krate, path.clone())) {
            continue;
        }
        let reason = if is_test_named(path) {
            "test-named backend file is not declared as a `#[cfg(test)] mod` by its parent"
        } else {
            "unknown backend submodule: backends hold only rendering and platform glue. Put capability logic in a module leaf behind an extension point, or add a reviewed BACKEND_SUBMODULES entry"
        };
        v.push(Violation::new(display(*krate, path), 0, "", reason));
    }
    let pending = table
        .iter()
        .filter(|e| matches!(e.kind, SubmoduleKind::Pending { .. }))
        .count();
    if pending != pending_ceiling {
        let reason = if pending > pending_ceiling {
            format!("{pending} Pending entries exceed PENDING_CEILING {pending_ceiling}: the ceiling may only decrease")
        } else {
            format!("{pending} Pending entries are below PENDING_CEILING {pending_ceiling}: lower the ceiling in the same commit")
        };
        v.push(Violation::new("packages/tools/arch-invariants/src/placement/backend_allowlist.rs", 0, "", reason));
    }
    v
}

/// The `Pending` entry whose file or directory contains `rel` (a repository-relative path).
pub fn pending_entry_for(table: &[BackendSubmodule], rel: &str) -> Option<BackendSubmodule> {
    table.iter().copied().find(|e| {
        let full = display(e.krate, e.path);
        matches!(e.kind, SubmoduleKind::Pending { .. })
            && (rel == full || (full.ends_with('/') && rel.starts_with(&full)))
    })
}
