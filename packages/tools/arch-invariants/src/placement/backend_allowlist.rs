//! `[INV:backend-submodule-allowlist]`: every top-level `src/<name>.rs` and `src/<name>/` of every
//! `packages/backends/*` crate is listed in [`BACKEND_SUBMODULES`] with its kind and a reason.
//! Unknown entries fail, so a new backend file is a reviewed decision, never the default.
//!
//! The allowlist is top-level only: a listed directory admits any file inside it, so the crate
//! LOC ratchet bounds growth in Rendering / PlatformGlue directories. Below the top level the tree
//! is still checked file by file: every Rust file under `src/` must be reached by the module tree
//! (no orphans), and a `*_tests.rs` / `tests.rs` is test code only when rustc reaches it solely
//! through `#[cfg(test)]` modules ([`crate::rust_modules`]); otherwise it is production, counted
//! and name-checked like any file.
//!
//! Every `why` may not name a capability token. Stale entries fail; growth of the table (a new
//! row or a reclassified row) is caught by [`super::growth`].

use std::collections::BTreeSet;

use super::backend_tree::{BackendKind, BackendTree};
use super::{backend_src, why_violations};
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
const SKIA_DESKTOP: &str = "skia-desktop";
const SVG: &str = "svg";
const TUI: &str = "tui";
const WEB: &str = "web";
const WEB_RUNTIME: &str = "web-runtime";

const fn render(krate: &'static str, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::Rendering, why }
}
const fn glue(krate: &'static str, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::PlatformGlue, why }
}
const fn infra(krate: &'static str, path: &'static str, why: &'static str) -> BackendSubmodule {
    BackendSubmodule { krate, path, kind: SubmoduleKind::ExtensionInfra, why }
}

