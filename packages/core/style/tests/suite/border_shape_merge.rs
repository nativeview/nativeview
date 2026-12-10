//! `TypedStyle::merge` keeps an inherited rect `border_shape` in sync with overlay radius/curve.

use nativeview_style::TypedStyle;
use nativeview_tables::shape::{BoxShape, CornerKind, CornerSpec};
use nativeview_tables::tables::CornerCurve;

fn rect_corners(s: &TypedStyle) -> [CornerSpec; 4] {
    match s.border_shape {
        Some(BoxShape::Rect { corners }) => corners,
        ref other => panic!("expected rect border_shape, got {other:?}"),
    }
}

#[test]
fn merge_propagates_overlay_radius_and_curve_into_rect_border_shape() {
    let base = TypedStyle::new().corner_shape(CornerKind::Bevel).radius(8.0);
    assert_eq!(rect_corners(&base), [CornerSpec::new(8.0, CornerKind::Bevel); 4]);

    let radius_only = base.clone().merged(&TypedStyle::new().radius(20.0));
    assert_eq!(rect_corners(&radius_only), [CornerSpec::new(20.0, CornerKind::Bevel); 4]);
    assert_eq!(radius_only.style().border_radius, 20.0);

    let curve_only = base.clone().merged(&TypedStyle::new().corner_curve(CornerCurve::Continuous));
    assert_eq!(rect_corners(&curve_only), [CornerSpec::new(8.0, CornerKind::Squircle); 4]);

    // Merge result equals applying the same builders on the base directly.
    let both = base.clone().merged(&TypedStyle::new().radius(12.0).squircle());
    assert_eq!(both.border_shape, base.clone().radius(12.0).squircle().border_shape);

    // Overlay without radius/curve leaves the shape untouched; an overlay shape replaces it.
    assert_eq!(base.clone().merged(&TypedStyle::new().opacity(0.5)).border_shape, base.border_shape);
    let replaced = base.clone().merged(&TypedStyle::new().border_shape(BoxShape::Capsule).radius(3.0));
    assert_eq!(replaced.border_shape, Some(BoxShape::Capsule));

    // Non-rect inherited shapes are not rewritten by a radius overlay.
    let capsule = TypedStyle::new().border_shape(BoxShape::Capsule);
    assert_eq!(capsule.merged(&TypedStyle::new().radius(4.0)).border_shape, Some(BoxShape::Capsule));
}
