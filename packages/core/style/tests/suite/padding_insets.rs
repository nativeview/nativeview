//! Regression tests for `TypedStyle::add_padding_insets` across physical padding, partial
//! logical inline padding in explicit LTR/RTL, inherited writing direction, and `NodeStore`
//! apply/clear transitions.

use nativeview_abi::EdgeInsets;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_style::{
    E_PAD_INLINE_ANY, E_PAD_PHYS_X, L_PAD_ALL, L_PAD_LEFT, L_PAD_RIGHT, StyleOverrideMask,
    TypedStyle,
};
use nativeview_tables::tables::{register_core_tables, Layout};

fn apply_style(style: &TypedStyle) -> (NodeStore, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    style.apply_to_tx(&mut tx, node);
    tx.commit_into(&mut changes);
    (store, node)
}

#[test]
fn add_padding_insets_merges_additively_with_caller_and_sanitizes() {
    let safe = EdgeInsets {
        top: 59.0,
        right: 20.0,
        bottom: 34.0,
        left: 16.0,
    };
    let s = TypedStyle::new()
        .padding_insets(EdgeInsets::all(4.0))
        .merge_opt(Some(&TypedStyle::new().padding(12.0)))
        .add_padding_insets(safe);
    assert_eq!(
        s.layout().padding,
        EdgeInsets {
            top: 71.0,
            right: 32.0,
            bottom: 46.0,
            left: 28.0,
        }
    );
    assert!(s.layout_mask().contains(L_PAD_ALL));

    let partial = TypedStyle::new()
        .padding_top(10.0)
        .add_padding_insets(EdgeInsets {
            top: 59.0,
            right: -5.0,
            bottom: f32::NAN,
            left: f32::INFINITY,
        });
    assert_eq!(
        partial.layout().padding,
        EdgeInsets {
            top: 69.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        }
    );
    assert!(partial.layout_mask().contains(L_PAD_ALL));
}

#[test]
fn explicit_ltr_and_rtl_partial_logical_padding_resolves_to_exact_physical_edges() {
    let left_notch = EdgeInsets { top: 0.0, right: 0.0, bottom: 0.0, left: 59.0 };
    let right_notch = EdgeInsets { top: 0.0, right: 44.0, bottom: 0.0, left: 0.0 };

    // Explicit RTL + padding_inline_start only + left notch (59, 0):
    // physical right = 16 (inline-start), physical left = 59 (notch).
    let rtl_start_l = TypedStyle::new()
        .rtl()
        .padding_inline_start(16.0)
        .add_padding_insets(left_notch);
    assert_eq!(rtl_start_l.layout_ext_mask().bits() & (E_PAD_INLINE_ANY | E_PAD_PHYS_X), 0);
    let (store, node) = apply_style(&rtl_start_l);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(59.0));
    assert_eq!(lay.padding_right(), Length::points(16.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 0.0));

    // Explicit RTL + padding_inline_start only + right notch (0, 44):
    // physical right = 16 + 44 = 60, physical left = 0.
    let rtl_start_r = TypedStyle::new()
        .rtl()
        .padding_inline_start(16.0)
        .add_padding_insets(right_notch);
    let (store, node) = apply_style(&rtl_start_r);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(0.0));
    assert_eq!(lay.padding_right(), Length::points(60.0));

    // Explicit RTL + padding_inline_end only + left notch (59, 0):
    // physical left = 12 + 59 = 71, physical right = 0.
    let rtl_end_l = TypedStyle::new()
        .rtl()
        .padding_inline_end(12.0)
        .add_padding_insets(left_notch);
    let (store, node) = apply_style(&rtl_end_l);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(71.0));
    assert_eq!(lay.padding_right(), Length::points(0.0));

    // Explicit RTL + padding_inline_end only + right notch (0, 44):
    // physical left = 12, physical right = 44.
    let rtl_end_r = TypedStyle::new()
        .rtl()
        .padding_inline_end(12.0)
        .add_padding_insets(right_notch);
    let (store, node) = apply_style(&rtl_end_r);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(12.0));
    assert_eq!(lay.padding_right(), Length::points(44.0));

    // Explicit LTR + padding_inline_start only + left notch (59, 0) & right notch (0, 44).
    let ltr_start_l = TypedStyle::new()
        .ltr()
        .padding_inline_start(16.0)
        .add_padding_insets(left_notch);
    let (store, node) = apply_style(&ltr_start_l);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(75.0));
    assert_eq!(lay.padding_right(), Length::points(0.0));

    let ltr_end_r = TypedStyle::new()
        .ltr()
        .padding_inline_end(12.0)
        .add_padding_insets(right_notch);
    let (store, node) = apply_style(&ltr_end_r);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(0.0));
    assert_eq!(lay.padding_right(), Length::points(56.0));
}

