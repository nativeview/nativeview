//! Guard for `[INV:shape-single-source-geometry]`: every backend paints and hit-tests
//! `Visual::border_shape` and `Visual::clip_path` (`nv.res.box_shape`) through the single Rust
//! geometry kernel in `nativeview_engine::shape`: Skia and Web call `emit_box_shape` /
//! `emit_box_shape_view` directly, every native host goes through the stateless
//! `nv_box_shape_resolve` / `nv_box_shape_contains_point` C ABI (C++ `nv/host/box_shape.hpp`, Swift
//! `NvBoxShape`, JVM `BoxShapeNative`, Dart `NvBoxShapeResolver`). Tokens are matched on
//! comment-free code, and every `packages/backends/*` directory is either covered or exempt with a
//! reason. Production sources never bring back the deleted `ClipShape` / `nv.res.clip_path`
//! resource and never hardcode the `nv.res.box_shape` kind as a hex literal.

use std::collections::BTreeSet;

use nativeview_hash::Key64;

use super::svg::{check_unit_coverage, unit_dir_of, Required};
use crate::source_lexer::{strip_path, Strip};
use crate::{is_self_invariant_file, RepoIndex, Violation};
use crate::is_ident_char;

/// Resource kind of `nv.res.box_shape`; hosts take it from generated constants or `Key64::of`.
pub const BOX_SHAPE_KIND: Key64 = Key64::of("nv.res.box_shape");

/// Language bindings of the stateless `nv_box_shape_*` C ABI and its Rust implementation.
pub const KERNEL_BINDINGS: &[Required] = &[
    Required {
        file: "packages/core/runtime/src/c_api/box_shape.rs",
        tokens: &["emit_box_shape_view(", "box_shape_view_contains_point"],
    },
    Required {
        file: "packages/core/host-cxx/include/nv/host/box_shape.hpp",
        tokens: &["nv_box_shape_resolve(", "nv_box_shape_contains_point("],
    },
    Required {
        file: "packages/core/host-swift/Sources/NativeViewHostAbi/BoxShape.swift",
        tokens: &["dlsym(handle, \"nv_box_shape_resolve\")", "dlsym(handle, \"nv_box_shape_contains_point\")"],
    },
    Required {
        file: "packages/core/host-java/jni/BoxShape.cpp",
        tokens: &["nv_box_shape_resolve(", "nv_box_shape_contains_point("],
    },
    Required {
        file: "packages/core/host-dart/lib/src/runtime/api.dart",
        tokens: &["nv_box_shape_resolve", "nv_box_shape_contains_point"],
    },
];

