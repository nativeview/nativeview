//! `CountingAlloc` zero-allocation proofs for `nativeview-svg` hot paths:
//! `SvgPicture::validate`, `SvgPictureView::visit_ops`, `SvgPictureView::ops`,
//! `SvgPictureView::has_defs`, and pre-sized `SvgPictureView::write_svg_children_into`.

use std::sync::Arc;

use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_svg::{
    Affine2D, ColorRgba, DropShadow, FillRule, GradientStop, LayerEffect, LinearGradient, Paint,
    SpreadMethod, StrokeDash, SvgItem, SvgPicture, VectorPathCmd, VectorShape,
};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

#[test]
fn validate_visit_ops_and_presized_emit_are_zero_alloc() {
    // Positive control probe proving `CountingAlloc` intercepts heap allocations on this thread.
    let (_, probe) = measure_allocs(|| std::hint::black_box(vec![1u8; 64]));
    assert!(
        probe.allocs >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let rect = vec![
        VectorPathCmd::MoveTo(0.0, 0.0),
        VectorPathCmd::LineTo(50.0, 0.0),
        VectorPathCmd::LineTo(50.0, 50.0),
        VectorPathCmd::LineTo(0.0, 50.0),
        VectorPathCmd::Close,
    ];
    let grad = LinearGradient {
        x1: 0.0,
        y1: 0.0,
        x2: 50.0,
        y2: 50.0,
        stops: Arc::from([
            GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
            GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
        ]),
        spread: SpreadMethod::Pad,
        transform: Affine2D::IDENTITY,
    };
    let shape = VectorShape::filled_gradient(rect.clone(), grad)
        .with_stroke(Paint::CURRENT_COLOR, 2.0)
        .with_stroke_dash(StrokeDash::new(vec![(4.0, 2.0)], 1.0));
    let pic = SvgPicture::from_items(
        (0.0, 0.0, 50.0, 50.0),
        vec![SvgItem::Layer {
            effect: LayerEffect {
                opacity: 0.8,
                blur_sigma: 1.5,
                drop_shadow: Some(DropShadow {
                    dx: 1.0,
                    dy: 2.0,
                    sigma: 3.0,
                    color: ColorRgba::rgba(0, 0, 0, 128),
                }),
            },
            children: Arc::from([SvgItem::Clip {
                path: Arc::from(rect),
                fill_rule: FillRule::EvenOdd,
                children: Arc::from([SvgItem::Shape(shape)]),
            }]),
        }],
    );

    let mut words = Vec::new();
    assert!(pic.write_words(&mut words));

    let mut out = String::with_capacity(4096);
    let (op_count, stats) = measure_allocs(|| {
        assert!(SvgPicture::validate(&words));
        let vw = ValidatedWords::<SvgPicture>::try_new(&words).expect("valid");
        let view = SvgPicture::view(vw);
        assert!(view.has_defs());
        assert!(view.has_current_color());
        let mut count = 0usize;
        view.visit_ops(&mut |op| {
            std::hint::black_box(op);
            count += 1;
        });
        out.clear();
        view.write_svg_children_into(Some(ColorRgba::rgb(1, 2, 3)), &mut out);
        count
    });
    assert!(op_count >= 15);
    assert!(out.contains("<defs>") && out.contains("</defs>"));
    assert_eq!(
        (stats.allocs, stats.bytes),
        (0, 0),
        "validate, visit_ops, has_defs, has_current_color, and pre-sized emit must allocate 0 bytes"
    );
}