#[test]
fn inherited_direction_logical_padding_uses_sparse_overlay_only_when_asymmetric_and_clears() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);

    // Frame 1: Inherited direction + partial logical inline start(16) on base(8) + left notch (59, 0).
    let f1 = TypedStyle::new()
        .padding_insets(EdgeInsets::all(8.0))
        .merge_opt(Some(&TypedStyle::new().padding_inline_start(16.0)))
        .add_padding_insets(EdgeInsets { top: 0.0, right: 0.0, bottom: 0.0, left: 59.0 });
    f1.apply_to_tx(&mut tx, node);
    tx.commit_into(&mut changes);

    let lay1 = store.row::<Layout>(node);
    assert!(lay1.padding_inline_logical());
    assert_eq!(lay1.padding_left(), Length::points(16.0)); // inline-start
    assert_eq!(lay1.padding_right(), Length::points(8.0)); // promoted inline-end
    assert_eq!((lay1.padding_phys_left(), lay1.padding_phys_right()), (59.0, 0.0));

    // Frame 2: Rotate to symmetric insets (0, 0): physical overlay clears cleanly, logical edges stay.
    let f2 = TypedStyle::new()
        .padding_insets(EdgeInsets::all(8.0))
        .merge_opt(Some(&TypedStyle::new().padding_inline_start(16.0)))
        .add_padding_insets(EdgeInsets::all(0.0));
    let mut tx = store.tx();
    f1.clear_diff_from(Some(&f2), &mut tx, node, None);
    f2.apply_to_tx_with_prev(Some(&f1), &mut tx, node, None);
    tx.commit_into(&mut changes);

    let lay2 = store.row::<Layout>(node);
    assert!(lay2.padding_inline_logical());
    assert_eq!(lay2.padding_left(), Length::points(16.0));
    assert_eq!(lay2.padding_right(), Length::points(8.0));
    assert_eq!(
        (lay2.padding_phys_left(), lay2.padding_phys_right()),
        (0.0, 0.0),
        "symmetric insets must clear physical horizontal overlay"
    );

    // Frame 3: Symmetric logical inline padding (start == end == 12) + asymmetric notch (59, 0):
    // folds straight to physical without setting padding_phys_*.
    let f3 = TypedStyle::new()
        .padding_inline_start(12.0)
        .padding_inline_end(12.0)
        .add_padding_insets(EdgeInsets { top: 0.0, right: 0.0, bottom: 0.0, left: 59.0 });
    let mut tx = store.tx();
    f2.clear_diff_from(Some(&f3), &mut tx, node, None);
    f3.apply_to_tx_with_prev(Some(&f2), &mut tx, node, None);
    tx.commit_into(&mut changes);

    let lay3 = store.row::<Layout>(node);
    assert!(!lay3.padding_inline_logical());
    assert_eq!(lay3.padding_left(), Length::points(71.0));
    assert_eq!(lay3.padding_right(), Length::points(12.0));
    assert_eq!((lay3.padding_phys_left(), lay3.padding_phys_right()), (0.0, 0.0));
}

