//! `[INV:backend-submodule-allowlist]`: every top-level `src/<name>.rs` and `src/<name>/` of every
//! `packages/backends/*` crate is listed in [`BACKEND_SUBMODULES`] with its kind and a reason.
//! Unknown entries fail, so a new backend file is a reviewed decision, never the default.
//!
//! The allowlist is top-level only: a listed directory admits any file inside it, so the crate
//! LOC ratchet bounds growth in Rendering / PlatformGlue directories, and every
//! [`SubmoduleKind::Pending`] entry (file or directory) carries its own production-LOC ceiling,
//! so code that is about to move out cannot grow meanwhile. Below the top level the tree is still
//! checked file by file: every Rust file under `src/` must be reached by the module tree (no
//! orphans), and a `*_tests.rs` / `tests.rs` is test code only when rustc reaches it solely
//! through `#[cfg(test)]` modules ([`crate::rust_modules`]); otherwise it is production, counted
//! and name-checked like any file.
//!
//! A non-Pending `why` may not name a capability token. Stale entries fail; growth of the table
//! (a new row, a reclassified row, a raised Pending ceiling) is caught by [`super::growth`].

use std::collections::BTreeSet;

use super::backend_tree::{under, BackendTree};
use super::loc_ratchet::ceiling_violation;
use super::{backend_src, why_violations, Slice};
use crate::rust_modules::RustFileKind;
use crate::Violation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmoduleKind {
    /// Turns the scene into pixels, DOM or HTML.
    Rendering,
    /// Binds the scene to one platform's event, DOM or OS APIs.
    PlatformGlue,
    /// A seam modules plug into (`SkiaTableSystem`, `WebTableSystem`, crate roots).
    ExtensionInfra,
    /// Policy or tooling the plan moves to `target` in `slice`; `loc` caps its production LOC.
    Pending { slice: Slice, target: &'static str, loc: usize },
}

#[derive(Clone, Copy, Debug)]
pub struct BackendSubmodule {
    /// Directory name under `packages/backends/`.
    pub krate: &'static str,
    /// `name.rs` for a file, `name/` for a directory, relative to the crate's `src/`.
    pub path: &'static str,
    pub kind: SubmoduleKind,
    pub why: &'static str,
}

const HEADLESS: &str = "headless";
const SKIA: &str = "skia";
const WEB: &str = "web";

const fn render(krate: &'static str, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::Rendering, why }
}
const fn glue(krate: &'static str, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::PlatformGlue, why }
}
const fn infra(krate: &'static str, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::ExtensionInfra, why }
}
const fn pending(
    krate: &'static str,
    path: &'static str,
    slice: Slice,
    target: &'static str,
    loc: usize,
    why: &'static str,
) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::Pending { slice, target, loc }, why }
}

/// How far below its ceiling a Pending entry may shrink before the ceiling must follow.
pub const PENDING_LOC_SLACK: usize = 25;

