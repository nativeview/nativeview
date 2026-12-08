//! Deep unit & edge-case tests for `Transform2D`, `LayoutExt`, CSS Grid tracks/placement,
//! RTL logical inline edges, `compute_sticky_offset`, and table-generic `RowPatch` overlays.

use nativeview_abi::{Dimension, EdgeInsets};
use nativeview_tables::layout_ext::{
    compute_sticky_offset, GridTrack,
    LayoutDirection, LayoutExt, LogicalInlineEdges, PositionInsets, PositionMode,
};
use nativeview_tables::snapshots::transform_from_patch;
use nativeview_tables::tables::{Display, GridLayout, GridTracks};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_store::NodeStore;
use nativeview_tables::transform::{affine_concat, Transform2D};

fn assert_close(actual: f32, expected: f32, eps: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= eps,
        "{label}: expected {expected}, got {actual}"
    );
}

#[test]
fn transform2d_matrix_map_and_inverse_roundtrip_all_modes() {
    // 1. Identity
    assert!(Transform2D::IDENTITY.is_identity());
    assert!(!Transform2D::IDENTITY.has_custom_origin());
    let id_m = Transform2D::IDENTITY.to_matrix_2d(100.0, 50.0);
    assert_eq!(id_m, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    // 2. Pure translation
    let tr = Transform2D::translate(25.0, -10.0);
    let (mx, my) = tr.map_point(10.0, 20.0, 100.0, 50.0);
    assert_close(mx, 35.0, 1e-4, "tx");
    assert_close(my, 10.0, 1e-4, "ty");
    let (ix, iy) = tr.inverse_map_point(mx, my, 100.0, 50.0).unwrap();
    assert_close(ix, 10.0, 1e-4, "inv tx");
    assert_close(iy, 20.0, 1e-4, "inv ty");

    // 3. Scale around center origin (0.5, 0.5) on 100x100 box
    let sc = Transform2D::scale(2.0);
    assert_eq!(sc.map_point(50.0, 50.0, 100.0, 100.0), (50.0, 50.0));
    assert_eq!(sc.map_point(0.0, 0.0, 100.0, 100.0), (-50.0, -50.0));
    assert_eq!(sc.map_point(100.0, 100.0, 100.0, 100.0), (150.0, 150.0));

    // 4. 90deg clockwise rotation in Y-down screen coordinates around center of 100x100
    let rot = Transform2D::rotate(90.0);
    let (rx, ry) = rot.map_point(100.0, 50.0, 100.0, 100.0);
    assert_close(rx, 50.0, 1e-4, "rot90 x");
    assert_close(ry, 100.0, 1e-4, "rot90 y");
    let (irx, iry) = rot.inverse_map_point(rx, ry, 100.0, 100.0).unwrap();
    assert_close(irx, 100.0, 1e-4, "inv rot90 x");
    assert_close(iry, 50.0, 1e-4, "inv rot90 y");

    // 5. Combined translate + non-uniform scale + rotation + custom origin (0, 0)
    let combo = Transform2D::translate(40.0, -15.0)
        .with_scale_xy(1.5, 0.75)
        .with_rotate(37.0)
        .with_origin(0.0, 0.0);
    assert!(combo.has_custom_origin());
    let (fx, fy) = combo.map_surface_point(120.0, 80.0, 100.0, 50.0, 200.0, 100.0);
    let (bx, by) = combo
        .inverse_map_surface_point(fx, fy, 100.0, 50.0, 200.0, 100.0)
        .unwrap();
    assert_close(bx, 120.0, 1e-3, "combo inv x");
    assert_close(by, 80.0, 1e-3, "combo inv y");

    // 6. Singular scale(0) returns None on inverse
    let zero_scale = Transform2D::scale_xy(0.0, 1.0);
    assert_eq!(zero_scale.inverse_map_point(10.0, 10.0, 100.0, 100.0), None);

    // 7. Matrix concatenation matches sequential transform application
    let m_outer = Transform2D::translate(30.0, 10.0).to_matrix_2d(100.0, 100.0);
    let m_inner = Transform2D::scale(2.0).to_matrix_2d(100.0, 100.0);
    let m_cat = affine_concat(&m_outer, &m_inner);
    let p_seq = nativeview_tables::transform::affine_map_point(
        &m_outer,
        nativeview_tables::transform::affine_map_point(&m_inner, 25.0, 40.0).0,
        nativeview_tables::transform::affine_map_point(&m_inner, 25.0, 40.0).1,
    );
    let p_cat = nativeview_tables::transform::affine_map_point(&m_cat, 25.0, 40.0);
    assert_close(p_cat.0, p_seq.0, 1e-4, "concat x");
    assert_close(p_cat.1, p_seq.1, 1e-4, "concat y");
}

#[test]
fn rtl_logical_inline_edges_resolve_deterministically() {
    let physical = EdgeInsets {
        top: 4.0,
        right: 6.0,
        bottom: 8.0,
        left: 2.0,
    };
    let logical = LogicalInlineEdges {
        start: Some(20.0),
        end: Some(10.0),
    };

    let ltr = logical.resolve_into(physical, LayoutDirection::Ltr);
    assert_eq!(
        ltr,
        EdgeInsets {
            top: 4.0,
            right: 10.0,
            bottom: 8.0,
            left: 20.0,
        }
    );

    let rtl = logical.resolve_into(physical, LayoutDirection::Rtl);
    assert_eq!(
        rtl,
        EdgeInsets {
            top: 4.0,
            right: 20.0,
            bottom: 8.0,
            left: 10.0,
        }
    );
}

#[test]
fn style_patch_ext_overflow_x_and_y_write_independent_masks() {
    use nativeview_store::{FlatResource, RowPatchView};
    use nativeview_tables::tables::{Overflow, Visual};

    let mut px_words = Vec::new();
    assert!(RowPatch::new().overflow_x(Overflow::Hidden).write_words(&mut px_words));
    let px_view = RowPatchView::from_words(&px_words).expect("valid overflow_x patch");
    assert_eq!(px_view.get_prop(Visual::OVERFLOW_X), Some(Overflow::Hidden));
    assert_eq!(px_view.get_prop(Visual::OVERFLOW_Y), None);

    let mut py_words = Vec::new();
    assert!(RowPatch::new().overflow_y(Overflow::Auto).write_words(&mut py_words));
    let py_view = RowPatchView::from_words(&py_words).expect("valid overflow_y patch");
    assert_eq!(py_view.get_prop(Visual::OVERFLOW_X), None);
    assert_eq!(py_view.get_prop(Visual::OVERFLOW_Y), Some(Overflow::Auto));

    // Applying an `overflow_y` patch to a node with `overflow_x: Hidden` must leave `overflow_x`
    // intact (and vice versa).
    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Visual>(n)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Visible);
        tx.apply_row_patch(n, py_view);
        tx.commit_into(&mut changes);
        n
    };
    let v = store.row::<Visual>(node);
    assert_eq!(v.overflow_x(), Overflow::Hidden);
    assert_eq!(v.overflow_y(), Overflow::Auto);

    let mut px2_words = Vec::new();
    assert!(RowPatch::new().overflow_x(Overflow::Scroll).write_words(&mut px2_words));
    {
        let mut tx = store.tx();
        tx.apply_row_patch(node, RowPatchView::from_words(&px2_words).unwrap());
        tx.commit_into(&mut changes);
    }
    let v2 = store.row::<Visual>(node);
    assert_eq!(v2.overflow_x(), Overflow::Scroll);
    assert_eq!(v2.overflow_y(), Overflow::Auto);
}

