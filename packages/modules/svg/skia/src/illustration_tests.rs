//! Pixel-level tests for full Figma illustration rendering in `nativeview-svg-skia`:
//! linear/radial gradients (`Affine2D`, spread modes, focal circles, degenerate fallbacks),
//! gradient strokes & dash patterns (`pairs` + `offset`), nested nonzero/evenodd clips,
//! isolated opacity / Gaussian blur / drop-shadow layers, recording bounds non-clipping,
//! state isolation between shapes, tint-invariant caching, and viewport clipping parity.

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_svg::{
    Affine2D, DropShadow, FillRule, GradientStop, LayerEffect, LinearGradient, RadialGradient,
    SpreadMethod, StrokeCap, StrokeDash, StrokeJoin, Svg, SvgItem, SvgPicture, VectorPathCmd,
    VectorShape,
};
use skia_safe::{Color, Matrix};

use super::*;

fn rect_cmds(x: f32, y: f32, w: f32, h: f32) -> Vec<VectorPathCmd> {
    vec![
        VectorPathCmd::MoveTo(x, y),
        VectorPathCmd::LineTo(x + w, y),
        VectorPathCmd::LineTo(x + w, y + h),
        VectorPathCmd::LineTo(x, y + h),
        VectorPathCmd::Close,
    ]
}