/// The allowlist. Sorted by crate, then path.
pub const BACKEND_SUBMODULES: &[BackendSubmodule] = &[
    render(HEADLESS, "commit.rs", "StoreBackend commit, diff and lifecycle of the headless renderer"),
    glue(HEADLESS, "hit_test.rs", "forwards hit-test geometry to nativeview_layout::LaidOutScene"),
    glue(HEADLESS, "interaction.rs", "forwards pseudo-state and cursor queries to LaidOutScene"),
    infra(HEADLESS, "lib.rs", "crate root: the generic headless StoreBackend over any layout engine"),
    glue(HEADLESS, "semantics.rs", "exposes the live SemanticTree through the scene style cascade"),
    infra(SKIA, "frame_hook.rs", "CompositorFrameHook paint-override adapter onto the shared frame clock"),
    render(SKIA, "gpu/", "Metal, Vulkan, D3D12 and Ganesh presenters with context-loss handling"),
    glue(SKIA, "hit_test.rs", "thin hit-test delegate to nativeview_layout::LaidOutScene geometry"),
    infra(SKIA, "lib.rs", "crate root: module tree, renderer API and SkiaTableSystem wiring"),
    render(SKIA, "pixel_buffer.rs", "pixel buffer read back from Skia surfaces for presenters and tests"),
    render(SKIA, "retained/", "retained compositor: layer sync, damage tracking and replay"),
    glue(SKIA, "scroll.rs", "scroll offsets as thin delegates to LaidOutScene scroll geometry"),
    glue(SKIA, "scroll_physics.rs", "momentum and overscroll stepping for the Skia scroll containers"),
    infra(SKIA, "table_system/", "SkiaTableSystem: the paint seam module leaves register into"),
    render(SKIA, "text/", "SkiaBackend focus and edit-host glue re-exporting nativeview-text"),
    glue(SKIA_DESKTOP, "a11y.rs", "injectable semantic tree bridge trait for desktop hosts"),
    glue(SKIA_DESKTOP, "app/", "desktop app adapters, frame/event dispatch and staged hot-reload slots"),
    infra(SKIA_DESKTOP, "debug_overlay.rs", "injectable debug overlay hook seam for desktop sessions"),
    glue(SKIA_DESKTOP, "drag/", "desktop pointer drag-and-drop hit routing and OS file-drop glue"),
    glue(SKIA_DESKTOP, "host/", "DesktopWindowHost, SurfaceWindow lifecycle, event loop and host bridge seams"),
    glue(SKIA_DESKTOP, "input/", "desktop pointer/focus coordination, IME sync and generic edit-host dispatch"),
    glue(SKIA_DESKTOP, "key/", "desktop keycode translation, shortcut dispatch and keydown routing"),
    infra(SKIA_DESKTOP, "lib.rs", "crate root: DesktopSession, DesktopWindowHost and host bridge seams"),
    glue(SKIA_DESKTOP, "macos_bundle.rs", "macOS app bundle activation and main-menu bootstrap glue"),
    glue(SKIA_DESKTOP, "pointer/", "winit pointer press, move, hover, capture and cursor dispatch"),
    glue(SKIA_DESKTOP, "scroll/", "winit scroll input translation and vsync momentum scroll stepping"),
    render(SKIA_DESKTOP, "session/", "DesktopSession lifecycle, viewport sizing, GPU binding and rasterization"),
    render(SKIA_DESKTOP, "surface/", "swapchain presentation, HiDPI sizing, vsync, recovery and macOS observers"),
    render(SVG, "commit.rs", "StoreBackend commit, layout sync and lifecycle of the vector export renderer"),
    infra(SVG, "lib.rs", "crate root: standalone vector document StoreBackend and extension wiring"),
    render(SVG, "paint/", "deduplicated vector ReplaySink, scope stack, gradients, shadows and filter graphs"),
    infra(SVG, "table_system/", "table-system plugin extension point and RetainedTableRegistry-backed registry"),
    render(TUI, "cell/", "double-buffered fixed-size terminal cell grid, grapheme arena and diff iterator"),
    render(TUI, "color.rs", "terminal color depth detection, alpha blending and RGB palette quantization"),
    render(TUI, "flush/", "zero-allocation ANSI escape flusher with synchronized output and cursor tracking"),
    infra(TUI, "lib.rs", "crate root: TuiBackend StoreBackend over LaidOutScene and CompositorScene"),
    render(TUI, "paint/", "cell-grid ReplaySink and box-drawing border renderer over CompositorScene"),
    render(TUI, "raster/", "multi-protocol pixel presenter supporting Kitty placeholders, iTerm2, Sixel and Unicode blocks"),
    infra(TUI, "table_system/", "TuiTableSystem plugin extension point, TuiPainter, and RetainedTableRegistry-backed TuiTableRegistry"),
    glue(TUI, "terminal/", "VT input decoder, cross-platform TTY driver and DA1 capability probe"),
    render(TUI, "text/", "cell-grid TextMeasurer, Unicode width helpers and shared line breaker"),
    render(TUI, "units.rs", "U1 logical-point to terminal-cell cumulative snapping and border metrics"),
    glue(WEB, "aria.rs", "emits ARIA attributes for SSR and the live DOM without optional modules"),
    infra(WEB, "caps.rs", "browser feature bitset probed once per document, read by the renderer and module leaves"),
    render(WEB, "css/", "CSS emission, stylesheets, responsive rules and state rule builders for SSR and live DOM"),
    glue(WEB, "document_host/", "per-document stylesheet cascade, key routing, id scoping and typed byte channels"),
    glue(WEB, "events/", "DOM event mapping, key routing, drag/pointer listeners and pre-hydration replay"),
    render(WEB, "html.rs", "HTML escaping and serialization shared by SSR and the table systems"),
    glue(WEB, "hydrate/", "positional SSR hydration adopting server-rendered DOM into the live store"),
    infra(WEB, "lib.rs", "crate root: WebStoreRenderer and the WebTableSystem wiring"),
    glue(WEB, "overlay_anchor/", "CSS anchor positioning with a cross-browser fallback"),
    render(WEB, "sanitize.rs", "sanitizes URLs, custom tags and attributes before emission"),
    glue(WEB, "snapshot/", "instant snapshot and state restore of the live document"),
    render(WEB, "ssr/", "server-side rendering, streaming shells, static generation and variants"),
    infra(WEB, "table/", "WebTableSystem registry, commit context and SSR seam module leaves register into"),
    glue(WEB, "wasm/", "wasm32 live DOM reconciliation, moves, focus recovery, microtasks and scroll sync"),
    glue(WEB_RUNTIME, "crash.rs", "one process-wide panic hook and the recorders the browser error events report to"),
    infra(WEB_RUNTIME, "host/", "Direct-FFI host environment state, async slot slab and wasm32 event drain"),
    infra(WEB_RUNTIME, "lib.rs", "crate root: WebAppSession, WebSurfaceController and web runtime seams"),
    glue(WEB_RUNTIME, "multi_window.rs", "multi-surface browser popup specification and WindowManager host"),
    glue(WEB_RUNTIME, "pairing.rs", "NvWireFrame v2 pairing state machine and remote frame session"),
    infra(WEB_RUNTIME, "session/", "cross-target WebAppSession, WebSessionApp seam, host bridge and hot reload"),
    glue(WEB_RUNTIME, "wake/", "bounded async task wake scheduler with microtask/macrotask yielding"),
    glue(WEB_RUNTIME, "wasm/", "wasm32 multi-surface registry, controllers, popups, snapshots, pairing and SSR"),
];

