//! Regression tests for `TypedStyle::add_padding_insets` across physical padding, partial
//! logical inline padding in explicit LTR/RTL, inherited writing direction, and `NodeStore`
//! apply/clear transitions.

use nativeview_abi::EdgeInsets;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_style::{E_PAD_INLINE_ANY, E_PAD_PHYS_X, L_PAD_ALL, TypedStyle};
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
