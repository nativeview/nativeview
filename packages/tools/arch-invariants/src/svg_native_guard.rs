//! Guard for `[INV:svg-native-every-host]`: every native host draws `nve.svg` with its platform's
//! own vector path API (never a hand-written rasterizer), replaying the codegen-generated
//! `nve.res.svg_picture` reader, and wires the `nve.svg` table into its reconciler.

use crate::{RepoIndex, Violation};

/// One host's svg renderer file and the native path-API, fill-rule, and generated-reader tokens
/// it must contain.
struct Renderer {
    file: &'static str,
    required: &'static [&'static str],
}

const RENDERERS: &[Renderer] = &[
    Renderer {
        file: "hosts/apple-common/NveAppleSvgView.mm",
        required: &["CGPathAddQuadCurveToPoint", "CGPathAddCurveToPoint", "CGContextEOFillPath", "svg::draw_picture"],
    },
    Renderer {
        file: "hosts/swiftui-kit/Sources/NveSwiftUI/NveSvgPictureRenderer.swift",
        required: &["addQuadCurve", "addCurve", "FillStyle(eoFill:", "NveSvgPicture.streamValidated"],
    },
    Renderer {
        file: "hosts/android-shell/android-app/src/dev/nve/android/NveSvgView.java",
        required: &["path.quadTo", "path.cubicTo", "Path.FillType.EVEN_ODD", "SvgPicture.draw"],
    },
    Renderer {
        file: "hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveSvgPainter.kt",
        required: &["quadraticTo", "cubicTo", "PathFillType.EvenOdd", "SvgPicture.draw"],
    },
    Renderer {
        file: "hosts/flutter-plugin/lib/src/svg_picture_painter.dart",
        required: &["quadraticBezierTo", "cubicTo", "PathFillType.evenOdd", "NveSvgPicture.streamValidated"],
    },
    Renderer {
        file: "hosts/gtk-shell/NveGtkSvg.cpp",
        required: &["cairo_curve_to", "CAIRO_FILL_RULE_EVEN_ODD", "svg::draw_picture"],
    },
    Renderer {
        file: "hosts/qt-shell/NveQtSvg.cpp",
        required: &["QPainterPath", "quadTo", "Qt::OddEvenFill", "svg::draw_picture"],
    },
    Renderer {
        file: "hosts/windows-shell/NveWinD2DSvg.cpp",
        required: &["ID2D1PathGeometry", "AddQuadraticBezier", "D2D1_FILL_MODE_ALTERNATE", "svg::draw_picture"],
    },
];

/// Shared drivers: each language replays the generated reader instead of parsing the layout.
const DRIVERS: &[Renderer] = &[
    Renderer {
        file: "packages/modules/svg/cxx/include/nve/svg/svg.hpp",
        required: &["nve/generated/nve_svg_picture.generated.hpp", "stream_validated"],
    },
    Renderer {
        file: "packages/core/host-java/src/main/java/dev/nve/host/SvgPicture.java",
        required: &["dev.nve.host.generated.NveSvgPicture", "NveSvgPicture.streamValidated"],
    },
];

/// Reconciler wiring: the file that detects `nve.svg` rows on each host.
const WIRING: &[(&str, &str)] = &[
    ("hosts/apple-common/NveAppleSceneReconciler.mm", "svg.bind("),
    ("hosts/swiftui-kit/Sources/NveSwiftUI/NveSceneCanvasView.swift", "NveSvgPictureRenderer.draw"),
    ("packages/core/host-java/src/main/java/dev/nve/host/SceneSemantics.java", "return Kind.SVG"),
    ("hosts/android-shell/android-app/src/dev/nve/android/NveSceneRenderer.java", "case SVG"),
    ("hosts/compose-kit/src/main/kotlin/dev/nve/compose/NveSurface.kt", "NveNodeKind.SVG"),
    ("hosts/flutter-plugin/lib/src/scene_painter.dart", "NveSvgTablePainter()"),
    ("hosts/gtk-shell/NveGtkHost.cpp", "svg_.bind("),
    ("hosts/qt-shell/NveQtPaint.hpp", "svg.bind("),
    ("hosts/windows-shell/NveWinVisualTree.cpp", "svg_.bind("),
];

/// Hand-written rasterization vocabulary that must never appear in a native svg renderer.
const FORBIDDEN: &[&str] = &["scanline", "subscanline", "coverage_row", "premul_rgba", "rasterize_shape"];

pub fn check_svg_native_every_host(idx: &RepoIndex) -> Vec<Violation> {
    let mut out = Vec::new();
    for r in RENDERERS.iter().chain(DRIVERS) {
        let Some(src) = idx.read_text(r.file) else {
            out.push(Violation::new(r.file, 0, "", "missing native nve.svg renderer / driver"));
            continue;
        };
        for token in r.required {
            if !src.contains(token) {
                out.push(Violation::new(r.file, 0, *token, format!("must use `{token}` (native path API)")));
            }
        }
        for (line_no, line) in src.lines().enumerate() {
            let lower = line.to_ascii_lowercase();
            if let Some(word) = FORBIDDEN.iter().find(|w| lower.contains(*w)) {
                out.push(Violation::new(r.file, line_no + 1, line, format!("hand-written rasterizer (`{word}`)")));
            }
        }
    }
    for (file, token) in WIRING {
        if !idx.read_text(file).is_some_and(|src| src.contains(token)) {
            out.push(Violation::new(*file, 0, *token, format!("nve.svg is not wired (`{token}` missing)")));
        }
    }
    out
}