#[test]
fn sticky_offset_clamps_before_during_and_after_containing_block() {
    // Container y=[100..500] (h=400), sticky header y=120, h=40, scroll viewport y=[0..300]
    let item = (0.0, 120.0, 300.0, 40.0);
    let container = (0.0, 100.0, 300.0, 400.0);
    let viewport = (0.0, 0.0, 300.0, 300.0);
    let insets = PositionInsets {
        top: Dimension::Points(10.0),
        ..PositionInsets::AUTO
    };

    // Before threshold: scroll_y=0 and scroll_y=50
    assert_eq!(
        compute_sticky_offset(item, container, viewport, (0.0, 0.0), insets),
        (0.0, 0.0)
    );
    assert_eq!(
        compute_sticky_offset(item, container, viewport, (0.0, 50.0), insets),
        (0.0, 0.0)
    );

    // Clamped while scrolling: scroll_y=200 -> visual y = 120 - 200 + 90 = 10
    assert_eq!(
        compute_sticky_offset(item, container, viewport, (0.0, 200.0), insets),
        (0.0, 90.0)
    );

    // Pushed out at container bottom: scroll_y=480 -> cb_max_y=460 -> delta=340, visual y=-20
    assert_eq!(
        compute_sticky_offset(item, container, viewport, (0.0, 480.0), insets),
        (0.0, 340.0)
    );
}