/// The allowlist. Sorted by crate, then path.
pub const BACKEND_SUBMODULES: &[BackendSubmodule] = &[
    render(HEADLESS, "commit.rs", "StoreBackend commit, diff and lifecycle of the headless renderer"),
    glue(HEADLESS, "hit_test.rs", "forwards hit-test geometry to nve_layout::LaidOutScene"),
    glue(HEADLESS, "interaction.rs", "forwards pseudo-state and cursor queries to LaidOutScene"),
    infra(HEADLESS, "lib.rs", "crate root: the generic headless StoreBackend over any layout engine"),
    glue(HEADLESS, "semantics.rs", "exposes the live SemanticTree through the scene style cascade"),
    render(SKIA, "display_list.rs", "builds the flat display list the Skia raster and GPU paths replay"),
    pending(SKIA, "focus.rs", Slice::S12, "nve-engine::editing", 416, "caret, selection and IME state are editing policy, not rendering"),
    render(SKIA, "font.rs", "embedded bitmap fallback font for headless text rendering"),
    pending(SKIA, "frame_hook.rs", Slice::S6, "nve-runtime::ext::frame", 302, "frame clock participants belong to the runtime, skia keeps an adapter"),
    render(SKIA, "gpu/", "Metal, Vulkan, D3D12 and Ganesh presenters with context-loss handling"),
    glue(SKIA, "hit_test.rs", "thin hit-test delegate to nve_layout::LaidOutScene geometry"),
    pending(SKIA, "image_cache/", Slice::S7, "nve-resources", 3429, "image cache state machine and decoders are shared policy for every host"),
    pending(SKIA, "inspector.rs", Slice::S10, "packages/modules/inspector/skia", 410, "the layout inspector is an optional capability behind PaintLayer"),
    pending(SKIA, "inspector_build.rs", Slice::S10, "packages/modules/inspector/skia", 387, "inspector tree building moves with the inspector module"),
    pending(SKIA, "interaction.rs", Slice::S11, "nve-layout::interaction", 170, "pseudo-state and capture ownership are platform-agnostic layout state"),
    infra(SKIA, "lib.rs", "crate root: module tree, renderer API and SkiaTableSystem wiring"),
    render(SKIA, "paint_op.rs", "flat paint operations shared by the software and GPU paths"),
    render(SKIA, "pixel_buffer.rs", "pixel image read back from Skia surfaces for presenters and tests"),
    render(SKIA, "retained/", "retained compositor: layer sync, damage tracking and replay"),
    glue(SKIA, "scroll.rs", "scroll offsets as thin delegates to LaidOutScene scroll geometry"),
    glue(SKIA, "scroll_physics.rs", "momentum and overscroll stepping for the Skia scroll containers"),
    pending(SKIA, "slab_lru.rs", Slice::S7, "nve-store::lru", 498, "a generic slab LRU container used by gpu, text and image caches"),
    infra(SKIA, "table_system.rs", "SkiaTableSystem: the paint seam module leaves register into"),
    render(SKIA, "text.rs", "text run painting and decoration emission for the display list"),
    pending(SKIA, "text_bidi.rs", Slice::S12, "nve-engine::editing", 326, "BiDi caret navigation is editing policy over a TextGeometry trait"),
    render(SKIA, "text_cache.rs", "text shaping cache keys, entries and the shared layout_text helper"),
    pending(SKIA, "text_grapheme.rs", Slice::S12, "nve-engine::editing", 132, "grapheme caret stepping is editing policy over a TextGeometry trait"),
    render(SKIA, "text_input.rs", "TextInput display-list emission: placeholder, masking, caret paint"),
    render(SKIA, "text_paragraph/", "cosmic-text paragraph shaping and line layout glue"),
    glue(WEB, "aria.rs", "emits ARIA attributes for SSR and the live DOM without optional modules"),
    render(WEB, "css/", "CSS emission for the core visual and layout tables"),
    render(WEB, "css.rs", "CSS module root: declaration builders shared by SSR and live DOM"),
    glue(WEB, "document_host/", "per-document stylesheet cascade, key routing, id scoping and typed byte channels"),
    glue(WEB, "dom_move.rs", "state-preserving DOM moves through ParentNode.moveBefore"),
    glue(WEB, "drag_dom.rs", "DOM drag-and-drop listeners attached lazily per drag node"),
    glue(WEB, "drag_dom_targets.rs", "DOM drop-target hit resolution for the drag listeners"),
    pending(WEB, "drag_state.rs", Slice::S9, "nve-engine::drag", 339, "drag accept mask and enter/leave diffing are platform-agnostic policy"),
    glue(WEB, "event_replay.rs", "pre-hydration event capture and atomic replay into the runtime"),
    glue(WEB, "events.rs", "maps DOM events onto validated engine interaction events"),
    glue(WEB, "events_dom.rs", "wasm32 DOM event listener registration and dispatch"),
    glue(WEB, "focus_recovery.rs", "applies nve_engine focus recovery results to the live DOM"),
    render(WEB, "html.rs", "HTML escaping and serialization shared by SSR and the table systems"),
    glue(WEB, "hydrate.rs", "hydration entry: adopts server-rendered DOM into the live store"),
    glue(WEB, "hydrate_native.rs", "native-side hydration planning used by SSR round-trip tests"),
    glue(WEB, "hydrate_native_parse.rs", "arena-backed HTML and declarative shadow DOM parser for hydration"),
    glue(WEB, "hydrate_wasm.rs", "wasm32 hydration against the live document"),
    glue(WEB, "input_attrs.rs", "DOM input attribute sync with the IME composition guard"),
    pending(WEB, "inspector.rs", Slice::S10, "packages/modules/inspector/web", 273, "the layout inspector is an optional capability behind DomOverlayLayer"),
    pending(WEB, "inspector_dom.rs", Slice::S10, "packages/modules/inspector/web", 561, "inspector DOM overlay moves with the inspector module"),
    pending(WEB, "inspector_dom_view.rs", Slice::S10, "packages/modules/inspector/web", 583, "inspector DOM view moves with the inspector module"),
    glue(WEB, "key_events.rs", "DOM keydown listener and preventDefault guard around the generic nve-engine key hooks"),
    render(WEB, "layout_ext_css.rs", "CSS emission and structural hashing for layout extensions"),
    infra(WEB, "lib.rs", "crate root: WebStoreRenderer and the WebTableSystem wiring"),
    render(WEB, "media_css.rs", "@media and @container rule emission for responsive styles"),
    glue(WEB, "microtask.rs", "re-entrant-safe browser microtask queue for DOM flushes"),
    glue(WEB, "native_events.rs", "bridges plugin-declared native DOM events into the runtime"),
    glue(WEB, "overlay_anchor.rs", "CSS anchor positioning with a cross-browser fallback"),
    render(WEB, "patch_css.rs", "CSS declaration emission for table-generic row patches"),
    glue(WEB, "pointer_dom.rs", "DOM pointer listeners and target-local coordinate reads"),
    render(WEB, "sanitize.rs", "sanitizes URLs, custom tags and attributes before emission"),
    glue(WEB, "scroll_dom.rs", "DOM scroll listeners and scroll offset synchronization"),
    glue(WEB, "snapshot.rs", "instant snapshot and state restore of the live document"),
    render(WEB, "ssg.rs", "static site generation over the SSR renderer"),
    render(WEB, "ssr.rs", "server-side rendering of the store to HTML"),
    render(WEB, "ssr_stream.rs", "streaming SSR chunk emission"),
    render(WEB, "ssr_variants.rs", "appearance variants emitted by static SSR"),
    render(WEB, "state_css.rs", "pseudo-state rule emission (:hover, :focus-visible, ...)"),
    render(WEB, "streaming.rs", "declarative shadow DOM slot streaming and live updates"),
    render(WEB, "stylesheet.rs", "stylesheet assembly and rule deduplication"),
    glue(WEB, "stylesheet_wasm.rs", "mounts and flushes constructable stylesheets on wasm32"),
    infra(WEB, "table_system.rs", "WebTableSystem: the DOM seam module leaves register into"),
    infra(WEB, "table_system_ctx.rs", "per-commit context handed to WebTableSystem hooks"),
    infra(WEB, "table_system_registry.rs", "ordered WebTableSystem registry and tag resolution"),
    infra(WEB, "table_system_ssr.rs", "SSR rendering path of the WebTableSystem registry"),
    glue(WEB, "visual_viewport.rs", "visualViewport soft-keyboard inset tracking"),
    glue(WEB, "wasm_dom.rs", "wasm32 DOM reconciliation of store commits"),
    glue(WEB, "wasm_dom_anchors.rs", "wasm32 overlay anchor-target ownership reconciliation"),
    glue(WEB, "wasm_dom_inline.rs", "wasm32 inline paragraph text node reconciliation"),
];

