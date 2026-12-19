//! Deep unit & edge-case tests for `Transform2D`, `LayoutExt`, CSS Grid tracks/placement,
//! RTL logical inline edges, `compute_sticky_offset`, and table-generic `RowPatch` overlays.

use nativeview_abi::{Dimension, EdgeInsets};
use nativeview_store::NodeStore;
use nativeview_tables::layout_ext::{
    compute_sticky_offset, LayoutDirection, LogicalInlineEdges, PositionInsets,
};
use nativeview_tables::transform::{affine_concat, Transform2D};
use nativeview_tables::{RowPatch, StylePatchExt};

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
fn transform3d_mat4_projection_unprojection_and_backface_culling() {
    use nativeview_store::{FlatResource, RowPatchView};
    use nativeview_tables::tables::{BackfaceVisibility, Transform, TransformStyle};
    use nativeview_tables::transform::Mat4;

    // 1. Perspective + rotateY(45) forward/unproject roundtrip on a 200x100 card at (100, 50).
    let card = Transform2D::perspective(800.0)
        .with_rotate_y(45.0)
        .with_rotate_x(-12.0)
        .with_translate_z(24.0)
        .preserve_3d()
        .backface_hidden();
    assert!(!card.is_identity());
    assert!(card.has_3d());
    assert!(card.has_perspective());
    assert!(card.has_transform_ops());
    let m = card.to_surface_matrix_3d(100.0, 50.0, 200.0, 100.0);
    assert!(!m.is_backface(200.0, 100.0), "45 deg Y rotation must be front-facing");
    for (lx, ly) in [(110.0, 60.0), (200.0, 100.0), (290.0, 140.0)] {
        let (sx, sy) = m.map_point_2d(lx, ly).expect("in front of camera");
        let (ux, uy) = m.unproject_point_2d(sx, sy).expect("invertible homography");
        assert_close(ux, lx, 1e-3, "unproject x");
        assert_close(uy, ly, 1e-3, "unproject y");
    }

    // 2. Perspective foreshortening: at rotateY(45), left edge (x=100) comes toward viewer (+Z)
    // and right edge (x=300) recedes (-Z), so left edge height > right edge height in screen space.
    let ry45 = Transform2D::perspective(600.0).with_rotate_y(45.0);
    let m45 = ry45.to_surface_matrix_3d(100.0, 50.0, 200.0, 100.0);
    let tl = m45.map_point_2d(100.0, 50.0).unwrap();
    let bl = m45.map_point_2d(100.0, 150.0).unwrap();
    let tr = m45.map_point_2d(300.0, 50.0).unwrap();
    let br = m45.map_point_2d(300.0, 150.0).unwrap();
    assert!(
        (bl.1 - tl.1) > (br.1 - tr.1) + 5.0,
        "left edge must appear taller than receding right edge: left={} right={}",
        bl.1 - tl.1,
        br.1 - tr.1
    );

    // 3. Card flip: stage perspective + preserve-3d flipper + front + back (rotateY 180).
    let stage_p = Transform2D::perspective(1000.0)
        .to_child_perspective_matrix(100.0, 50.0, 200.0, 100.0)
        .expect("stage produces child perspective");
    let back_local = Transform2D::rotate_y(180.0).to_surface_matrix_3d(100.0, 50.0, 200.0, 100.0);

    for (angle, front_back, back_back) in [
        (0.0, false, true),
        (45.0, false, true),
        (90.0, true, true),
        (135.0, true, false),
        (180.0, true, false),
    ] {
        let flipper = Transform2D::rotate_y(angle)
            .preserve_3d()
            .to_surface_matrix_3d(100.0, 50.0, 200.0, 100.0);
        let front_world = stage_p.mul(&flipper);
        let back_world = front_world.mul(&back_local);
        assert_eq!(
            front_world.is_backface(200.0, 100.0),
            front_back,
            "front backface at angle={angle}"
        );
        assert_eq!(
            back_world.is_backface(200.0, 100.0),
            back_back,
            "back backface at angle={angle}"
        );
    }

    // 4. Pure negative 2D scale (`scaleX(-1)`) is NOT back-facing per CSS Transforms 2.
    let mirror = Transform2D::scale_xy(-1.0, 1.0).to_surface_matrix_3d(0.0, 0.0, 100.0, 100.0);
    assert!(!mirror.is_backface(50.0, 50.0));
    // Behind-camera translateZ >= perspective is culled.
    let behind = Mat4::perspective(200.0).mul(&Mat4::translation(0.0, 0.0, 250.0));
    assert!(behind.is_backface(0.0, 0.0));
    assert!(behind.map_point_2d(0.0, 0.0).is_none());

    // 5. StylePatchExt 3D fields roundtrip through RowPatchView.
    let mut words = Vec::new();
    assert!(
        RowPatch::new()
            .rotate_x(20.0)
            .rotate_y(180.0)
            .translate_z(40.0)
            .perspective(900.0)
            .perspective_origin(0.25, 0.75)
            .preserve_3d()
            .backface_hidden()
            .write_words(&mut words)
    );
    let view = RowPatchView::from_words(&words).unwrap();
    assert_eq!(view.get_prop(Transform::ROTATE_X), Some(20.0));
    assert_eq!(view.get_prop(Transform::ROTATE_Y), Some(180.0));
    assert_eq!(view.get_prop(Transform::TRANSLATE_Z), Some(40.0));
    assert_eq!(view.get_prop(Transform::PERSPECTIVE), Some(900.0));
    assert_eq!(view.get_prop(Transform::PERSPECTIVE_ORIGIN_X), Some(0.25));
    assert_eq!(view.get_prop(Transform::PERSPECTIVE_ORIGIN_Y), Some(0.75));
    assert_eq!(view.get_prop(Transform::TRANSFORM_STYLE), Some(TransformStyle::Preserve3d));
    assert_eq!(view.get_prop(Transform::BACKFACE_VISIBILITY), Some(BackfaceVisibility::Hidden));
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
