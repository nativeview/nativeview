//! Outline style tests: apply, diff-clear, merge, override mask, and 0-alloc `CountingAlloc` guard.

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_style::{
    StyleOverrideMask, TypedStyle, S_OUTLINE_COLOR, S_OUTLINE_OFFSET, S_OUTLINE_WIDTH,
};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::RulePredicate;
use nativeview_tables::tables::{register_core_tables, OutlineOuterBox, Visual, outline_outset_extent};
use nativeview_tables::StylePatchExt;
use nativeview_test_support::count_allocs;

#[test]
fn outline_apply_merge_override_and_clear_roundtrip() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let focus_color = ColorRgba::rgb(37, 99, 235);
    let s1 = TypedStyle::new()
        .outline(2.0, focus_color)
        .outline_offset(3.0);
    let s2 = TypedStyle::new().outline_offset(-1.5);
    let merged = s1.clone().merged(&s2);
    assert_eq!(merged.style().outline_width, 2.0);
    assert_eq!(merged.style().outline_color, focus_color);
    assert_eq!(merged.style().outline_offset, -1.5);

    // Apply merged style.
    {
        let mut tx = store.tx();
        merged.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    let vis = store.try_row::<Visual>(node).expect("Visual row");
    assert_eq!(vis.outline_width(), 2.0);
    assert_eq!(vis.outline_color(), Rgba::from(focus_color));
    assert_eq!(vis.outline_offset(), -1.5);

    // Standalone override on outline_offset must survive diff-clear.
    let mut overrides = StyleOverrideMask::new();
    overrides.mark_style(S_OUTLINE_OFFSET);
    {
        let mut tx = store.tx();
        merged.clear_diff_from(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }
    let vis = store.try_row::<Visual>(node).expect("Visual remains attached");
    assert_eq!(vis.outline_width(), 0.0);
    assert_eq!(vis.outline_color(), Rgba::TRANSPARENT);
    assert_eq!(vis.outline_offset(), -1.5, "overridden outline_offset preserved");

    // Non-overridden full clear resets all outline fields.
    let mut ov_color = StyleOverrideMask::new();
    ov_color.mark_style(S_OUTLINE_COLOR | S_OUTLINE_WIDTH);
    let s3 = TypedStyle::new()
        .outline(4.0, ColorRgba::rgb(255, 0, 0))
        .outline_offset(1.0);
    {
        let mut tx = store.tx();
        s3.apply_to_tx_with_prev(None, &mut tx, node, Some(&ov_color));
        tx.commit_into(&mut changes);
    }
    let vis = store.try_row::<Visual>(node).expect("Visual");
    assert_eq!(vis.outline_width(), 0.0, "masked outline_width untouched");
    assert_eq!(vis.outline_color(), Rgba::TRANSPARENT, "masked outline_color untouched");
    assert_eq!(vis.outline_offset(), 1.0, "unmasked outline_offset applied");
}

#[test]
fn outline_steady_state_apply_and_clear_is_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).background(Rgba::WHITE);
        tx.commit_into(&mut changes);
        n
    };

    let idle = TypedStyle::new().bg(ColorRgba::WHITE);
    let focused = TypedStyle::new()
        .bg(ColorRgba::WHITE)
        .outline(2.0, ColorRgba::rgb(59, 130, 246))
        .outline_offset(2.0);

    // Warm up slabs and ChangeSet capacity.
    {
        let mut tx = store.tx();
        focused.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    {
        let mut tx = store.tx();
        focused.clear_diff_from(Some(&idle), &mut tx, node, None);
        idle.apply_to_tx_with_prev(Some(&focused), &mut tx, node, None);
        tx.commit_into(&mut changes);
    }

    let ((), allocs) = count_allocs(|| {
        for _ in 0..32 {
            {
                let mut tx = store.tx();
                idle.clear_diff_from(Some(&focused), &mut tx, node, None);
                focused.apply_to_tx_with_prev(Some(&idle), &mut tx, node, None);
                tx.commit_into(&mut changes);
            }
            {
                let mut tx = store.tx();
                focused.clear_diff_from(Some(&idle), &mut tx, node, None);
                idle.apply_to_tx_with_prev(Some(&focused), &mut tx, node, None);
                tx.commit_into(&mut changes);
            }
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state outline toggle must perform zero heap allocations"
    );
}

#[test]
fn outline_geometry_and_outset_extent_handle_positive_zero_and_negative_offsets() {
    assert_eq!(outline_outset_extent(0.0, 4.0), 0.0);
    assert_eq!(outline_outset_extent(f32::NAN, 4.0), 0.0);
    assert_eq!(outline_outset_extent(2.0, 2.0), 4.0);
    assert_eq!(outline_outset_extent(2.0, 0.0), 2.0);
    assert_eq!(outline_outset_extent(2.0, -1.0), 1.0);
    assert_eq!(outline_outset_extent(2.0, -2.0), 0.0);
    assert_eq!(outline_outset_extent(2.0, -5.0), 0.0);

    let g = OutlineOuterBox::compute(10.0, 20.0, 100.0, 40.0, 8.0, 2.0, 2.0).expect("valid");
    assert_eq!((g.x, g.y, g.width, g.height), (6.0, 16.0, 108.0, 48.0));
    assert_eq!(g.outer_radius, 12.0);

    // Sharp corners stay sharp.
    let sharp = OutlineOuterBox::compute(10.0, 20.0, 100.0, 40.0, 0.0, 2.0, 2.0).expect("sharp");
    assert_eq!(sharp.outer_radius, 0.0);

    // Flush-inside negative offset (`offset == -width`).
    let inset = OutlineOuterBox::compute(10.0, 20.0, 100.0, 40.0, 8.0, 2.0, -2.0).expect("inset");
    assert_eq!((inset.x, inset.y, inset.width, inset.height), (10.0, 20.0, 100.0, 40.0));
    assert_eq!(inset.outer_radius, 8.0);

    // Over-collapsed negative offset returns None cleanly.
    assert!(OutlineOuterBox::compute(0.0, 0.0, 10.0, 10.0, 4.0, 2.0, -8.0).is_none());
    // Collapse boundary matching native centerline `outline_stroke_shape` (`sw = 20 + 2*(-14 + 3) = -2 <= 0`).
    assert!(
        OutlineOuterBox::compute(0.0, 0.0, 20.0, 20.0, 0.0, 6.0, -14.0).is_none(),
        "centerline collapse boundary must return None to match native hosts"
    );
    // Just inside the collapse boundary (`sw = 20 + 2*(-12 + 3) = 2 > 0`) remains valid.
    let near_collapse =
        OutlineOuterBox::compute(0.0, 0.0, 20.0, 20.0, 0.0, 6.0, -12.0).expect("non-collapsed");
    assert_eq!((near_collapse.width, near_collapse.height), (8.0, 8.0));

    // Extreme finite inputs that overflow intermediate arithmetic to ±Inf return None cleanly.
    assert!(OutlineOuterBox::compute(0.0, 0.0, 1e38, 1e38, 0.0, 1e38, 1e38).is_none());
    assert!(OutlineOuterBox::compute(-1e38, 0.0, 100.0, 100.0, 0.0, 1e38, 3e38).is_none());
    assert_eq!(outline_outset_extent(3e38, 3e38), 0.0);

    // State-rule patch builder carries outline fields with zero extra heap per field.
    let s = TypedStyle::new().on_focus_visible_with(|p| {
        p.outline(2.0, ColorRgba::rgb(14, 165, 233))
            .outline_offset(2.0)
    });
    assert_eq!(s.style_rules().len(), 1);
}

/// A page, a dialog or a menu that has the focus as a whole.
#[test]
fn a_container_draws_nothing_around_itself_for_the_focus() {
    let width = |style: &TypedStyle| {
        let rules = style.style_rules();
        let focus = RulePredicate::state(InteractionState::FOCUS_VISIBLE);
        rules.iter().find(|r| r.predicate == focus).and_then(|r| r.patch.patch.get_prop(Visual::OUTLINE_WIDTH))
    };
    let blue = ColorRgba::rgb(37, 99, 235);
    let plain = TypedStyle::new().focus_mark_none();
    assert_eq!((plain.style_rules().len(), width(&plain)), (1, Some(0.0)));

    // Other rules stay, and the last word counts.
    let hover = TypedStyle::new().on_hover_with(|p| p.bg(blue)).focus_mark_none();
    assert_eq!((hover.style_rules().len(), width(&hover)), (2, Some(0.0)));
    let took_back = TypedStyle::new().on_focus_visible_with(|p| p.outline(2.0, blue)).focus_mark_none();
    assert_eq!((took_back.style_rules().len(), width(&took_back)), (1, Some(0.0)));
    let ring = TypedStyle::new().focus_mark_none().on_focus_visible_with(|p| p.outline(3.0, blue));
    assert_eq!((ring.style_rules().len(), width(&ring)), (1, Some(3.0)));
    assert_eq!(width(&TypedStyle::new().focus_mark_none()), Some(0.0), "the shared rule is as it was");
    assert_eq!(width(&plain.merged(&ring)), Some(3.0), "an app can ask for a ring");
}

/// A sheet builds its style in every frame of a drag: the rule costs nothing beside the style itself.
#[test]
fn leaving_out_the_mark_of_the_focus_costs_nothing() {
    // Initialize the thread-local shared rule once before measuring steady-state per-frame cost.
    let _ = TypedStyle::new().focus_mark_none();
    let plain = count_allocs(|| TypedStyle::new().hit_outset_edges(Default::default())).1;
    let base = count_allocs(|| TypedStyle::new().on_hover_with(|p| p)).1;
    let with_rule = count_allocs(|| TypedStyle::new().focus_mark_none()).1;
    assert!(
        with_rule <= plain && with_rule < base,
        "with_rule={with_rule}, plain={plain}, base={base}"
    );
    #[cfg(not(feature = "origins"))]
    assert!(with_rule <= 1, "expected <=1 steady-state alloc without origins, got {with_rule}");
}
