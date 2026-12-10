//! Checked-in SVG goldens (`tests/goldens/*.png`, `assert_golden!`, blessed via
//! `NV_UPDATE_GOLDENS=1`): `SvgSkiaSystem` vector pictures replayed through the renderer's
//! plugin picture cache at 1x and 2x ([INV:plugins-native-skia]).
//!
//! The icons are integer-aligned rectilinear paths with integer `xMidYMid meet` transforms at both
//! scales, so no pixel has fractional coverage and the references hold on every OS.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_golden::{GoldenDiffConfig, RgbaImage, assert_golden, encode_png};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{
    Affine2D, DropShadow, FillRule, GradientStop, LayerEffect, LinearGradient, RadialGradient,
    SpreadMethod, StrokeCap, StrokeDash, StrokeJoin, Svg, SvgItem, SvgPicture, VectorPathCmd,
    VectorShape,
};
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_tables::tables::{FlexDirection, Layout, Visual};

const W: f32 = 80.0;
const H: f32 = 32.0;
/// A 24x24 frame (outer square clockwise, inner square counter-clockwise: a `nonzero` hole).
const FRAME: &str = "M0 0 H24 V24 H0 Z M6 6 V18 H18 V6 Z";

fn render(scale: f32) -> RgbaImage {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(W))
            .height(Length::points(H))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        let icon = tx.create();
        let wide = tx.create();
        tx.set_children(NodeId::ROOT, &[icon, wide]);
        // A 24x24 icon at (4, 4) and a 48x24 box whose meet transform centers the icon at x + 12.
        for (node, width, left, tint) in [
            (icon, 24.0, 4.0, Rgba::rgb(239, 68, 68)),
            (wide, 48.0, 4.0, Rgba::rgb(59, 130, 246)),
        ] {
            tx.edit::<Layout>(node)
                .width(Length::points(width))
                .height(Length::points(24.0))
                .margin_left(Length::points(left))
                .margin_top(Length::points(4.0));
            tx.edit::<Svg>(node)
                .picture(Some(&SvgPicture::from_paths(24.0, 24.0, &[FRAME])))
                .tint(Some(tint));
        }
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: W,
            height: H,
            scale_factor: scale,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let (pw, ph) = ((W * scale) as u32, (H * scale) as u32);
    let mut surface = CpuSkiaSurface::new(pw, ph).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, scale, ColorRgba::BLACK, Some((&store, registry)))
        .expect("render");
    let mut buf = PixelBuffer::new(pw, ph);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    let mut colors: Vec<u32> = buf.pixels().to_vec();
    colors.sort_unstable();
    colors.dedup();
    assert_eq!(
        colors.len(),
        3,
        "@{scale}x anti-aliased pixels crept in: {colors:?}"
    );
    RgbaImage::from_rgba(pw, ph, buf.to_rgba8()).expect("tight RGBA")
}

#[test]
fn svg_frames_match_goldens_at_1x() {
    let buf = render(1.0);
    // Ring pixels carry the tint, the `nonzero` hole shows the backdrop.
    assert_eq!(buf.pixel(6, 6), Some([239, 68, 68, 255]));
    assert_eq!(buf.pixel(16, 16), Some([15, 23, 42, 255]));
    assert_golden!(
        "frames_80x32",
        buf.view(),
        GoldenDiffConfig::cross_os_perceptual()
    );
}

#[test]
fn svg_frames_match_goldens_at_2x() {
    let buf = render(2.0);
    assert_eq!(buf.pixel(12, 12), Some([239, 68, 68, 255]));
    assert_eq!(buf.pixel(32, 32), Some([15, 23, 42, 255]));
    assert_golden!(
        "frames_160x64",
        buf.view(),
        GoldenDiffConfig::cross_os_perceptual()
    );
}

fn rect_cmds(x: f32, y: f32, w: f32, h: f32) -> Vec<VectorPathCmd> {
    vec![
        VectorPathCmd::MoveTo(x, y),
        VectorPathCmd::LineTo(x + w, y),
        VectorPathCmd::LineTo(x + w, y + h),
        VectorPathCmd::LineTo(x, y + h),
        VectorPathCmd::Close,
    ]
}