#[test]
fn row_patch_merges_and_applies_extended_layout_and_transform() {
    let mut store = NodeStore::new();
    let (cols1, cols3) = {
        let mut tx = store.tx();
        let n1 = tx.create();
        let n3 = tx.create();
        tx.edit::<GridLayout>(n1)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_minmax_zero_fr(1)])));
        tx.edit::<GridLayout>(n3)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_minmax_zero_fr(3)])));
        let mut ch = nativeview_store::ChangeSet::default();
        tx.commit_into(&mut ch);
        (
            store.row::<GridLayout>(n1).template_columns(),
            store.row::<GridLayout>(n3).template_columns(),
        )
    };

    let p1 = RowPatch::new()
        .display_grid()
        .grid_cols_id(cols1)
        .flex_basis_px(120.0)
        .aspect_ratio(16.0 / 9.0)
        .position(PositionMode::Sticky)
        .inset_top(Dimension::Points(12.0))
        .direction(LayoutDirection::Rtl)
        .padding_inline_start(16.0)
        .translate(4.0, 8.0);
    let p2 = RowPatch::new().grid_cols_id(cols3).scale(1.1);
    let mut merged = p1;
    merged.merge(&p2);

    let mut ext = LayoutExt::default();
    merged.apply_layout_ext_to(&mut ext);
    assert_eq!(ext.display, Display::Grid);
    assert_eq!(merged.get_res_id(GridLayout::TEMPLATE_COLUMNS), Some(cols3));
    let view = store.resource::<GridTracks>(cols3).unwrap();
    assert_eq!(
        view.iter().collect::<Vec<_>>(),
        vec![GridTrack::repeat_minmax_zero_fr(3)]
    );
    assert_eq!(ext.flex_basis, Dimension::Points(120.0));
    assert_close(ext.aspect_ratio.unwrap(), 16.0 / 9.0, 1e-5, "aspect");
    assert_eq!(ext.position, PositionMode::Sticky);
    assert_eq!(ext.insets.top, Dimension::Points(12.0));
    assert_eq!(ext.direction, Some(LayoutDirection::Rtl));
    assert_eq!(ext.padding_inline.start, Some(16.0));
    let tf = transform_from_patch(&merged).unwrap();
    assert_eq!(tf.translate_x, 4.0);
    assert_eq!(tf.translate_y, 8.0);
    assert_eq!(tf.scale_x, 1.1);
    assert_eq!(tf.scale_y, 1.1);
}

#[test]
fn snapshots_apply_patch_propagates_padding_phys_x_for_owned_and_view() {
    use nativeview_store::{FlatResource, RowPatchView};
    use nativeview_tables::snapshots::{apply_patch_to_layout_ext, apply_patch_view_to_layout_ext};
    use nativeview_tables::tables::Layout;

    let mut patch = RowPatch::new();
    patch
        .set(Layout::PADDING_INLINE_LOGICAL, true)
        .set(Layout::PADDING_LEFT, nativeview_store::Length::points(16.0))
        .set(Layout::PADDING_PHYS_LEFT, 59.0)
        .set(Layout::PADDING_PHYS_RIGHT, 12.0);

    let mut ext_owned = LayoutExt::default();
    apply_patch_to_layout_ext(&patch, &mut ext_owned);
    assert_eq!(ext_owned.padding_inline.start, Some(16.0));
    assert_eq!(ext_owned.padding_phys_x, (59.0, 12.0));
    assert!(!ext_owned.is_default());

    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let view = RowPatchView::from_words(&words).expect("valid patch view");
    let mut ext_view = LayoutExt::default();
    apply_patch_view_to_layout_ext(view, &mut ext_view);
    assert_eq!(ext_view.padding_inline.start, Some(16.0));
    assert_eq!(ext_view.padding_phys_x, (59.0, 12.0));

    // Negative / non-finite values sanitize to 0.0 and overwrite prior insets cleanly.
    let mut clear = RowPatch::new();
    clear
        .set(Layout::PADDING_PHYS_LEFT, f32::NAN)
        .set(Layout::PADDING_PHYS_RIGHT, -8.0);
    apply_patch_to_layout_ext(&clear, &mut ext_owned);
    assert_eq!(ext_owned.padding_phys_x, (0.0, 0.0));
}
