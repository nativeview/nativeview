//! Global-allocator (`CountingAlloc`) zero-allocation hot-path guard for `nativeview-tables`:
//! 2D affine transforms, normalized gradient sampling, zero-copy `RowPatchView` snapshot
//! application, steady-state `RowPatch` transactions, `effective_text_color`, and flat
//! `NodeStore` resource view iteration.

use std::hint::black_box;

use nativeview_abi::ColorRgba;
use nativeview_store::{
    ChangeSet, FlatResource, NodeId, NodeStore, Rgba, RowPatch, RowPatchView, ValidatedWords,
};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::shape::{BoxShape, DimCoord};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, BackgroundFillView, BoxBorders, BoxShadow, BoxShadows,
    DashPattern, GridLayout, GridTracks, Layout as LayoutTable, MaskImage, MaskImageRes,
    MaskImageView, Typography, Visual,
};
use nativeview_tables::{
    affine_concat, affine_inverse_map_point, affine_map_point, effective_text_color,
    sample_normalized_stops, BackgroundFill, GradientStop, StylePatchExt, Transform2D,
};

use nativeview_test_support::count_allocs;

#[test]
fn transforms_gradients_patch_views_and_row_patches_allocate_zero_bytes() {
    register_core_tables();
    let stops = [
        GradientStop::new(0.0, ColorRgba::rgb(37, 99, 235)),
        GradientStop::new(0.5, ColorRgba::rgb(139, 92, 246)),
        GradientStop::new(1.0, ColorRgba::rgb(16, 185, 129)),
    ];
    let t1 = Transform2D {
        translate_x: 24.0,
        translate_y: 12.0,
        scale_x: 1.25,
        scale_y: 1.25,
        rotate_deg: 15.0,
        ..Transform2D::IDENTITY
    };
    let t2 = Transform2D {
        translate_x: -8.0,
        translate_y: 32.0,
        scale_x: 0.9,
        scale_y: 0.9,
        rotate_deg: -5.0,
        ..Transform2D::IDENTITY
    };

    let patch = RowPatch::new()
        .bg(ColorRgba::rgb(15, 23, 42))
        .opacity(0.85)
        .flex_row()
        .width_px(240.0)
        .padding(16.0)
        .rotate(12.0);
    let patch_alt = RowPatch::new()
        .bg(ColorRgba::rgb(30, 41, 59))
        .opacity(0.75)
        .flex_col()
        .width_px(260.0)
        .padding(12.0)
        .rotate(0.0);
    let mut patch_words = Vec::new();
    assert!(patch.write_words(&mut patch_words));
    let patch_view = RowPatchView::from_words(&patch_words).expect("valid patch view");
    let mut patch_alt_words = Vec::new();
    assert!(patch_alt.write_words(&mut patch_alt_words));
    let patch_alt_view = RowPatchView::from_words(&patch_alt_words).expect("valid alt patch view");

    // Pre-populate a NodeStore with flat resources & warm layout/visual/typography columns.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (node, leaf) = {
        let mut tx = store.tx();
        let n = tx.create();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.set_children(n, &[child]);
        tx.edit::<LayoutTable>(n);
        tx.edit::<Typography>(n).color(Rgba::rgb(226, 232, 240));
        tx.edit::<Visual>(n)
            .box_shadows(Some(&BoxShadows::new(vec![BoxShadow::new(
                0.0,
                4.0,
                12.0,
                Rgba::new(0, 0, 0, 64),
            )])))
            .background_fill(Some(&BackgroundFillRes(BackgroundFill::linear(
                90.0,
                stops.to_vec(),
            ))));
        tx.edit::<GridLayout>(n)
            .template_columns(Some(&GridTracks::new(vec![
                GridTrack::Px(120.0),
                GridTrack::Fr(1.0),
            ])));
        tx.commit_into(&mut changes);
        (n, child)
    };

    // Warm typed RowPatch write path once so table rows & dirty lists have steady-state capacity.
    for p in [patch_view, patch_alt_view] {
        let mut tx = store.tx();
        tx.apply_row_patch(node, p);
        tx.commit_into(&mut changes);
    }

    let ((acc, bg_stops_seen), allocs) = count_allocs(|| {
        let mut sum = 0u64;
        let mut bg_stops = 0usize;
        for step in 0..32 {
            let m1 = black_box(&t1).to_matrix_2d(100.0, 50.0);
            let m2 = black_box(&t2).to_matrix_2d(100.0, 50.0);
            let m = affine_concat(&m1, &m2);
            let p = affine_map_point(&m, 50.0, 25.0);
            let _ = black_box(affine_inverse_map_point(&m, p.0, p.1));

            // 3D projective Mat4 composition, backface culling, and unprojection (0 allocs).
            let t3d = Transform2D::perspective(800.0)
                .with_rotate_x(15.0)
                .with_rotate_y(45.0)
                .with_translate_z(20.0)
                .preserve_3d()
                .backface_hidden();
            let m3 = black_box(&t3d).to_surface_matrix_3d(10.0, 20.0, 200.0, 120.0);
            let _ = black_box(m3.is_backface(110.0, 80.0));
            if let Some((sx, sy)) = m3.map_point_2d(110.0, 80.0) {
                let _ = black_box(m3.unproject_point_2d(sx, sy));
            }

            for i in 0..8 {
                let c = sample_normalized_stops(black_box(&stops), i as f32 / 7.0);
                sum = sum.wrapping_add(u64::from(c.to_u32()));
            }

            // Zero-alloc inherited text color walk + flat resource views from NodeStore.
            sum = sum.wrapping_add(u64::from(effective_text_color(&store, leaf).0));
            let v = store.row::<Visual>(node);
            if let Some(sh) = store.resource::<BoxShadows>(v.box_shadows()) {
                for s in sh.iter() {
                    sum = sum.wrapping_add(u64::from(s.color.0));
                }
            }
            if let Some(bg) = store.resource::<BackgroundFillRes>(v.background_fill()) {
                match bg {
                    BackgroundFillView::Solid(c) => {
                        sum = sum.wrapping_add(u64::from(c.to_u32()));
                    }
                    BackgroundFillView::WideSolid(c) => {
                        sum = sum.wrapping_add(u64::from(c.r.to_bits()));
                    }
                    BackgroundFillView::Linear { angle_deg, stops } => {
                        sum = sum.wrapping_add(u64::from(angle_deg.to_bits()));
                        for stop in stops.iter() {
                            bg_stops += 1;
                            sum = sum.wrapping_add(u64::from(stop.color.to_u32()));
                        }
                    }
                    BackgroundFillView::Radial { radius, stops, .. } => {
                        sum = sum.wrapping_add(u64::from(radius.to_bits()));
                        for stop in stops.iter() {
                            bg_stops += 1;
                            sum = sum.wrapping_add(u64::from(stop.color.to_u32()));
                        }
                    }
                    BackgroundFillView::Conic { start_angle_rad, stops, .. } => {
                        sum = sum.wrapping_add(u64::from(start_angle_rad.to_bits()));
                        for stop in stops.iter() {
                            bg_stops += 1;
                            sum = sum.wrapping_add(u64::from(stop.color.to_u32()));
                        }
                    }
                }
            }
            if let Some(gl) = store.try_row::<GridLayout>(node)
                && let Some(tracks) = store.resource::<GridTracks>(gl.template_columns())
            {
                sum = sum.wrapping_add(tracks.iter().count() as u64);
            }

            // Steady-state typed RowPatch application directly onto warm NodeStore rows.
            let active = if step % 2 == 0 { patch_view } else { patch_alt_view };
            let mut tx = store.tx();
            tx.apply_row_patch(node, active);
            tx.commit_into(&mut changes);
        }
        (sum, bg_stops)
    });

    black_box(acc);
    assert_eq!(bg_stops_seen, 32 * stops.len(), "BackgroundFillRes stops must be iterated");
    assert_eq!(
        allocs, 0,
        "steady-state nativeview-tables hot paths (transforms, gradients, patch views, flat resources, typed RowPatch tx) must allocate 0 bytes"
    );
}