/// Backend call sites: each backend resolves paths and hit-tests through the shared kernel.
pub const KERNEL_SITES: &[Required] = &[
    Required { file: "packages/backends/skia/src/gpu/skia/shapes.rs", tokens: &["emit_box_shape("] },
    Required { file: "packages/backends/svg/src/paint/writer.rs", tokens: &["emit_box_shape("] },
    Required {
        file: "packages/backends/web/src/css/box_shape/path.rs",
        tokens: &["emit_box_shape(", "emit_box_shape_view("],
    },
    Required {
        file: "packages/backends/apple/scene/ShapeSupport.mm",
        tokens: &["nv/host/box_shape.hpp", "nv::host::resolve_box_shape("],
    },
    Required {
        file: "packages/backends/apple/scene/MaskSupport.mm",
        tokens: &["nv/host/box_shape.hpp", "nv::host::box_shape_contains_point("],
    },
    Required {
        file: "packages/backends/watchos/Sources/NativeViewWatchOS/Scene/ShapePaint.swift",
        tokens: &["NvBoxShape.resolve("],
    },
    Required {
        file: "packages/backends/watchos/Sources/NativeViewWatchOS/Scene/Store.swift",
        tokens: &["NvBoxShape.containsPoint("],
    },
    Required {
        file: "packages/backends/android/src/main/java/io/github/nativeview/android/internal/NvBoxContour.java",
        tokens: &["BoxShapeNative.resolveScaled("],
    },
    Required {
        file: "packages/backends/android/src/main/java/io/github/nativeview/android/internal/NvBoxOutline.java",
        tokens: &["BoxShapeNative.containsPointScaled("],
    },
    Required {
        file: "packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/NvBoxPaint.kt",
        tokens: &["NvBoxPainter()", "NvBoxOutline.of("],
    },
    Required {
        file: "packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/NvClipShapes.kt",
        tokens: &["BoxShapeNative.containsPointScaled("],
    },
    Required {
        file: "packages/backends/flutter/lib/src/scene_effects.dart",
        tokens: &["NvBoxShapeResolver", "resolver.resolve("],
    },
    Required {
        file: "packages/backends/flutter/lib/src/scene_tree.dart",
        tokens: &["NvBoxShapeResolver", "resolver.containsPoint("],
    },
    Required {
        file: "packages/backends/gtk/ClipFade.cpp",
        tokens: &["nv/host/box_shape.hpp", "host::resolve_box_shape(", "host::box_shape_contains_point("],
    },
    Required { file: "packages/backends/qt/Paint.cpp", tokens: &["host::resolve_box_shape("] },
    Required { file: "packages/backends/qt/QuickInput.cpp", tokens: &["host::box_shape_contains_point("] },
    Required { file: "packages/backends/qt/CustomWidgets.cpp", tokens: &["host::box_shape_contains_point("] },
    Required {
        file: "packages/backends/windows/include/nv/windows/d2d_internal.hpp",
        tokens: &["nv/host/box_shape.hpp", "host::resolve_box_shape("],
    },
    Required { file: "packages/backends/windows/VisualTree.cpp", tokens: &["host::box_shape_contains_point("] },
];

/// `packages/backends/*` directories that paint no box shape themselves, and why.
pub const EXEMPT_BACKENDS: &[(&str, &str)] = &[
    ("headless", "headless store backend: no painter or hit-tester; layout hit-testing uses `point_in_box_shape` in `nativeview-layout`"),
    ("skia-desktop", "Rust Skia desktop windowing runtime: delegates painting to `packages/backends/skia` (`emit_box_shape`)"),
    ("tui", "terminal cell-grid backend: approximates box shapes to axis-aligned cell bounds via ReplaySink; layout hit-testing uses `point_in_box_shape` in `nativeview-layout`"),
    ("web-runtime", "Rust WASM browser runtime: delegates CSS emission to `packages/backends/web` (`emit_box_shape` / `emit_box_shape_view`)"),
];

/// Identifiers of the deleted clip-path resource that must never return (whole-word match).
pub const LEGACY_WORDS: &[&str] = &["ClipShape", "ClipShapeRes", "ClipShapeView", "NV_RES_CLIP_PATH", "kClipPathKind"];

/// Substrings of the deleted clip-path resource kind.
pub const LEGACY_SUBSTRINGS: &[&str] = &["nv.res.clip_path"];

/// Source roots whose production files the legacy and hex-literal scans cover.
const SCAN_ROOTS: &[&str] = &["packages", "hosts", "examples", "cxx"];

pub fn check_shape_single_source_geometry(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = check_sources(|file| idx.read_text(file), &idx.dirs_in("packages/backends"));
    let files: Vec<String> = SCAN_ROOTS
        .iter()
        .flat_map(|root| idx.files_under(root))
        .filter(|rel| idx.is_production_source(rel) && !is_self_invariant_file(rel))
        .collect();
    for rel in &files {
        if let Some(text) = idx.read_text_arc(rel) {
            out.extend(scan_file(rel, &text));
        }
    }
    out
}

/// The kernel coverage guard over any source reader and `packages/backends/*` directory names (so
/// tests can feed doctored sources).
pub fn check_sources(read: impl Fn(&str) -> Option<String>, backend_dirs: &[String]) -> Vec<Violation> {
    check_sources_with_tables(read, KERNEL_BINDINGS, KERNEL_SITES, backend_dirs, EXEMPT_BACKENDS)
}