#[test]
fn horizontal_padding_setters_and_merge_clear_stale_inline_and_padding_phys_x() {
    let base_with_phys = TypedStyle::new()
        .padding_inline_start(16.0)
        .padding_inline_end(4.0)
        .add_padding_insets(EdgeInsets { top: 0.0, right: 20.0, bottom: 0.0, left: 59.0 });
    assert_ne!(base_with_phys.layout_ext_mask().bits() & E_PAD_PHYS_X, 0);
    assert_eq!(base_with_phys.layout_ext_mask().bits() & E_PAD_INLINE_ANY, E_PAD_INLINE_ANY);

    // 1. Full horizontal physical padding setters clear both E_PAD_INLINE_* and E_PAD_PHYS_X
    //    and write the exact physical values into the applied Layout row.
    for overwritten in [
        base_with_phys.clone().padding(12.0),
        base_with_phys.clone().padding_xy(12.0, 8.0),
        base_with_phys.clone().padding_x(12.0),
        base_with_phys.clone().padding_insets(EdgeInsets::all(12.0)),
    ] {
        assert_eq!(overwritten.layout_ext_mask().bits() & (E_PAD_INLINE_ANY | E_PAD_PHYS_X), 0);
        assert_eq!(
            overwritten.layout_ext().map_or((0.0, 0.0), |e| e.padding_phys_x),
            (0.0, 0.0),
        );
        let (store, node) = apply_style(&overwritten);
        let lay = store.row::<Layout>(node);
        assert!(!lay.padding_inline_logical());
        assert_eq!(lay.padding_left(), Length::points(12.0));
        assert_eq!(lay.padding_right(), Length::points(12.0));
        assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 0.0));
    }

    // 2. Single-edge physical setters clear E_PAD_INLINE_ANY (promoting the untouched edge),
    //    clear only the overwritten edge's padding_phys_x, and preserve the untouched edge's
    //    padding_phys_* value.
    let over_left = base_with_phys.clone().padding_left(12.0);
    assert_eq!(over_left.layout_ext_mask().bits() & E_PAD_INLINE_ANY, 0);
    assert_ne!(over_left.layout_ext_mask().bits() & E_PAD_PHYS_X, 0);
    let (store, node) = apply_style(&over_left);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(12.0));
    assert_eq!(lay.padding_right(), Length::points(4.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 20.0));

    let over_right = base_with_phys.clone().padding_right(12.0);
    assert_eq!(over_right.layout_ext_mask().bits() & E_PAD_INLINE_ANY, 0);
    assert_ne!(over_right.layout_ext_mask().bits() & E_PAD_PHYS_X, 0);
    let (store, node) = apply_style(&over_right);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(16.0));
    assert_eq!(lay.padding_right(), Length::points(12.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (59.0, 0.0));

    // When the untouched edge had 0.0 physical overlay, overriding the active edge drops E_PAD_PHYS_X.
    let left_only_phys = TypedStyle::new()
        .padding_inline_start(16.0)
        .padding_inline_end(4.0)
        .add_padding_insets(EdgeInsets { top: 0.0, right: 0.0, bottom: 0.0, left: 59.0 });
    let cleared_left = left_only_phys.clone().padding_left(12.0);
    assert_eq!(cleared_left.layout_ext_mask().bits() & (E_PAD_INLINE_ANY | E_PAD_PHYS_X), 0);
    let (store, node) = apply_style(&cleared_left);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(12.0));
    assert_eq!(lay.padding_right(), Length::points(4.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 0.0));

    // Explicit RTL single-edge physical override resolves inline-start -> right, inline-end -> left.
    let rtl_over_left = TypedStyle::new()
        .rtl()
        .padding_inline_start(16.0)
        .padding_inline_end(4.0)
        .padding_left(12.0);
    let (store, node) = apply_style(&rtl_over_left);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(12.0));
    assert_eq!(lay.padding_right(), Length::points(16.0));

    // 3. Vertical-only padding setters preserve E_PAD_INLINE_ANY and E_PAD_PHYS_X.
    let vertical_only = base_with_phys.clone().padding_top(10.0).padding_y(6.0);
    assert_ne!(vertical_only.layout_ext_mask().bits() & E_PAD_PHYS_X, 0);
    assert_eq!(vertical_only.layout_ext_mask().bits() & E_PAD_INLINE_ANY, E_PAD_INLINE_ANY);
    assert_eq!(
        vertical_only.layout_ext().map(|e| e.padding_phys_x),
        Some((59.0, 20.0)),
    );

    // 4. Merging full horizontal physical padding clears E_PAD_INLINE_* and E_PAD_PHYS_X.
    for other in [
        TypedStyle::new().padding(20.0),
        TypedStyle::new().padding_xy(20.0, 6.0),
        TypedStyle::new().padding_x(20.0),
        TypedStyle::new().padding_insets(EdgeInsets::all(20.0)),
    ] {
        let merged = base_with_phys.clone().merged(&other);
        assert_eq!(merged.layout_ext_mask().bits() & (E_PAD_INLINE_ANY | E_PAD_PHYS_X), 0);
        let (store, node) = apply_style(&merged);
        let lay = store.row::<Layout>(node);
        assert!(!lay.padding_inline_logical());
        assert_eq!(lay.padding_left(), Length::points(20.0));
        assert_eq!(lay.padding_right(), Length::points(20.0));
        assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 0.0));
    }

    // 5. Merging single-edge physical padding clears only the overwritten edge's padding_phys_*
    //    and demotes the untouched inline edge so !padding_inline_logical() holds.
    let merged_left = base_with_phys.clone().merged(&TypedStyle::new().padding_left(20.0));
    let (store, node) = apply_style(&merged_left);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(20.0));
    assert_eq!(lay.padding_right(), Length::points(4.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 20.0));

    let merged_right = base_with_phys.clone().merged(&TypedStyle::new().padding_right(20.0));
    let (store, node) = apply_style(&merged_right);
    let lay = store.row::<Layout>(node);
    assert!(!lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(16.0));
    assert_eq!(lay.padding_right(), Length::points(20.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (59.0, 0.0));

    // 6. Symmetric case: logical inline setters and merges after add_padding_insets / physical
    //    padding clear stale E_PAD_PHYS_X and respect explicit RTL promotion.
    let inline_over = base_with_phys.clone().padding_inline_start(24.0);
    assert_eq!(inline_over.layout_ext_mask().bits() & E_PAD_PHYS_X, 0);
    let (store, node) = apply_style(&inline_over);
    let lay = store.row::<Layout>(node);
    assert!(lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(24.0));
    assert_eq!(lay.padding_right(), Length::points(4.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 0.0));

    let merged_inline = base_with_phys.clone().merged(&TypedStyle::new().padding_inline_end(18.0));
    assert_eq!(merged_inline.layout_ext_mask().bits() & E_PAD_PHYS_X, 0);
    let (store, node) = apply_style(&merged_inline);
    let lay = store.row::<Layout>(node);
    assert!(lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(16.0));
    assert_eq!(lay.padding_right(), Length::points(18.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 0.0));

    let rtl_phys_then_inline = TypedStyle::new()
        .rtl()
        .padding_left(10.0)
        .padding_right(20.0)
        .padding_inline_start(16.0);
    let (store, node) = apply_style(&rtl_phys_then_inline);
    let lay = store.row::<Layout>(node);
    assert!(lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(16.0)); // inline-start (physical right in RTL)
    assert_eq!(lay.padding_right(), Length::points(10.0)); // promoted inline-end (physical left)

    // 7. Merging a style that carries its own E_PAD_PHYS_X replaces the previous overlay cleanly.
    let other_with_phys = TypedStyle::new()
        .padding_inline_start(10.0)
        .padding_inline_end(2.0)
        .add_padding_insets(EdgeInsets { top: 0.0, right: 44.0, bottom: 0.0, left: 0.0 });
    let merged_phys = base_with_phys.clone().merged(&other_with_phys);
    assert_ne!(merged_phys.layout_ext_mask().bits() & E_PAD_PHYS_X, 0);
    let (store, node) = apply_style(&merged_phys);
    let lay = store.row::<Layout>(node);
    assert!(lay.padding_inline_logical());
    assert_eq!(lay.padding_left(), Length::points(10.0));
    assert_eq!(lay.padding_right(), Length::points(2.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (0.0, 44.0));

    // 8. Merging vertical-only padding keeps E_PAD_INLINE_ANY and E_PAD_PHYS_X intact.
    let merged_v = base_with_phys.clone().merged(&TypedStyle::new().padding_bottom(14.0));
    assert_ne!(merged_v.layout_ext_mask().bits() & E_PAD_PHYS_X, 0);
    let (store, node) = apply_style(&merged_v);
    let lay = store.row::<Layout>(node);
    assert!(lay.padding_inline_logical());
    assert_eq!(lay.padding_bottom(), Length::points(14.0));
    assert_eq!((lay.padding_phys_left(), lay.padding_phys_right()), (59.0, 20.0));
}

#[test]
fn clear_diff_from_resets_padding_phys_x_even_when_override_mask_sets_pad_left_or_right() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        n
    };

    // Frame 1: un-overridden style writes padding_phys_left = 59.0, padding_phys_right = 0.0.
    let f1 = TypedStyle::new()
        .padding_inline_start(16.0)
        .padding_inline_end(4.0)
        .add_padding_insets(EdgeInsets { top: 0.0, right: 0.0, bottom: 0.0, left: 59.0 });
    {
        let mut tx = store.tx();
        f1.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    let lay1 = store.row::<Layout>(node);
    assert_eq!((lay1.padding_phys_left(), lay1.padding_phys_right()), (59.0, 0.0));

    // Frame 2: next style drops E_PAD_PHYS_X while standalone modifiers gain explicit
    // L_PAD_LEFT / L_PAD_RIGHT overrides. `clear_diff_from` MUST still zero padding_phys_{left,right}.
    let f2 = TypedStyle::new().padding_top(8.0);
    let mut overrides = StyleOverrideMask::new();
    overrides.mark_layout(L_PAD_LEFT | L_PAD_RIGHT);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(node)
            .padding_left(Length::points(10.0))
            .padding_right(Length::points(12.0));
        f1.clear_diff_from(Some(&f2), &mut tx, node, Some(&overrides));
        f2.apply_to_tx_with_prev(Some(&f1), &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }
    let lay2 = store.row::<Layout>(node);
    assert_eq!(lay2.padding_left(), Length::points(10.0));
    assert_eq!(lay2.padding_right(), Length::points(12.0));
    assert_eq!(
        (lay2.padding_phys_left(), lay2.padding_phys_right()),
        (0.0, 0.0),
        "dropping E_PAD_PHYS_X with L_PAD_LEFT/RIGHT overrides must still clear padding_phys_*"
    );
}

