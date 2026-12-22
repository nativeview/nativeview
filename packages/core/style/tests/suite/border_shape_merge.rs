//! `TypedStyle::merge` keeps an inherited rect `border_shape` in sync with overlay radius/curve,
//! and state rules resolve their `border_shape` edits against the base style's shape.

use nativeview_style::TypedStyle;
use nativeview_tables::shape::{BoxShape, CornerKind, CornerSpec};
use nativeview_tables::tables::CornerCurve;

fn rect_corners(s: &TypedStyle) -> [CornerSpec; 4] {
    match s.border_shape_value() {
        Some(BoxShape::Rect { corners }) => *corners,
        other => panic!("expected rect border_shape, got {other:?}"),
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
    assert_eq!(
        both.border_shape_value(),
        base.clone().radius(12.0).squircle().border_shape_value()
    );

    // Overlay without radius/curve leaves the shape untouched; an overlay shape replaces it.
    assert_eq!(base.clone().merged(&TypedStyle::new().opacity(0.5)).border_shape_value(), base.border_shape_value());
    let replaced = base.clone().merged(&TypedStyle::new().border_shape(BoxShape::Capsule).radius(3.0));
    assert_eq!(replaced.border_shape_value(), Some(&BoxShape::Capsule));

    // Non-rect inherited shapes are not rewritten by a radius overlay.
    let capsule = TypedStyle::new().border_shape(BoxShape::Capsule);
    assert_eq!(capsule.merged(&TypedStyle::new().radius(4.0)).border_shape_value(), Some(&BoxShape::Capsule));
}

/// The `border_shape` a node's first state rule stages after `style` is applied to a live store.
fn applied_state_shape(style: &TypedStyle) -> Option<BoxShape> {
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::rules::StyleRules;
    use nativeview_tables::shape::BoxShapeRes;
    use nativeview_tables::tables::{register_core_tables, Responsive, Visual};

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    style.apply_to_tx(&mut tx, node);
    tx.commit_into(&mut changes);

    let rules = store.resource::<StyleRules>(store.try_row::<Responsive>(node)?.style_rules())?;
    let patch = rules.iter().next()?.patch;
    let rid = patch.get_res_id(Visual::BORDER_SHAPE)?;
    store.resource::<BoxShapeRes>(rid).map(|v| v.to_owned())
}

#[test]
fn state_rule_shape_edits_inherit_the_base_radius_and_corner_shape() {
    // `rounded-xl hover:corner-scoop`: the hover shape keeps the base 12px radius.
    let scoop_on_hover = TypedStyle::new().radius(12.0).on_hover_with(|p| p.corner_shape(CornerKind::Scoop));
    let expected = Some(BoxShape::Rect { corners: [CornerSpec::scoop(12.0); 4] });
    assert_eq!(scoop_on_hover.style_rules()[0].patch.resolved_border_shape(&scoop_on_hover), expected);
    assert_eq!(applied_state_shape(&scoop_on_hover), expected);

    // Builder order is irrelevant: the base radius set after the rule still applies.
    let late_radius = TypedStyle::new().on_hover_with(|p| p.corner_shape(CornerKind::Scoop)).radius(12.0);
    assert_eq!(applied_state_shape(&late_radius), expected);

    // `rounded-xl corner-scoop hover:rounded-2xl`: the hover radius rewrites the base scoop shape
    // instead of being shadowed by it.
    let base_scoop = TypedStyle::new().radius(12.0).corner_shape(CornerKind::Scoop);
    let grow_on_hover = base_scoop.clone().on_hover_with(|p| p.radius(16.0));
    assert_eq!(applied_state_shape(&grow_on_hover), Some(BoxShape::Rect { corners: [CornerSpec::scoop(16.0); 4] }));

    // A curve-only rule on a base rect shape swaps the corner kind and keeps the radius.
    let squircle_on_hover = base_scoop.clone().on_hover_with(|p| p.squircle());
    assert_eq!(applied_state_shape(&squircle_on_hover), Some(BoxShape::Rect { corners: [CornerSpec::squircle(12.0); 4] }));

    // Per-corner edits start from the base too; an explicit rule shape ignores the base.
    let one_corner = TypedStyle::new().radius(10.0).on_hover_with(|p| p.corner_radius(nativeview_tables::shape::Corner::TopLeft, 0.0));
    let Some(BoxShape::Rect { corners }) = applied_state_shape(&one_corner) else { panic!("expected rect") };
    assert_eq!(corners.map(|c| c.radius.px), [0.0, 10.0, 10.0, 10.0]);
    let explicit = base_scoop.clone().on_hover_with(|p| p.border_shape(BoxShape::Capsule).corner_shape(CornerKind::Bevel));
    assert_eq!(applied_state_shape(&explicit), Some(BoxShape::Capsule.corner_shape(CornerKind::Bevel)));

    // Plain radius rules on unshaped bases stage no shape (plain `border-radius` patch).
    assert_eq!(applied_state_shape(&TypedStyle::new().radius(4.0).on_hover_with(|p| p.radius(8.0))), None);
}