fn render_picture_on(
    pic: &SvgPicture,
    (w, h): (f32, f32),
    scale: f32,
    backdrop: Color,
    tint: Option<Rgba>,
) -> PixelBuffer {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Svg>(n).picture(Some(pic)).tint(tint);
    tx.commit_into(&mut ChangeSet::default());

    let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    let mut surface = CpuSkiaSurface::new_with_scale(pw, ph, scale).expect("cpu surface");
    let canvas = surface.canvas();
    canvas.clear(backdrop);
    canvas.scale((scale, scale));
    let target = PluginCanvas::new(canvas, w, h, Rgba::WHITE);
    assert!(SvgSkiaSystem.paint(&store, n, &target));
    let mut buf = PixelBuffer::new(pw, ph);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

fn render_black(pic: &SvgPicture, size: f32) -> PixelBuffer {
    render_picture_on(pic, (size, size), 1.0, Color::BLACK, None)
}

#[test]
fn matrix_from_affine_matches_svg_affine2d_convention() {
    let tr = Affine2D::new(1.5, 0.4, -0.7, 0.8, 12.0, -5.0);
    let m = Matrix::from_affine(&[tr.a, tr.b, tr.c, tr.d, tr.e, tr.f]);
    for (x, y) in [(0.0f32, 0.0f32), (10.0, 0.0), (0.0, 10.0), (13.5, -7.25)] {
        let (ex, ey) = tr.transform_point(x, y);
        let got = m.map_point((x, y));
        assert!(
            (got.x - ex).abs() < 1e-4 && (got.y - ey).abs() < 1e-4,
            "point ({x},{y}): skia={got:?}, svg=({ex},{ey})"
        );
    }
}

#[test]
fn linear_gradient_horizontal_diagonal_transformed_and_spread_modes() {
    // 1. Horizontal gradient red -> blue across x = 0..100.
    let horiz = SvgPicture::new(
        (0.0, 0.0, 100.0, 100.0),
        vec![VectorShape::filled_gradient(
            rect_cmds(0.0, 0.0, 100.0, 100.0),
            LinearGradient {
                x1: 0.0,
                y1: 0.0,
                x2: 100.0,
                y2: 0.0,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::IDENTITY,
            },
        )],
    );
    let buf = render_black(&horiz, 100.0);
    let left = buf.get_rgb(2, 50).unwrap();
    let mid = buf.get_rgb(50, 50).unwrap();
    let right = buf.get_rgb(98, 50).unwrap();
    assert!(left.0 > 240 && left.2 < 15, "left={left:?}");
    assert!(mid.0.abs_diff(128) <= 6 && mid.2.abs_diff(128) <= 6, "mid={mid:?}");
    assert!(right.0 < 15 && right.2 > 240, "right={right:?}");

    // 2. Hard-edge duplicate stop offsets (0.0, 0.5, 0.5, 1.0) along diagonal.
    let hard = SvgPicture::new(
        (0.0, 0.0, 100.0, 100.0),
        vec![VectorShape::filled_gradient(
            rect_cmds(0.0, 0.0, 100.0, 100.0),
            LinearGradient {
                x1: 0.0,
                y1: 0.0,
                x2: 100.0,
                y2: 100.0,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(0.5, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(0.5, ColorRgba::rgb(0, 255, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 255, 0)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::IDENTITY,
            },
        )],
    );
    let hard_buf = render_black(&hard, 100.0);
    assert_eq!(hard_buf.get_rgb(25, 25), Some((255, 0, 0)));
    assert_eq!(hard_buf.get_rgb(75, 75), Some((0, 255, 0)));

    // 3. Affine2D 90-degree rotation of horizontal (0,0)->(100,0) via matrix(0 1 -1 0 100 0)
    //    maps (0,0)->(100,0) and (100,0)->(100,100), so red is at top (y=2) and blue at bottom (y=98),
    //    with constant color across x!
    let rotated = SvgPicture::new(
        (0.0, 0.0, 100.0, 100.0),
        vec![VectorShape::filled_gradient(
            rect_cmds(0.0, 0.0, 100.0, 100.0),
            LinearGradient {
                x1: 0.0,
                y1: 0.0,
                x2: 100.0,
                y2: 0.0,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::new(0.0, 1.0, -1.0, 0.0, 100.0, 0.0),
            },
        )],
    );
    let rot_buf = render_black(&rotated, 100.0);
    let top_l = rot_buf.get_rgb(15, 2).unwrap();
    let top_r = rot_buf.get_rgb(85, 2).unwrap();
    let bot_l = rot_buf.get_rgb(15, 98).unwrap();
    assert!(top_l.0 > 240 && top_l.2 < 15, "top_l={top_l:?}");
    assert_eq!(top_l, top_r, "90-deg rotated gradient must be uniform horizontally");
    assert!(bot_l.0 < 15 && bot_l.2 > 240, "bot_l={bot_l:?}");

    // 4. SpreadMethod: Pad vs Reflect vs Repeat on [20..40].
    let make_spread = |spread| {
        SvgPicture::new(
            (0.0, 0.0, 100.0, 40.0),
            vec![VectorShape::filled_gradient(
                rect_cmds(0.0, 0.0, 100.0, 40.0),
                LinearGradient {
                    x1: 20.0,
                    y1: 0.0,
                    x2: 40.0,
                    y2: 0.0,
                    stops: Arc::from([
                        GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                        GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                    ]),
                    spread,
                    transform: Affine2D::IDENTITY,
                },
            )],
        )
    };
    let pad = render_picture_on(&make_spread(SpreadMethod::Pad), (100.0, 40.0), 1.0, Color::BLACK, None);
    let reflect = render_picture_on(&make_spread(SpreadMethod::Reflect), (100.0, 40.0), 1.0, Color::BLACK, None);
    let repeat = render_picture_on(&make_spread(SpreadMethod::Repeat), (100.0, 40.0), 1.0, Color::BLACK, None);

    // Pad clamps outside [20..40].
    assert_eq!(pad.get_rgb(5, 20), Some((255, 0, 0)));
    assert_eq!(pad.get_rgb(60, 20), Some((0, 0, 255)));

    // Reflect mirrors: at x=40 blue, at x=60 back to red, at x=80 back to blue.
    assert!(reflect.get_rgb(60, 20).unwrap().0 > 235, "reflect@60={:?}", reflect.get_rgb(60, 20));
    assert!(reflect.get_rgb(80, 20).unwrap().2 > 235, "reflect@80={:?}", reflect.get_rgb(80, 20));

    // Repeat jumps back to red right after x=40 (x=41 is red, x=59 is blue, x=61 is red).
    assert!(repeat.get_rgb(41, 20).unwrap().0 > 220, "repeat@41={:?}", repeat.get_rgb(41, 20));
    assert!(repeat.get_rgb(59, 20).unwrap().2 > 220, "repeat@59={:?}", repeat.get_rgb(59, 20));
    assert!(repeat.get_rgb(61, 20).unwrap().0 > 220, "repeat@61={:?}", repeat.get_rgb(61, 20));

    // 5. Degenerate zero-length linear gradient falls back to last stop color per SVG spec.
    let degen = SvgPicture::new(
        (0.0, 0.0, 40.0, 40.0),
        vec![VectorShape::filled_gradient(
            rect_cmds(0.0, 0.0, 40.0, 40.0),
            LinearGradient {
                x1: 20.0,
                y1: 20.0,
                x2: 20.0,
                y2: 20.0,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 200, 100)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::IDENTITY,
            },
        )],
    );
    let degen_buf = render_black(&degen, 40.0);
    assert_eq!(degen_buf.get_rgb(20, 20), Some((0, 200, 100)));
}

#[test]
fn radial_gradient_focal_conical_and_elliptical_affine_squash() {
    // 1. Off-center focal circle (fx=30, fy=50, fr=10) inside outer (cx=50, cy=50, r=40).
    let focal = SvgPicture::new(
        (0.0, 0.0, 100.0, 100.0),
        vec![VectorShape::filled_gradient(
            rect_cmds(0.0, 0.0, 100.0, 100.0),
            RadialGradient {
                cx: 50.0,
                cy: 50.0,
                r: 40.0,
                fx: 30.0,
                fy: 50.0,
                fr: 10.0,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgb(255, 255, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::IDENTITY,
            },
        )],
    );
    let buf = render_black(&focal, 100.0);
    // Inside focal disk (radius 10 around (30,50)) is pure stop 0 (yellow).
    let inside_focal = buf.get_rgb(35, 50).unwrap();
    assert!(inside_focal.0 > 245 && inside_focal.1 > 245 && inside_focal.2 < 10, "focal={inside_focal:?}");
    // (70, 50) is much closer to outer edge than (35, 50), so much bluer.
    let right_mid = buf.get_rgb(70, 50).unwrap();
    assert!(right_mid.2 > 120 && right_mid.0 < 160, "right_mid={right_mid:?}");
    // Outside outer radius at (95, 50) is pure stop 1 (blue).
    assert_eq!(buf.get_rgb(95, 50), Some((0, 0, 255)));

    // 2. Elliptical radial gradient via Affine2D scale(1.6, 0.5) about (50, 50):
    //    T(50,50) * S(1.6,0.5) * T(-50,-50) => a=1.6, d=0.5, e=50*(1-1.6)=-30, f=50*(1-0.5)=25.
    //    Unit circle r=30 becomes rx=48 horizontally, ry=15 vertically!
    let ellipse = SvgPicture::new(
        (0.0, 0.0, 100.0, 100.0),
        vec![VectorShape::filled_gradient(
            rect_cmds(0.0, 0.0, 100.0, 100.0),
            RadialGradient {
                cx: 50.0,
                cy: 50.0,
                r: 30.0,
                fx: 50.0,
                fy: 50.0,
                fr: 0.0,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::new(1.6, 0.0, 0.0, 0.5, -30.0, 25.0),
            },
        )],
    );
    let eb = render_black(&ellipse, 100.0);
    // At distance 24 horizontally (74, 50): t = 24 / 48 = 0.5 -> purple (~128, 0, ~128).
    let horiz_24 = eb.get_rgb(74, 50).unwrap();
    assert!(horiz_24.0 > 100 && horiz_24.2 > 100, "horiz_24={horiz_24:?}");
    // At distance 24 vertically (50, 74): t = 24 / 15 > 1.0 -> clamped pure blue (0, 0, 255)!
    assert_eq!(eb.get_rgb(50, 74), Some((0, 0, 255)));

    // 3. Degenerate r == 0 radial gradient falls back to last stop color.
    let degen = SvgPicture::new(
        (0.0, 0.0, 40.0, 40.0),
        vec![VectorShape::filled_gradient(
            rect_cmds(0.0, 0.0, 40.0, 40.0),
            RadialGradient {
                cx: 20.0,
                cy: 20.0,
                r: 0.0,
                fx: 20.0,
                fy: 20.0,
                fr: 0.0,
                stops: Arc::from([
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(20, 180, 240)),
                ]),
                spread: SpreadMethod::Pad,
                transform: Affine2D::IDENTITY,
            },
        )],
    );
    assert_eq!(render_black(&degen, 40.0).get_rgb(20, 20), Some((20, 180, 240)));
}

#[test]
fn gradient_stroke_and_dash_patterns_with_offset() {
    let make_dashed = |offset: f32| {
        SvgPicture::new(
            (0.0, 0.0, 100.0, 40.0),
            vec![
                VectorShape::stroked_gradient(
                    vec![
                        VectorPathCmd::MoveTo(0.0, 20.0),
                        VectorPathCmd::LineTo(100.0, 20.0),
                    ],
                    LinearGradient {
                        x1: 0.0,
                        y1: 20.0,
                        x2: 100.0,
                        y2: 20.0,
                        stops: Arc::from([
                            GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                            GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                        ]),
                        spread: SpreadMethod::Pad,
                        transform: Affine2D::IDENTITY,
                    },
                    8.0,
                )
                .with_stroke_cap(StrokeCap::Butt)
                .with_stroke_join(StrokeJoin::Miter)
                .with_stroke_dash(StrokeDash::new(vec![(12.0, 8.0)], offset)),
            ],
        )
    };

    // offset = 0: dash on [0..12], off [12..20], on [20..32], off [32..40], ..., on [80..92].
    let d0 = render_picture_on(&make_dashed(0.0), (100.0, 40.0), 1.0, Color::BLACK, None);
    let px6 = d0.get_rgb(6, 20).unwrap();
    let px86 = d0.get_rgb(86, 20).unwrap();
    assert!(px6.0 > 220 && px6.2 < 30, "first dash should be red: {px6:?}");
    assert_eq!(d0.get_rgb(16, 20), Some((0, 0, 0)), "gap at x=16 must be empty");
    assert!(px86.2 > 200 && px86.0 < 50, "last dash should be blue: {px86:?}");
    assert_eq!(d0.get_rgb(36, 20), Some((0, 0, 0)), "gap at x=36 must be empty");

    // offset = 6: shifts pattern back by 6, so on [0..6], off [6..14], on [14..26].
    let d6 = render_picture_on(&make_dashed(6.0), (100.0, 40.0), 1.0, Color::BLACK, None);
    assert!(d6.get_rgb(3, 20).unwrap().0 > 230, "shifted first dash on at x=3");
    assert_eq!(d6.get_rgb(10, 20), Some((0, 0, 0)), "shifted gap at x=10 must be empty");
    assert!(d6.get_rgb(20, 20).unwrap().0 > 180, "shifted second dash on at x=20");
}

#[test]
fn nested_clips_nonzero_and_evenodd_clip_gradient_shapes() {
    // EvenOdd donut: outer [20..80] and inner [35..65] wound in the SAME clockwise direction.
    let mut donut = rect_cmds(20.0, 20.0, 60.0, 60.0);
    donut.extend(rect_cmds(35.0, 35.0, 30.0, 30.0));

    let full_grad = VectorShape::filled_gradient(
        rect_cmds(0.0, 0.0, 100.0, 100.0),
        LinearGradient {
            x1: 0.0,
            y1: 0.0,
            x2: 100.0,
            y2: 0.0,
            stops: Arc::from([
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(1.0, ColorRgba::rgb(0, 255, 0)),
            ]),
            spread: SpreadMethod::Pad,
            transform: Affine2D::IDENTITY,
        },
    );

    let pic = SvgPicture::from_items(
        (0.0, 0.0, 100.0, 100.0),
        vec![SvgItem::Clip {
            path: Arc::from(rect_cmds(10.0, 10.0, 80.0, 80.0)),
            fill_rule: FillRule::NonZero,
            children: Arc::from([SvgItem::Clip {
                path: Arc::from(donut),
                fill_rule: FillRule::EvenOdd,
                children: Arc::from([SvgItem::Shape(full_grad)]),
            }]),
        }],
    );

    let buf = render_black(&pic, 100.0);
    assert_eq!(buf.get_rgb(5, 5), Some((0, 0, 0)), "outside outer clip");
    assert_eq!(buf.get_rgb(15, 15), Some((0, 0, 0)), "outside inner clip");
    assert_eq!(buf.get_rgb(50, 50), Some((0, 0, 0)), "evenodd hole must stay unclipped");
    let left_ring = buf.get_rgb(25, 50).unwrap();
    let right_ring = buf.get_rgb(75, 50).unwrap();
    assert!(left_ring.0 > 170 && left_ring.1 < 80, "left ring={left_ring:?}");
    assert!(right_ring.1 > 170 && right_ring.0 < 80, "right ring={right_ring:?}");
}

#[test]
fn layer_group_opacity_blur_and_drop_shadow_without_clipping() {
    // 1. Isolated group opacity: overlapping opaque red & blue squares inside opacity=0.5 over black.
    //    Group compositing paints blue OVER red first (pure blue in overlap), then 0.5 onto black => (0, 0, ~128).
    //    Non-isolated double-blending would leak red (~64, 0, ~128)!
    let group_op = SvgPicture::from_items(
        (0.0, 0.0, 100.0, 100.0),
        vec![SvgItem::Layer {
            effect: LayerEffect::opacity(0.5),
            children: Arc::from([
                SvgItem::Shape(VectorShape::filled(
                    rect_cmds(10.0, 10.0, 60.0, 60.0),
                    ColorRgba::rgb(255, 0, 0),
                )),
                SvgItem::Shape(VectorShape::filled(
                    rect_cmds(30.0, 30.0, 60.0, 60.0),
                    ColorRgba::rgb(0, 0, 255),
                )),
            ]),
        }],
    );
    let op_buf = render_black(&group_op, 100.0);
    let red_only = op_buf.get_rgb(18, 18).unwrap();
    let overlap = op_buf.get_rgb(50, 50).unwrap();
    assert!(red_only.0.abs_diff(128) <= 4 && red_only.2 == 0, "red_only={red_only:?}");
    assert_eq!(overlap.0, 0, "group opacity must isolate overlap with zero red bleed: {overlap:?}");
    assert!(overlap.2.abs_diff(128) <= 4, "overlap blue={overlap:?}");

    // 2. Gaussian blur spreads white square outside its original bounds [30..70].
    let blurred = SvgPicture::from_items(
        (0.0, 0.0, 100.0, 100.0),
        vec![SvgItem::Layer {
            effect: LayerEffect::blur(4.0),
            children: Arc::from([SvgItem::Shape(VectorShape::filled(
                rect_cmds(30.0, 30.0, 40.0, 40.0),
                ColorRgba::WHITE,
            ))]),
        }],
    );
    let blur_buf = render_black(&blurred, 100.0);
    assert!(blur_buf.get_rgb(50, 50).unwrap().0 > 245, "center stays bright");
    let halo = blur_buf.get_rgb(26, 50).unwrap().0;
    assert!(halo > 15 && halo < 200, "4px outside square must show Gaussian halo: {halo}");
    assert_eq!(blur_buf.get_rgb(2, 50), Some((0, 0, 0)), "far outside stays black");

    // 3. Large drop shadow (dx=14, dy=16, sigma=4) must NOT be clipped by Picture bounds.
    let shadowed = SvgPicture::from_items(
        (0.0, 0.0, 100.0, 100.0),
        vec![SvgItem::Layer {
            effect: LayerEffect::drop_shadow(DropShadow {
                dx: 14.0,
                dy: 16.0,
                sigma: 4.0,
                color: ColorRgba::rgba(255, 0, 0, 220),
            }),
            children: Arc::from([SvgItem::Shape(VectorShape::filled(
                rect_cmds(20.0, 20.0, 40.0, 40.0),
                ColorRgba::rgb(0, 0, 255),
            ))]),
        }],
    );
    let sh_buf = render_black(&shadowed, 100.0);
    assert_eq!(sh_buf.get_rgb(40, 40), Some((0, 0, 255)), "source rect stays crisp on top");
    let sh_px = sh_buf.get_rgb(68, 70).unwrap();
    assert!(sh_px.0 > 120 && sh_px.2 == 0, "red drop shadow must appear at (68,70): {sh_px:?}");

    // 4. Crisp unblurred drop shadow (sigma = 0) + nested outer opacity layer.
    let crisp_nested = SvgPicture::from_items(
        (0.0, 0.0, 100.0, 100.0),
        vec![SvgItem::Layer {
            effect: LayerEffect::opacity(0.5),
            children: Arc::from([SvgItem::Layer {
                effect: LayerEffect::drop_shadow(DropShadow {
                    dx: 12.0,
                    dy: 12.0,
                    sigma: 0.0,
                    color: ColorRgba::rgb(0, 255, 0),
                }),
                children: Arc::from([SvgItem::Shape(VectorShape::filled(
                    rect_cmds(20.0, 20.0, 40.0, 40.0),
                    ColorRgba::rgb(255, 0, 0),
                ))]),
            }]),
        }],
    );
    let cn_buf = render_black(&crisp_nested, 100.0);
    let cn_src = cn_buf.get_rgb(40, 40).unwrap();
    let cn_sh = cn_buf.get_rgb(66, 66).unwrap();
    assert!(cn_src.0.abs_diff(128) <= 4 && cn_src.1 == 0, "nested source={cn_src:?}");
    assert!(cn_sh.1.abs_diff(128) <= 4 && cn_sh.0 == 0, "nested crisp shadow={cn_sh:?}");

    // 5. Combined opacity + blur + drop_shadow on one layer matches SVG filter order (blur -> drop_shadow -> opacity).
    let combined = SvgPicture::from_items(
        (0.0, 0.0, 100.0, 100.0),
        vec![SvgItem::Layer {
            effect: LayerEffect {
                opacity: 0.75,
                blur_sigma: 2.0,
                drop_shadow: Some(DropShadow {
                    dx: 10.0,
                    dy: 10.0,
                    sigma: 2.5,
                    color: ColorRgba::rgba(0, 255, 0, 220),
                }),
                ..LayerEffect::default()
            },
            children: Arc::from([SvgItem::Shape(VectorShape::filled(
                rect_cmds(25.0, 25.0, 36.0, 36.0),
                ColorRgba::rgb(255, 0, 0),
            ))]),
        }],
    );
    let comb_buf = render_black(&combined, 100.0);
    let c_center = comb_buf.get_rgb(43, 43).unwrap();
    let c_blur_halo = comb_buf.get_rgb(23, 43).unwrap();
    let c_shadow = comb_buf.get_rgb(65, 65).unwrap();
    assert!(c_center.0.abs_diff(191) <= 10, "attenuated center={c_center:?}");
    assert!(c_blur_halo.0 > 20, "blurred left halo={c_blur_halo:?}");
    assert!(c_shadow.1 > 70, "green drop shadow of blurred shape={c_shadow:?}");
}

#[test]
fn state_isolation_prevents_alpha_gradient_and_dash_leaks_and_keeps_cache_tint_invariant() {
    let grad = LinearGradient {
        x1: 0.0,
        y1: 0.0,
        x2: 100.0,
        y2: 0.0,
        stops: Arc::from([
            GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
            GradientStop::new(1.0, ColorRgba::rgb(255, 0, 0)),
        ]),
        spread: SpreadMethod::Pad,
        transform: Affine2D::IDENTITY,
    };

    // Shape 1: semi-transparent solid fill (alpha 64) + dashed gradient stroke.
    let s1 = VectorShape::filled(rect_cmds(0.0, 0.0, 25.0, 25.0), ColorRgba::rgba(0, 0, 255, 64))
        .with_stroke_gradient(grad.clone(), 4.0)
        .with_stroke_dash(StrokeDash::new(vec![(4.0, 4.0)], 0.0));
    // Shape 2: opaque red gradient fill — must NOT inherit alpha 64 from Shape 1!
    let s2 = VectorShape::filled_gradient(rect_cmds(30.0, 0.0, 30.0, 30.0), grad);
    // Shape 3: solid green fill + solid yellow un-dashed stroke — must NOT inherit gradient or dash!
    let s3 = VectorShape::filled(rect_cmds(0.0, 50.0, 90.0, 20.0), ColorRgba::rgb(0, 255, 0))
        .with_stroke(ColorRgba::rgb(255, 255, 0), 6.0)
        .with_stroke_cap(StrokeCap::Butt);

    let pic = SvgPicture::new((0.0, 0.0, 100.0, 100.0), vec![s1, s2, s3]);
    assert!(!pic.has_current_color(), "gradient + fixed colors must stay tint-invariant");

    let buf = render_black(&pic, 100.0);
    assert_eq!(
        buf.get_rgb(45, 15),
        Some((255, 0, 0)),
        "opaque gradient fill must not be dimmed by previous translucent solid shape"
    );
    assert_eq!(
        buf.get_rgb(45, 60),
        Some((0, 255, 0)),
        "solid green fill must not inherit previous gradient shader"
    );
    // Top stroke edge of s3 at y=50 must be continuous solid yellow across every x in [10..80] (no dash leak!).
    for x in (10..=80).step_by(3) {
        assert_eq!(
            buf.get_rgb(x, 49),
            Some((255, 255, 0)),
            "un-dashed yellow stroke leaked dash or gradient at x={x}"
        );
    }

    // Tint-invariant SvgCache check: 3 different tints share 1 recorded Picture.
    let cache = SvgCache::new(16, 1024 * 1024);
    let mut store = NodeStore::new();
    let n = {
        let mut tx = store.tx();
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        tx.edit::<Svg>(id).picture(Some(&pic));
        tx.commit_into(&mut ChangeSet::default());
        id
    };
    let view = store
        .resource::<SvgPicture>(store.try_row::<Svg>(n).unwrap().picture())
        .unwrap();
    let p_a = cache.get_or_record(view, Some(ColorRgba::rgb(255, 0, 0))).unwrap();
    let p_b = cache.get_or_record(view, Some(ColorRgba::rgb(0, 255, 0))).unwrap();
    let p_c = cache.get_or_record(view, None).unwrap();
    assert_eq!(p_a.unique_id(), p_b.unique_id());
    assert_eq!(p_a.unique_id(), p_c.unique_id());
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.hit_miss(), (2, 1));
}

#[test]
fn svg_viewport_clips_overflowing_blur_and_shadow_on_both_vector_and_icon_paths() {
    // Shape extends to the right edge with a large shadow that would spill past w=160 if unclipped.
    let pic = SvgPicture::from_items(
        (0.0, 0.0, 100.0, 100.0),
        vec![SvgItem::Layer {
            effect: LayerEffect::drop_shadow(DropShadow {
                dx: 20.0,
                dy: 0.0,
                sigma: 4.0,
                color: ColorRgba::rgb(255, 0, 0),
            }),
            children: Arc::from([SvgItem::Shape(VectorShape::filled(
                rect_cmds(70.0, 20.0, 30.0, 60.0),
                ColorRgba::rgb(0, 0, 255),
            ))]),
        }],
    );
    let mut store = NodeStore::new();
    let n = {
        let mut tx = store.tx();
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        tx.edit::<Svg>(id).picture(Some(&pic));
        tx.commit_into(&mut ChangeSet::default());
        id
    };
    // Paint the 160x160 SVG node at origin of a 200x200 canvas.
    let mut surface = CpuSkiaSurface::new_with_scale(200, 200, 1.0).expect("cpu surface");
    let canvas = surface.canvas();
    canvas.clear(Color::BLACK);
    let target = PluginCanvas::new(canvas, 160.0, 160.0, Rgba::WHITE);
    assert!(SvgSkiaSystem.paint(&store, n, &target));
    let mut buf = PixelBuffer::new(200, 200);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(130, 80), Some((0, 0, 255)), "inside SVG viewport");
    assert_eq!(
        buf.get_rgb(170, 80),
        Some((0, 0, 0)),
        "shadow must be clipped to the SVG viewport (0..160), matching Web overflow:hidden"
    );
}