fn display(krate: &str, path: &str) -> String {
    format!("{}{path}", backend_src(krate))
}

fn is_test_named(path: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    let leaf = trimmed.rsplit('/').next().unwrap_or(trimmed);
    leaf == "tests.rs" || leaf.ends_with("_tests.rs") || leaf == "tests" || leaf.ends_with("_tests")
}

/// True when `(krate, path)` (either a top-level `.rs` file or a top-level `dir/`) consists solely
/// of `RustFileKind::Test` files reached exclusively through `#[cfg(test)]` modules, with no
/// non-`.rs` assets in the directory.
fn is_test_only_entry(tree: &BackendTree, krate: &str, path: &str, at: &str) -> bool {
    if path.ends_with('/') {
        if tree.non_rs_dirs.contains(&(krate.to_string(), path.to_string())) {
            return false;
        }
        let mut found = false;
        for (rel, f) in &tree.files {
            if rel.starts_with(at) {
                if f.kind != RustFileKind::Test {
                    return false;
                }
                found = true;
            }
        }
        found
    } else {
        tree.files.get(at).is_some_and(|f| f.kind == RustFileKind::Test)
    }
}

/// The allowlist check over `tree`; `tokens` are the capability tokens a `why` may not name.
pub fn check_backend_submodules(table: &[BackendSubmodule], tree: &BackendTree, tokens: &[Vec<String>]) -> Vec<Violation> {
    let mut v = Vec::new();
    let mut listed = BTreeSet::new();
    for e in table {
        let at = display(e.krate, e.path);
        if !listed.insert((e.krate.to_string(), e.path.to_string())) {
            v.push(Violation::new(&at, 0, "", "duplicate BACKEND_SUBMODULES entry"));
        }
        v.extend(why_violations(&at, e.path, e.why, Some(tokens)));
        if tree.kind_of(e.krate) == Some(BackendKind::Native) {
            v.push(Violation::new(
                &at,
                0,
                "",
                "BACKEND_SUBMODULES tracks Rust backends only; native backends are tracked by BACKEND_PROD_LOC",
            ));
        } else if !tree.entries.contains(&(e.krate.to_string(), e.path.to_string())) {
            v.push(Violation::new(&at, 0, "", "stale BACKEND_SUBMODULES entry: the path is gone, delete the entry"));
        }
    }
    for (krate, path) in &tree.entries {
        if listed.contains(&(krate.clone(), path.clone())) {
            continue;
        }
        let at = display(krate, path);
        if is_test_only_entry(tree, krate, path, &at) {
            continue;
        }
        let has_non_rs = path.ends_with('/')
            && tree.non_rs_dirs.contains(&(krate.clone(), path.clone()));
        let reason = if is_test_named(path) && !has_non_rs {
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
