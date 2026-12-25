//! Guard for `[INV:svg-native-every-host]`: every native platform host and extracted native backend
//! draws `nv.svg` with its platform's own vector path API (never a hand-written rasterizer),
//! replaying the codegen-generated `nv.res.svg_picture` reader, and really calls it: the
//! reconciler binds the `nv.svg` table and the paint pass calls the renderer. Tokens are matched
//! on comment-free code, and every `hosts/*` and `packages/backends/*` directory is either covered
//! or exempt with a reason.

use std::collections::BTreeSet;

use crate::source_lexer::{strip_path, Strip};
use crate::{RepoIndex, Violation};

/// A file and the tokens its comment-free code must contain.
pub struct Required {
    pub file: &'static str,
    pub tokens: &'static [&'static str],
}

/// Native renderers: platform path API, fill rule, and generated-reader tokens.
pub const RENDERERS: &[Required] = &[
    Required {
        file: "packages/modules/svg/apple/Sources/NativeViewSvgAppleCore/core.mm",
        tokens: &[
            "CGContextAddQuadCurveToPoint",
            "CGContextAddCurveToPoint",
            "kCGPathEOFill",
            "CGContextDrawPath",
            "nv_apple_cg_svg_render_bytes",
        ],
    },
    Required {
        file: "packages/modules/svg/apple/Plugin.mm",
        tokens: &["svg::validated_header", "nv_apple_cg_svg_render_bytes"],
    },
    Required {
        file: "packages/modules/svg/watchos/Sources/NativeViewSvgWatchOS/PictureRenderer.swift",
        tokens: &["NvSvgPicture.validate", "withCGContext", "nv_apple_cg_svg_render_bytes"],
    },
    Required {
        file: "packages/modules/svg/android/src/main/java/io/github/nativeview/modules/svg/NvSvgAndroidComponent.java",
        tokens: &["path.quadTo", "path.cubicTo", "Path.FillType.EVEN_ODD", "SvgPicture.draw", "NvSvgTables.Svg.KEY"],
    },
    Required {
        file: "packages/modules/svg/compose/src/main/kotlin/io/github/nativeview/modules/svg/compose/NvSvgPainter.kt",
        tokens: &["quadraticTo", "cubicTo", "PathFillType.EvenOdd", "clipRect(", "SvgPicture.draw"],
    },
    Required {
        file: "packages/modules/svg/flutter/lib/src/picture_painter.dart",
        tokens: &["quadraticBezierTo", "cubicTo", "PathFillType.evenOdd", "NvSvgPicture.streamValidated"],
    },
    Required {
        file: "packages/modules/svg/gtk/Core.cpp",
        tokens: &["cairo_curve_to", "CAIRO_FILL_RULE_EVEN_ODD", "svg::draw_picture"],
    },
    Required {
        file: "packages/modules/svg/qt/Core.cpp",
        tokens: &["QPainterPath", "quadTo", "Qt::OddEvenFill", "svg::draw_picture"],
    },
    Required {
        file: "packages/modules/svg/skia/src/record.rs",
        tokens: &[
            "PathBuilder",
            "quad_to",
            "cubic_to",
            "PathFillType::EvenOdd",
            "canvas.draw_path",
            "PictureRecorder",
        ],
    },
    Required {
        file: "packages/modules/svg/svg/src/lib.rs",
        tokens: &[
            "write_svg_defs_with_prefix_into",
            "write_svg_body_with_prefix_into",
            "view_box_transform",
        ],
    },
    Required {
        file: "packages/modules/svg/tui/src/record.rs",
        tokens: &[
            "PathBuilder",
            "quad_to",
            "cubic_to",
            "paint_svg_path(",
            "visit_ops",
        ],
    },
    Required {
        file: "packages/modules/svg/tui/src/paint.rs",
        tokens: &["FillRule::EvenOdd", "target.fill_path(", "target.stroke_path("],
    },
    Required {
        file: "packages/modules/svg/windows/D2D.cpp",
        tokens: &["ID2D1PathGeometry", "AddQuadraticBezier", "D2D1_FILL_MODE_ALTERNATE", "svg::record_picture"],
    },
];

/// Shared drivers: each language replays the generated reader instead of parsing the layout.
pub const DRIVERS: &[Required] = &[
    Required {
        file: "packages/modules/svg/cxx/include/nv/svg/svg.hpp",
        tokens: &["nv/svg/nv_svg_picture.generated.hpp", "stream_validated"],
    },
    Required {
        file: "packages/modules/svg/cxx/include/nv/svg/paint_state.hpp",
        tokens: &["NV_TABLE_SVG_PICTURE", "NV_TABLE_SVG_TINT"],
    },
    Required {
        file: "packages/modules/svg/android/src/main/java/io/github/nativeview/modules/svg/SvgPicture.java",
        tokens: &["io.github.nativeview.modules.svg.generated.NvSvgPicture", "NvSvgPicture.streamValidated"],
    },
];