#[test]
fn descriptor_validated_resources_validate_and_read_without_allocating() {
    fn words<R: FlatResource>(resource: &R) -> Vec<u32> {
        let mut out = Vec::new();
        assert!(resource.write_words(&mut out));
        out
    }
    let stops: Vec<GradientStop> = (0..64)
        .map(|i| GradientStop::new(i as f32 / 63.0, ColorRgba::rgb(i, 0, 0)))
        .collect();
    let gradient = words(&MaskImageRes(MaskImage::radial(0.5, 0.5, 1.0, 1.0, stops)));
    let image = words(&MaskImageRes(MaskImage::image("/masks/\u{fc}ml\u{e4}ut.png")));
    let cutout = words(&MaskImageRes(MaskImage::cutout_clipped([
        BoxShape::Capsule,
        BoxShape::Circle {
            cx: DimCoord::pct(50.0),
            cy: DimCoord::pct(50.0),
            radius: DimCoord::px(10.0),
        },
    ])));
    let mut bb = BoxBorders::EMPTY;
    bb.set_dash(DashPattern::rounded_even(8.0, 4.0));
    let dash_borders = words(&bb);
    let shadows = words(&BoxShadows::new(vec![BoxShadow::new(1.0, 2.0, 1e6, Rgba(7)); 64]));
    let filters = words(&FilterListRes(FilterList::from_slice(&[Filter::Blur(4.0), Filter::Sepia(1.0)])));
    let truncated = &gradient[..gradient.len() - 1];

    let (read, allocs) = count_allocs(|| {
        let mut read = 0u64;
        for mask in [&gradient, &image, &cutout] {
            match ValidatedWords::<MaskImageRes>::try_new(mask).map(MaskImageRes::view) {
                Some(MaskImageView::Radial { stops, .. }) => {
                    read += stops.iter().map(|s| u64::from(s.color.to_u32())).sum::<u64>();
                }
                Some(MaskImageView::Image { uri, .. }) => read += uri.len() as u64,
                Some(MaskImageView::Cutout { shapes, .. }) => {
                    for sh in shapes.iter().rev() {
                        read += u64::from(!sh.is_none());
                    }
                }
                _ => return None,
            }
        }
        let bbv = ValidatedWords::<BoxBorders>::try_new(&dash_borders).map(BoxBorders::view)?;
        read += u64::from(bbv.dash().is_some());
        let shadows = ValidatedWords::<BoxShadows>::try_new(&shadows).map(BoxShadows::view)?;
        read += shadows.iter().rev().filter(|s| s.blur_radius == 256.0).count() as u64;
        let filters = ValidatedWords::<FilterListRes>::try_new(&filters).map(FilterListRes::view)?;
        read += filters.stages().len() as u64;
        (!MaskImageRes::validate(truncated)).then_some(read)
    });
    assert!(read.is_some_and(|r| black_box(r) > 64), "every record is read");
    assert_eq!(allocs, 0);
}