#[test]
fn rtl_transitions_preserve_untouched_horizontal_padding_when_physical_and_logical_coexist() {
    // 1. padding_x(10) + padding_inline_start(20) -> .rtl().padding_right(5) (chained & merged):
    //    canonicalizes untouched edge (10) as inline-end -> physical left in RTL.
    let base_start = TypedStyle::new().padding_x(10.0).padding_inline_start(20.0);
    assert_eq!(base_start.layout_mask().bits() & (L_PAD_LEFT | L_PAD_RIGHT), 0);
    assert_eq!(base_start.layout_ext_mask().bits() & E_PAD_INLINE_ANY, E_PAD_INLINE_ANY);

    for style in [
        base_start.clone().rtl().padding_right(5.0),
        base_start.clone().merged(&TypedStyle::new().rtl().padding_right(5.0)),
        TypedStyle::new().ltr().padding_x(10.0).padding_inline_start(20.0).rtl().padding_right(5.0),
        TypedStyle::new()
            .ltr()
            .padding_x(10.0)
            .padding_inline_start(20.0)
            .merged(&TypedStyle::new().rtl().padding_right(5.0)),
    ] {
        let (store, node) = apply_style(&style);
        let lay = store.row::<Layout>(node);
        assert!(!lay.padding_inline_logical());
        assert_eq!(lay.padding_left(), Length::points(10.0));
        assert_eq!(lay.padding_right(), Length::points(5.0));
    }

    // 2. padding_x(10) + padding_inline_start(20) -> .rtl().padding_inline_start(30) (chained & merged):
    //    must preserve logical inline-end = 10 alongside updated inline-start = 30.
    for style in [
        base_start.clone().rtl().padding_inline_start(30.0),
        base_start.clone().merged(&TypedStyle::new().rtl().padding_inline_start(30.0)),
        TypedStyle::new()
            .ltr()
            .padding_x(10.0)
            .padding_inline_start(20.0)
            .merged(&TypedStyle::new().rtl().padding_inline_start(30.0)),
    ] {
        let (store, node) = apply_style(&style);
        let lay = store.row::<Layout>(node);
        assert!(lay.padding_inline_logical());
        assert_eq!(lay.padding_left(), Length::points(30.0)); // inline-start
        assert_eq!(lay.padding_right(), Length::points(10.0)); // preserved inline-end
    }

    // 3. Symmetric: padding_x(10) + padding_inline_end(20) -> .rtl().padding_left(5) (chained & merged):
    //    canonicalizes untouched edge (10) as inline-start -> physical right in RTL.
    let base_end = TypedStyle::new().padding_x(10.0).padding_inline_end(20.0);
    assert_eq!(base_end.layout_mask().bits() & (L_PAD_LEFT | L_PAD_RIGHT), 0);
    assert_eq!(base_end.layout_ext_mask().bits() & E_PAD_INLINE_ANY, E_PAD_INLINE_ANY);

    for style in [
        base_end.clone().rtl().padding_left(5.0),
        base_end.clone().merged(&TypedStyle::new().rtl().padding_left(5.0)),
        TypedStyle::new().ltr().padding_x(10.0).padding_inline_end(20.0).rtl().padding_left(5.0),
        TypedStyle::new()
            .ltr()
            .padding_x(10.0)
            .padding_inline_end(20.0)
            .merged(&TypedStyle::new().rtl().padding_left(5.0)),
    ] {
        let (store, node) = apply_style(&style);
        let lay = store.row::<Layout>(node);
        assert!(!lay.padding_inline_logical());
        assert_eq!(lay.padding_left(), Length::points(5.0));
        assert_eq!(lay.padding_right(), Length::points(10.0));
    }

    // 4. Symmetric: padding_x(10) + padding_inline_end(20) -> .rtl().padding_inline_end(30) (chained & merged):
    //    must preserve logical inline-start = 10 alongside updated inline-end = 30.
    for style in [
        base_end.clone().rtl().padding_inline_end(30.0),
        base_end.clone().merged(&TypedStyle::new().rtl().padding_inline_end(30.0)),
        TypedStyle::new()
            .ltr()
            .padding_x(10.0)
            .padding_inline_end(20.0)
            .merged(&TypedStyle::new().rtl().padding_inline_end(30.0)),
    ] {
        let (store, node) = apply_style(&style);
        let lay = store.row::<Layout>(node);
        assert!(lay.padding_inline_logical());
        assert_eq!(lay.padding_left(), Length::points(10.0)); // preserved inline-start
        assert_eq!(lay.padding_right(), Length::points(30.0)); // inline-end
    }
}