/// Fully parameterized kernel coverage guard.
pub fn check_sources_with_tables(
    read: impl Fn(&str) -> Option<String>,
    bindings: &[Required],
    sites: &[Required],
    backend_dirs: &[String],
    exempt_backends: &[(&str, &str)],
) -> Vec<Violation> {
    let mut out = Vec::new();
    for (r, what) in bindings
        .iter()
        .map(|r| (r, "nv_box_shape_* kernel binding"))
        .chain(sites.iter().map(|r| (r, "BoxShape kernel call site")))
    {
        let Some(src) = read(r.file) else {
            out.push(Violation::new(r.file, 0, "", format!("missing {what}")));
            continue;
        };
        let code = strip_path(r.file, &src, Strip::Comments).unwrap_or(src);
        for token in r.tokens.iter().filter(|t| !code.contains(**t)) {
            out.push(Violation::new(r.file, 0, *token, format!("{what} must contain `{token}` in code (not a comment)")));
        }
    }
    let covered: BTreeSet<String> = sites
        .iter()
        .filter_map(|r| unit_dir_of(r.file))
        .filter(|unit| unit.starts_with("packages/backends/"))
        .collect();
    check_unit_coverage(
        "packages/backends/",
        "backend",
        "resolves BoxShape through the shared geometry kernel",
        backend_dirs,
        &covered,
        exempt_backends,
        "EXEMPT_BACKENDS",
        &mut out,
    );
    out
}

/// Legacy clip-path identifiers and hardcoded `nv.res.box_shape` hex literals in one file.
pub fn scan_file(rel: &str, text: &str) -> Vec<Violation> {
    let kind = BOX_SHAPE_KIND.0;
    let hex = [
        (format!("0x{kind:016x}"), "64-bit"),
        (format!("0x{:08x}", BOX_SHAPE_KIND.hi()), "high 32-bit half"),
        (format!("0x{:08x}", BOX_SHAPE_KIND.lo()), "low 32-bit half"),
    ];
    let mut out = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        if let Some(word) = LEGACY_WORDS.iter().find(|w| contains_word(line, w)) {
            out.push(Violation::new(rel, line_no + 1, line, format!("deleted legacy clip-path type `{word}`: use `BoxShapeRes` (`nv.res.box_shape`)")));
        }
        if let Some(sub) = LEGACY_SUBSTRINGS.iter().find(|s| line.contains(**s)) {
            out.push(Violation::new(rel, line_no + 1, line, format!("deleted legacy resource kind `{sub}`: use `nv.res.box_shape`")));
        }
        if !line.contains(['x', 'X']) {
            continue;
        }
        #[expect(clippy::disallowed_methods, reason = "cold repo-scan guard, not a runtime path")]
        let norm: String = line.to_ascii_lowercase().chars().filter(|c| *c != '_' && *c != '\'').collect();
        if let Some((_, what)) = hex.iter().find(|(h, _)| contains_hex(&norm, h)) {
            out.push(Violation::new(
                rel,
                line_no + 1,
                line,
                format!("hardcoded {what} of `Key64::of(\"nv.res.box_shape\")`: use the generated kind constant or `Key64::of`"),
            ));
        }
    }
    out
}

/// `word` occurs in `line` with no identifier character on either side.
fn contains_word(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(at, _)| {
        let before = line[..at].chars().next_back().is_none_or(|c| !is_ident_char(c));
        let after = line[at + word.len()..].chars().next().is_none_or(|c| !is_ident_char(c));
        before && after
    })
}

/// `hex` (`0x…`, lowercase) occurs in `line` and is not the prefix of a longer hex literal.
fn contains_hex(line: &str, hex: &str) -> bool {
    line.match_indices(hex).any(|(at, _)| {
        let before = line[..at].chars().next_back().is_none_or(|c| !is_ident_char(c));
        let after = line[at + hex.len()..].chars().next().is_none_or(|c| !c.is_ascii_hexdigit());
        before && after
    })
}