/// Real call sites: the reconciler binds / dispatches `nv.svg` rows and the paint pass calls the
/// renderer.
pub const CALL_SITES: &[Required] = &[
    Required { file: "packages/backends/apple/scene/Reconciler.mm", tokens: &["NvApplePaintHostView"] },
    Required { file: "packages/modules/svg/apple/Plugin.mm", tokens: &["svg_.bind("] },
    Required { file: "hosts/ios-shell/RCTNvComponentView.h", tokens: &["NvUiKitSurfaceView"] },
    Required { file: "hosts/ios-shell/CMakeLists.txt", tokens: &["svg;canvas"] },
    Required { file: "hosts/macos-shell/include/nv/macos_shell/component_view.h", tokens: &["NvAppKitSurfaceView"] },
    Required { file: "hosts/macos-shell/CMakeLists.txt", tokens: &["svg;canvas"] },
    Required {
        file: "packages/backends/watchos/Sources/NativeViewWatchOS/Scene/Renderer.swift",
        tokens: &["comp.component.paint("],
    },
    Required {
        file: "packages/modules/svg/watchos/Sources/NativeViewSvgWatchOS/PaintComponent.swift",
        tokens: &["NvSvgPictureRenderer.draw("],
    },
    Required {
        file: "packages/packs/standard-swift/Sources/NativeViewStandardSwift/Components.swift",
        tokens: &["NvSvgPaintComponent()"],
    },
    Required { file: "packages/backends/android/src/main/java/io/github/nativeview/android/NvSceneRenderer.java", tokens: &["preparePaintBatches("] },
    Required { file: "packages/backends/android/src/main/java/io/github/nativeview/android/NvComponentSync.java", tokens: &["NvAndroidPaintComponent", "NvAndroidPaintView"] },
    Required { file: "hosts/android-shell/android-app/src/io/github/nativeview/android/NvMainActivity.java", tokens: &["NvAndroidViewSurface", "new NvSvgAndroidComponent()"] },
    Required { file: "packages/backends/compose/src/main/kotlin/io/github/nativeview/compose/NvSurface.kt", tokens: &["NvComposePaintComponent", "NvComponentPaint("] },
    Required { file: "packages/modules/svg/compose/src/main/kotlin/io/github/nativeview/modules/svg/compose/NvSvgComposeComponent.kt", tokens: &["NvSvgTables.Svg.KEY", "NvSvgPainter()"] },
    Required { file: "packages/packs/standard-android/src/main/kotlin/io/github/nativeview/compose/NvStandardAndroidComponents.kt", tokens: &["NvSvgComposeComponent()", "NvSvgAndroidComponent()"] },
    Required {
        file: "packages/modules/svg/flutter/lib/src/table_painter.dart",
        tokens: &["SvgTable.key", "SvgTable.picture", "SvgTable.tint", "_painter.paint("],
    },
    Required {
        file: "packages/packs/standard-flutter/lib/src/painters.dart",
        tokens: &["NvSvgTablePainter("],
    },
    Required {
        file: "packages/modules/svg/gtk/Core.cpp",
        tokens: &["NV_TABLE_SVG_DESC.key", "SvgPaintState", "render_svg_to_cairo("],
    },
    Required { file: "packages/backends/gtk/Reconciler.cpp", tokens: &["paint_node("] },
    Required { file: "hosts/gtk-shell/main.cpp", tokens: &["NvGtkWindowManager", "register_component_plugins("] },
    Required {
        file: "packages/modules/svg/qt/Core.cpp",
        tokens: &["NV_TABLE_SVG_DESC.key", "SvgPaintState", "paint_svg("],
    },
    Required { file: "packages/core/host-cxx/include/nv/host/component_registry.hpp", tokens: &["pr.bind(scene, full_sync_)"] },
    Required { file: "packages/backends/qt/include/nv/qt/component.hpp", tokens: &["host::ComponentBatchAdapterBase"] },
    Required { file: "packages/backends/qt/Widget.cpp", tokens: &["sync_tree("] },
    Required { file: "packages/backends/qt/QuickItem.cpp", tokens: &["sync_tree("] },
    Required { file: "packages/backends/qt/Paint.cpp", tokens: &["paint_node("] },
    Required { file: "hosts/qt-shell/main.cpp", tokens: &["NvQtWindowManager", "register_component_plugins("] },
    Required {
        file: "packages/modules/svg/windows/D2D.cpp",
        tokens: &["NV_TABLE_SVG_DESC.key", "SvgPaintState", "render_svg_to_d2d("],
    },
    Required { file: "packages/backends/windows/include/nv/windows/visual_tree.hpp", tokens: &["host::ComponentBatchAdapterBase"] },
    Required { file: "packages/backends/windows/D2DRenderer.cpp", tokens: &["paint_node("] },
    Required { file: "hosts/windows-shell/main.cpp", tokens: &["NvWinWindowManager", "register_component_plugins("] },
];