fn display(krate: &str, path: &str) -> String {
    format!("{}{path}", backend_src(krate))
}

fn is_test_named(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    file == "tests.rs" || file.ends_with("_tests.rs")
}

/// The allowlist check over `tree`; `tokens` are the capability tokens a non-Pending `why` may
/// not name.
pub fn check_backend_submodules(table: &[BackendSubmodule], tree: &BackendTree, tokens: &[Vec<String>]) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut listed = BTreeSet::new();
    for e in table {
        let at = display(e.krate, e.path);
        if !listed.insert((e.krate.to_string(), e.path.to_string())) {
            v.push(Violation::new(&at, 0, "", "duplicate BACKEND_SUBMODULES entry"));
        }
        let pending = matches!(e.kind, SubmoduleKind::Pending { .. });
        v.extend(why_violations(&at, e.path, e.why, (!pending).then_some(tokens)));
        if !tree.entries.contains(&(e.krate.to_string(), e.path.to_string())) {
            v.push(Violation::new(&at, 0, "", "stale BACKEND_SUBMODULES entry: the path is gone, delete the entry"));
        } else if let SubmoduleKind::Pending { loc: ceiling, .. } = e.kind {
            let loc = tree.production_loc_under(&at);
            v.extend(ceiling_violation(&at, loc, ceiling, PENDING_LOC_SLACK, "this Pending BACKEND_SUBMODULES entry's loc"));
        }
    }
    for (krate, path) in &tree.entries {
        if listed.contains(&(krate.clone(), path.clone())) {
            continue;
        }
        let at = display(krate, path);
        if is_test_named(path) && tree.files.get(&at).is_some_and(|f| f.kind == RustFileKind::Test) {
            continue;
        }
        let reason = if is_test_named(path) {
            "test-named backend file is production: rustc reaches it through a module that is not `#[cfg(test)]`"
        } else {
            "unknown backend submodule: backends hold only rendering and platform glue. Put capability logic in a module leaf behind an extension point, or add a reviewed BACKEND_SUBMODULES entry"
        };
        v.push(Violation::new(at, 0, "", reason));
    }
    for (rel, f) in &tree.files {
        if f.kind == RustFileKind::Unreached {
            v.push(Violation::new(rel, 0, "", "backend Rust file no `mod` declaration reaches: delete it or declare it, so the guards see what rustc compiles"));
        }
    }
    v
}

/// The `Pending` entry whose file or directory contains `rel` (a repository-relative path).
pub fn pending_entry_for(table: &[BackendSubmodule], rel: &str) -> Option<BackendSubmodule> {
    table
        .iter()
        .copied()
        .find(|e| matches!(e.kind, SubmoduleKind::Pending { .. }) && under(rel, &display(e.krate, e.path)))
}