fn circle_cmds(cx: f32, cy: f32, r: f32) -> Vec<VectorPathCmd> {
    const K: f32 = 0.552_284_8;
    let k = r * K;
    vec![
        VectorPathCmd::MoveTo(cx + r, cy),
        VectorPathCmd::CubicTo(cx + r, cy + k, cx + k, cy + r, cx, cy + r),
        VectorPathCmd::CubicTo(cx - k, cy + r, cx - r, cy + k, cx - r, cy),
        VectorPathCmd::CubicTo(cx - r, cy - k, cx - k, cy - r, cx, cy - r),
        VectorPathCmd::CubicTo(cx + k, cy - r, cx + r, cy - k, cx + r, cy),
        VectorPathCmd::Close,
    ]
}

/// Multi-feature Figma illustration exercising linear & radial gradients (with `Affine2D` and
/// spread modes), dashed gradient stroke, evenodd clip scope, isolated group opacity, Gaussian
/// blur, drop shadow, and post-gradient solid state isolation.
fn figma_illustration_picture() -> SvgPicture {
    // 1. Background card with rotated linear gradient + drop shadow layer.
    let card_grad = LinearGradient {
        x1: 8.0,
        y1: 8.0,
        x2: 74.0,
        y2: 8.0,
        stops: Arc::from([
            GradientStop::new(0.0, ColorRgba::rgb(99, 102, 241)),
            GradientStop::new(0.5, ColorRgba::rgb(236, 72, 153)),
            GradientStop::new(1.0, ColorRgba::rgb(245, 158, 11)),
        ]),
        spread: SpreadMethod::Reflect,
        transform: Affine2D::new(0.866, 0.5, -0.5, 0.866, 18.0, -14.0),
    };
    let card_layer = SvgItem::Layer {
        effect: LayerEffect::drop_shadow(DropShadow {
            dx: 4.0,
            dy: 5.0,
            sigma: 3.0,
            color: ColorRgba::rgba(0, 0, 0, 180),
        }),
        children: Arc::from([SvgItem::Shape(VectorShape::filled_gradient(
            rect_cmds(10.0, 10.0, 62.0, 44.0),
            card_grad,
        ))]),
    };

    // 2. Elliptical radial gradient with off-center focal circle + Affine2D squash.
    let spotlight_grad = RadialGradient {
        cx: 118.0,
        cy: 30.0,
        r: 24.0,
        fx: 110.0,
        fy: 26.0,
        fr: 4.0,
        stops: Arc::from([
            GradientStop::new(0.0, ColorRgba::rgb(254, 240, 138)),
            GradientStop::new(0.6, ColorRgba::rgb(249, 115, 22)),
            GradientStop::new(1.0, ColorRgba::rgba(124, 45, 18, 220)),
        ]),
        spread: SpreadMethod::Pad,
        // Squash vertically about (118, 30): scale(1.25, 0.65).
        transform: Affine2D::new(1.25, 0.0, 0.0, 0.65, -29.5, 10.5),
    };
    let spotlight = SvgItem::Shape(VectorShape::filled_gradient(
        rect_cmds(84.0, 10.0, 66.0, 40.0),
        spotlight_grad,
    ));

    // 3. EvenOdd clip donut clipping a repeating horizontal linear gradient.
    let mut donut = rect_cmds(12.0, 62.0, 40.0, 30.0);
    donut.extend(rect_cmds(22.0, 70.0, 20.0, 14.0));
    let repeat_grad = LinearGradient {
        x1: 12.0,
        y1: 62.0,
        x2: 26.0,
        y2: 62.0,
        stops: Arc::from([
            GradientStop::new(0.0, ColorRgba::rgb(16, 185, 129)),
            GradientStop::new(1.0, ColorRgba::rgb(6, 182, 212)),
        ]),
        spread: SpreadMethod::Repeat,
        transform: Affine2D::IDENTITY,
    };
    let clipped_donut = SvgItem::Clip {
        path: Arc::from(donut),
        fill_rule: FillRule::EvenOdd,
        children: Arc::from([SvgItem::Shape(VectorShape::filled_gradient(
            rect_cmds(10.0, 60.0, 44.0, 34.0),
            repeat_grad,
        ))]),
    };

    // 4. Isolated group opacity layer with two overlapping circles (no double-blend seam).
    let opacity_group = SvgItem::Layer {
        effect: LayerEffect::opacity(0.6),
        children: Arc::from([
            SvgItem::Shape(VectorShape::filled(
                circle_cmds(72.0, 77.0, 14.0),
                ColorRgba::rgb(239, 68, 68),
            )),
            SvgItem::Shape(VectorShape::filled(
                circle_cmds(84.0, 77.0, 14.0),
                ColorRgba::rgb(59, 130, 246),
            )),
        ]),
    };

    // 5. Gaussian blur glowing orb.
    let blurred_orb = SvgItem::Layer {
        effect: LayerEffect::blur(2.5),
        children: Arc::from([SvgItem::Shape(VectorShape::filled(
            circle_cmds(124.0, 76.0, 11.0),
            ColorRgba::rgb(56, 189, 248),
        ))]),
    };

    // 6. Dashed gradient stroke across bottom + solid square verifying zero state leak.
    let dash_grad = LinearGradient {
        x1: 60.0,
        y1: 56.0,
        x2: 150.0,
        y2: 56.0,
        stops: Arc::from([
            GradientStop::new(0.0, ColorRgba::rgb(250, 204, 21)),
            GradientStop::new(1.0, ColorRgba::rgb(168, 85, 247)),
        ]),
        spread: SpreadMethod::Pad,
        transform: Affine2D::IDENTITY,
    };
    let dashed_stroke = SvgItem::Shape(
        VectorShape::stroked_gradient(
            vec![
                VectorPathCmd::MoveTo(60.0, 56.0),
                VectorPathCmd::LineTo(150.0, 56.0),
            ],
            dash_grad,
            3.5,
        )
        .with_stroke_cap(StrokeCap::Round)
        .with_stroke_join(StrokeJoin::Miter)
        .with_stroke_dash(StrokeDash::new(vec![(8.0, 5.0), (2.0, 5.0)], 2.0)),
    );
    let solid_after = SvgItem::Shape(
        VectorShape::filled(rect_cmds(142.0, 70.0, 12.0, 12.0), ColorRgba::rgb(34, 197, 94))
            .with_stroke(ColorRgba::WHITE, 1.5),
    );

    SvgPicture::from_items(
        (0.0, 0.0, 160.0, 100.0),
        vec![
            card_layer,
            spotlight,
            clipped_donut,
            opacity_group,
            blurred_orb,
            dashed_stroke,
            solid_after,
        ],
    )
}