/// `hosts/*` directories with no native svg renderer of their own, and why.
pub const EXEMPT_HOSTS: &[(&str, &str)] = &[
    ("nitro-ui-kit", "thin NitroUI autolinking/re-export kit: delegates SVG rendering to `packages/backends/{apple,android}` + `packages/modules/svg`"),
    ("rn-kit", "thin React Native Fabric autolinking/re-export kit: delegates SVG rendering to `packages/backends/{apple,android}` + `packages/modules/svg`"),
    ("skia-shell", "Rust Skia desktop shell: delegates rendering to `packages/backends/skia` (`nativeview-svg-skia` records Skia `PathBuilder` + `canvas.draw_path` + `PictureRecorder`)"),
    ("tui-shell", "Rust terminal host shell: delegates rendering to `packages/backends/tui` (`nativeview-svg-tui` replays `SvgPictureView::visit_ops` through `tiny-skia` `PathBuilder` + `fill_path` / `stroke_path`)"),
    ("web-kit", "thin Web `@nativeview/web` re-export kit (`host-ts/src/codecs.ts`): browser renders inline DOM `<svg>`"),
    ("web-shell", "web backend: `nativeview-svg-web` emits inline DOM `<svg>`, the browser renders it"),
];

/// `packages/backends/*` directories with no native svg renderer of their own, and why.
pub const EXEMPT_BACKENDS: &[(&str, &str)] = &[
    ("headless", "headless store backend: no raster or platform vector painter"),
    ("skia-desktop", "Rust Skia desktop windowing runtime: delegates rendering to `packages/backends/skia` (`nativeview-svg-skia` records Skia `PathBuilder` + `canvas.draw_path` + `PictureRecorder`)"),
    ("web", "web backend: `nativeview-svg-web` emits inline DOM `<svg>`, the browser renders it"),
    ("web-runtime", "Rust WASM browser runtime: delegates rendering to `packages/backends/web` (`nativeview-svg-web`), the browser renders it"),
];

/// Hand-written rasterization vocabulary that must never appear in a native svg renderer.
const FORBIDDEN: &[&str] = &["scanline", "subscanline", "coverage_row", "premul_rgba", "rasterize_shape"];

const UNIT_PREFIXES: [&str; 2] = ["hosts/", "packages/backends/"];

/// Known `packages/backends/*` directory names that a module-leaf renderer under
/// `packages/modules/svg/<backend>/` may cover. Non-backend module subdirs such as `dart`, `cxx`,
/// `ts`, `src`, or `tests` never map to `packages/backends/<dir>`.
const MODULE_BACKEND_DIRS: &[&str] = &[
    "android", "apple", "compose", "flutter", "gtk", "headless", "qt", "skia", "svg", "tui",
    "watchos", "web", "windows",
];

/// Maps a renderer or call-site path to the host or backend unit it covers.
///
/// Module-leaf renderers under `packages/modules/svg/<backend>/` cover `packages/backends/<backend>`
/// only when `<backend>` is a known backend directory name.
pub fn unit_dir_of(rel: &str) -> Option<String> {
    for prefix in UNIT_PREFIXES {
        if let Some(rest) = rel.strip_prefix(prefix) {
            let dir = rest.split('/').next()?;
            return Some(format!("{prefix}{dir}"));
        }
    }
    if let Some(rest) = rel.strip_prefix("packages/modules/svg/") {
        let dir = rest.split('/').next()?;
        if MODULE_BACKEND_DIRS.contains(&dir) {
            return Some(format!("packages/backends/{dir}"));
        }
    }
    None
}

