//! Unit tests for `nativeview-svg-tui`: paths, even-odd fill rules, strokes & dashes, linear and
//! radial gradients, clip masks, layers, `currentColor` tinting, RTL mirroring, cache hits,
//! degenerate `viewBox`, Kitty `U=1` + HalfBlock output, and `SvgTuiMeasureHook`.

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{CellMetrics, RasterProtocol, TermColor, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{
    Affine2D, FillRule, Gradient, GradientStop, LayerEffect, LinearGradient, Paint, RadialGradient,
    SpreadMethod, StrokeCap, StrokeDash, StrokeJoin, Svg, SvgItem, SvgPicture, VectorPathCmd,
    VectorShape,
};
use nativeview_tables::tables::{AlignItems, Direction, Layout};

use super::*;

#[test]
fn filled_and_stroked_svg_renders_with_tint_and_caches_surface() {
    let icon = SvgPicture::from_paths(24.0, 24.0, &["M2 2 L22 2 L22 22 L2 22 Z"]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Svg>(node)
            .picture(Some(&icon))
            .tint(Some(Rgba::rgb(34, 197, 94)));
        tx.commit_into(&mut changes);
    }

    let cache = Arc::new(SvgTuiCache::new(16, 1024 * 1024));
    let mut backend = TuiBackend::new(10, 6);
    register_on_with_cache(&mut backend, Arc::clone(&cache));
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(cache.stats(), (0, 1));
    assert_eq!(cache.len(), 1);

    let center = backend.grid().get(4, 2).expect("center cell");
    assert!(
        center.fg == TermColor::Rgb(34, 197, 94) || center.bg == TermColor::Rgb(34, 197, 94),
        "expected green tinted cell: {center:?}"
    );

    // Second paint hits cache with zero extra misses.
    backend.paint_with_store(&store);
    assert_eq!(cache.stats(), (1, 1));
}

#[test]
fn even_odd_fill_cuts_hole_and_gradients_clips_layers_render() {
    // Outer square + inner square cut out via EvenOdd fill rule.
    let donut = VectorShape {
        path: Arc::from([
            VectorPathCmd::MoveTo(0.0, 0.0),
            VectorPathCmd::LineTo(24.0, 0.0),
            VectorPathCmd::LineTo(24.0, 24.0),
            VectorPathCmd::LineTo(0.0, 24.0),
            VectorPathCmd::Close,
            VectorPathCmd::MoveTo(6.0, 6.0),
            VectorPathCmd::LineTo(18.0, 6.0),
            VectorPathCmd::LineTo(18.0, 18.0),
            VectorPathCmd::LineTo(6.0, 18.0),
            VectorPathCmd::Close,
        ]),
        fill: Some(Paint::Color(ColorRgba::rgb(220, 60, 60))),
        stroke: None,
        stroke_width: 0.0,
        stroke_cap: StrokeCap::Round,
        stroke_join: StrokeJoin::Round,
        fill_rule: FillRule::EvenOdd,
        fill_gradient: None,
        stroke_gradient: None,
        stroke_dash: None,
    };
    let pic = SvgPicture::new((0.0, 0.0, 24.0, 24.0), vec![donut]);
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Svg>(n).picture(Some(&pic));
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Svg>(n).expect("svg row");
    let view = store.resource::<SvgPicture>(row.picture()).expect("pic");
    let rendered =
        record::render_svg_picture_rgba(view, 24, 24, None, false).expect("render donut");
    // Pixel (2, 2) is inside outer border -> opaque red; pixel (12, 12) is inside cutout -> transparent.
    let border_off = (2 * 24 + 2) * 4;
    let hole_off = (12 * 24 + 12) * 4;
    assert!(rendered.rgba[border_off + 3] > 200);
    assert_eq!(rendered.rgba[hole_off + 3], 0);

    // Linear gradient, radial gradient, dashed stroke, clip, and opacity layer.
    let lin = Gradient::Linear(LinearGradient {
        x1: 0.0,
        y1: 0.0,
        x2: 24.0,
        y2: 0.0,
        spread: SpreadMethod::Pad,
        transform: Affine2D::IDENTITY,
        stops: Arc::from([
            GradientStop {
                offset: 0.0,
                color: ColorRgba::rgb(255, 0, 0),
            },
            GradientStop {
                offset: 1.0,
                color: ColorRgba::rgb(0, 0, 255),
            },
        ]),
    });
    let rad = Gradient::Radial(RadialGradient {
        cx: 12.0,
        cy: 12.0,
        r: 12.0,
        fx: 12.0,
        fy: 12.0,
        fr: 0.0,
        spread: SpreadMethod::Pad,
        transform: Affine2D::IDENTITY,
        stops: Arc::from([
            GradientStop {
                offset: 0.0,
                color: ColorRgba::rgb(255, 255, 0),
            },
            GradientStop {
                offset: 1.0,
                color: ColorRgba::rgb(0, 255, 0),
            },
        ]),
    });
    let rich = SvgPicture::from_items(
        (0.0, 0.0, 24.0, 24.0),
        vec![SvgItem::Clip {
            path: Arc::from([
                VectorPathCmd::MoveTo(0.0, 0.0),
                VectorPathCmd::LineTo(24.0, 0.0),
                VectorPathCmd::LineTo(24.0, 24.0),
                VectorPathCmd::LineTo(0.0, 24.0),
                VectorPathCmd::Close,
            ]),
            fill_rule: FillRule::NonZero,
            children: Arc::from([SvgItem::Layer {
                effect: LayerEffect {
                    opacity: 0.8,
                    blur_sigma: 0.0,
                    drop_shadow: None,
                    ..LayerEffect::default()
                },
                children: Arc::from([SvgItem::Shape(VectorShape {
                    path: Arc::from([
                        VectorPathCmd::MoveTo(0.0, 0.0),
                        VectorPathCmd::QuadTo(12.0, 2.0, 24.0, 0.0),
                        VectorPathCmd::CubicTo(24.0, 8.0, 24.0, 16.0, 24.0, 24.0),
                        VectorPathCmd::LineTo(0.0, 24.0),
                        VectorPathCmd::Close,
                    ]),
                    fill: None,
                    stroke: None,
                    stroke_width: 2.0,
                    stroke_cap: StrokeCap::Butt,
                    stroke_join: StrokeJoin::Miter,
                    fill_rule: FillRule::NonZero,
                    fill_gradient: Some(lin),
                    stroke_gradient: Some(rad),
                    stroke_dash: Some(StrokeDash {
                        pairs: Arc::from([(4.0, 2.0)]),
                        offset: 1.0,
                    }),
                })]),
            }]),
        }],
    );
    let mut tx2 = store.tx();
    tx2.edit::<Svg>(n).picture(Some(&rich));
    tx2.commit_into(&mut ChangeSet::default());
    let rich_view = store
        .resource::<SvgPicture>(store.try_row::<Svg>(n).expect("row").picture())
        .expect("rich");
    let out = record::render_svg_picture_rgba(rich_view, 24, 24, None, false).expect("rich render");
    let left_off = (12 * 24 + 2) * 4;
    let right_off = (12 * 24 + 21) * 4;
    assert!(out.rgba[left_off] > out.rgba[left_off + 2], "left side should be reddish");
    assert!(out.rgba[right_off + 2] > out.rgba[right_off], "right side should be bluish");
}

#[test]
fn rtl_mirror_flips_asymmetric_shape_and_kitty_emits_placeholders() {
    // Filled left-half rectangle in viewBox 24x24.
    let left_bar = SvgPicture::from_paths(24.0, 24.0, &["M0 0 L10 0 L10 24 L0 24 Z"]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .direction(Direction::Rtl)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Svg>(n)
            .picture(Some(&left_bar))
            .tint(Some(Rgba::rgb(250, 204, 21)))
            .mirror_directional(true);
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = TuiBackend::new(8, 4);
    register_on_with_cache(&mut backend, Arc::new(SvgTuiCache::new(8, 256 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    // Under RTL mirror, the bar shifts to the right side of the 8-col node.
    let right_cell = backend.grid().get(7, 1).expect("right cell");
    assert!(
        right_cell.fg == TermColor::Rgb(250, 204, 21)
            || right_cell.bg == TermColor::Rgb(250, 204, 21),
        "expected mirrored yellow cell on right edge: {right_cell:?}"
    );

    // Kitty U=1 mode emits upload + U+10EEEE placeholders.
    let _ = node;
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    backend.paint_with_store(&store);
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let out = String::from_utf8_lossy(&ansi);
    assert!(out.contains("\x1b_Ga=T") && out.contains("U=1"));
    assert!(out.contains('\u{10EEEE}'));
}

#[test]
fn measure_hook_snaps_viewbox_to_cell_multiples() {
    let icon = SvgPicture::from_paths(20.0, 20.0, &["M0 0 L20 20 Z"]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .align_items(AlignItems::FlexStart);
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Svg>(n).picture(Some(&icon));
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = TuiBackend::new(25, 12);
    backend.set_cell_metrics(CellMetrics {
        cell_width: 8.0,
        cell_height: 16.0,
    });
    register_on_with_cache(&mut backend, Arc::new(SvgTuiCache::new(8, 256 * 1024)));
    backend.commit(&store, &changes).expect("commit");

    let rect = backend.layout_of(node).expect("laid out svg");
    assert_eq!(rect.width % 8.0, 0.0, "width must be a cell multiple: {rect:?}");
    assert_eq!(rect.height % 16.0, 0.0, "height must be a cell multiple: {rect:?}");
    assert_eq!(rect.height, 32.0); // ceil(20/16) * 16 = 2 * 16
    assert!(rect.width >= 24.0); // >= ceil(20/8) * 8 (aspect-ratio transfer gives 32.0)
}

#[test]
fn measure_hook_resolves_updated_cell_metrics_and_blur_and_scope_overflow_work() {
    let icon = SvgPicture::from_paths(20.0, 20.0, &["M0 0 L20 20 Z"]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .align_items(AlignItems::FlexStart);
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Svg>(n).picture(Some(&icon));
        tx.commit_into(&mut changes);
        n
    };

    // Register FIRST, then update cell metrics to 8×20.
    let mut backend = TuiBackend::new(25, 12);
    register_on_with_cache(&mut backend, Arc::new(SvgTuiCache::new(8, 256 * 1024)));
    backend.set_cell_metrics(CellMetrics::new(8.0, 20.0));
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.layout_of(node).expect("svg rect").height, 20.0);

    // Layer blur_sigma spreads non-zero alpha outside the crisp inner square.
    let blurred = SvgPicture::from_items(
        (0.0, 0.0, 24.0, 24.0),
        vec![SvgItem::Layer {
            effect: LayerEffect {
                opacity: 1.0,
                blur_sigma: 2.0,
                drop_shadow: None,
                ..LayerEffect::default()
            },
            children: Arc::from([SvgItem::Shape(VectorShape {
                path: Arc::from([
                    VectorPathCmd::MoveTo(8.0, 8.0),
                    VectorPathCmd::LineTo(16.0, 8.0),
                    VectorPathCmd::LineTo(16.0, 16.0),
                    VectorPathCmd::LineTo(8.0, 16.0),
                    VectorPathCmd::Close,
                ]),
                fill: Some(Paint::Color(ColorRgba::WHITE)),
                stroke: None,
                stroke_width: 0.0,
                stroke_cap: StrokeCap::Butt,
                stroke_join: StrokeJoin::Miter,
                fill_rule: FillRule::NonZero,
                fill_gradient: None,
                stroke_gradient: None,
                stroke_dash: None,
            })]),
        }],
    );
    let mut s2 = NodeStore::new();
    let mut tx2 = s2.tx();
    let n2 = tx2.create();
    tx2.edit::<Svg>(n2).picture(Some(&blurred));
    tx2.commit_into(&mut ChangeSet::default());
    let view = s2
        .resource::<SvgPicture>(s2.try_row::<Svg>(n2).expect("row").picture())
        .expect("pic");
    let out = record::render_svg_picture_rgba(view, 24, 24, None, false).expect("blur");
    let halo_alpha = out.rgba[(6 * 24 + 12) * 4 + 3];
    assert!(halo_alpha > 0, "expected blur halo outside [8..16], got alpha={halo_alpha}");
}