fn render_figma_illustration(scale: f32) -> (RgbaImage, SvgPicture) {
    const FW: f32 = 160.0;
    const FH: f32 = 100.0;
    let pic = figma_illustration_picture();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(FW))
            .height(Length::points(FH));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(FW))
            .height(Length::points(FH));
        tx.edit::<Svg>(n).picture(Some(&pic));
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: FW,
            height: FH,
            scale_factor: scale,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let (pw, ph) = ((FW * scale) as u32, (FH * scale) as u32);
    let mut surface = CpuSkiaSurface::new(pw, ph).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, scale, ColorRgba::BLACK, Some((&store, registry)))
        .expect("render");
    let mut buf = PixelBuffer::new(pw, ph);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    (
        RgbaImage::from_rgba(pw, ph, buf.to_rgba8()).expect("tight RGBA"),
        pic,
    )
}

#[test]
fn svg_figma_illustration_matches_golden_at_1x() {
    let (img, pic) = render_figma_illustration(1.0);
    if let Ok(dir) = std::env::var("NV_SVG_PARITY_DIR") {
        let dir = std::path::Path::new(&dir);
        let (img2x, _) = render_figma_illustration(2.0);
        let png_bytes = encode_png(img2x.view()).expect("encode 2x skia png");
        std::fs::write(dir.join("skia_parity.png"), png_bytes).expect("write skia png");
        let svg_html = pic.to_inline_svg_html(160.0, 100.0, None);
        let page = format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><style>\
            html,body{{margin:0;padding:0;width:160px;height:100px;background:#0f172a;overflow:hidden;}}\
            svg{{display:block;width:160px;height:100px;}}</style></head><body>{svg_html}</body></html>"
        );
        std::fs::write(dir.join("web_parity.html"), page).expect("write web parity html");
    }
    // Sanity pixel checks on key regions before golden diff.
    // EvenOdd donut hole shows dark slate backdrop #0f172a.
    assert_eq!(img.pixel(32, 77), Some([15, 23, 42, 255]));
    // Solid green square drawn after dashed gradient stroke keeps crisp green fill.
    assert_eq!(img.pixel(148, 76), Some([34, 197, 94, 255]));
    assert_golden!(
        "figma_illustration_160x100",
        img.view(),
        GoldenDiffConfig::cross_os_perceptual()
    );
}