/// Checks that every `<prefix><dir>` unit is either covered (`does` holds for it) or exempt with a
/// reason, never both, and that no exemption names a missing unit.
#[expect(clippy::too_many_arguments, reason = "shared by the svg and box-shape coverage guards")]
pub(crate) fn check_unit_coverage(
    prefix: &str,
    kind: &str,
    does: &str,
    dirs: &[String],
    covered: &BTreeSet<String>,
    exempt_table: &[(&str, &str)],
    exempt_name: &str,
    out: &mut Vec<Violation>,
) {
    for dir in dirs {
        let exempt = exempt_table.iter().any(|(d, _)| d == dir);
        let file = format!("{prefix}{dir}");
        match (covered.contains(&file), exempt) {
            (false, false) => out.push(Violation::new(
                &file,
                0,
                "",
                format!("{kind} neither {does} nor is in {exempt_name}"),
            )),
            (true, true) => out.push(Violation::new(
                &file,
                0,
                "",
                format!("{kind} {does} yet is in {exempt_name}"),
            )),
            _ => {}
        }
    }
    for (dir, _) in exempt_table.iter().filter(|(d, _)| !dirs.iter().any(|h| h == d)) {
        out.push(Violation::new(
            format!("{prefix}{dir}"),
            0,
            "",
            format!("stale {exempt_name} entry: no such {kind}"),
        ));
    }
}

pub fn check_svg_native_every_host(idx: &RepoIndex) -> Vec<Violation> {
    check_sources(|file| idx.read_text(file), &idx.dirs_in("hosts"), &idx.dirs_in("packages/backends"))
}

/// The guard over any source reader, `hosts/*` directory names, and `packages/backends/*`
/// directory names (so tests can feed doctored sources).
pub fn check_sources(
    read: impl Fn(&str) -> Option<String>,
    host_dirs: &[String],
    backend_dirs: &[String],
) -> Vec<Violation> {
    check_sources_with_tables(
        read,
        RENDERERS,
        DRIVERS,
        CALL_SITES,
        host_dirs,
        backend_dirs,
        EXEMPT_HOSTS,
        EXEMPT_BACKENDS,
    )
}

/// Fully parameterized guard entry point (used by tests simulating extracted `packages/backends/*`
/// renderers during M3b).
#[expect(clippy::too_many_arguments, reason = "parameterized test seam mirroring live constant tables")]
pub fn check_sources_with_tables(
    read: impl Fn(&str) -> Option<String>,
    renderers: &[Required],
    drivers: &[Required],
    call_sites: &[Required],
    host_dirs: &[String],
    backend_dirs: &[String],
    exempt_hosts: &[(&str, &str)],
    exempt_backends: &[(&str, &str)],
) -> Vec<Violation> {
    let mut out = Vec::new();
    for (r, what) in renderers
        .iter()
        .chain(drivers)
        .map(|r| (r, "native nv.svg renderer / driver"))
        .chain(call_sites.iter().map(|r| (r, "nv.svg call site")))
    {
        let Some(src) = read(r.file) else {
            out.push(Violation::new(r.file, 0, "", format!("missing {what}")));
            continue;
        };
        let code = strip_path(r.file, &src, Strip::Comments).unwrap_or(src.clone());
        for token in r.tokens.iter().filter(|t| !code.contains(**t)) {
            out.push(Violation::new(r.file, 0, *token, format!("{what} must contain `{token}` in code (not a comment)")));
        }
        if what.starts_with("native") {
            for (line_no, line) in src.lines().enumerate() {
                #[expect(clippy::disallowed_methods, reason = "cold repo-scan guard, not a runtime path")]
                let lower = line.to_ascii_lowercase();
                if let Some(word) = FORBIDDEN.iter().find(|w| lower.contains(*w)) {
                    out.push(Violation::new(r.file, line_no + 1, line, format!("hand-written rasterizer (`{word}`)")));
                }
            }
        }
    }
    let covered: BTreeSet<String> = renderers
        .iter()
        .chain(call_sites)
        .filter_map(|r| {
            let unit = unit_dir_of(r.file)?;
            if r.file.starts_with("packages/modules/svg/") {
                let dir = unit.strip_prefix("packages/backends/")?;
                backend_dirs.iter().any(|b| b == dir).then_some(unit)
            } else {
                Some(unit)
            }
        })
        .collect();
    const DOES: &str = "renders nv.svg natively";
    check_unit_coverage("hosts/", "host", DOES, host_dirs, &covered, exempt_hosts, "EXEMPT_HOSTS", &mut out);
    check_unit_coverage(
        "packages/backends/",
        "backend",
        DOES,
        backend_dirs,
        &covered,
        exempt_backends,
        "EXEMPT_BACKENDS",
        &mut out,
    );
    out
}
