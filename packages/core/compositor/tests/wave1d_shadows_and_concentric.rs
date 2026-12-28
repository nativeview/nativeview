//! Integration tests for Wave 1D `nativeview-compositor` changes:
//! - CSS back-to-front reverse emission order for outer and inset `box-shadow` lists.
//! - `BorderStyle::None` and `ResolvedBoxBorders::uniform_width()` inset shadow border width.
//! - Paint-only concentric dirty re-emission (`changed_concentric()`).

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    CompositorScene, LocalPaintOp, SceneSyncEnv, SyncCommitParams,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, SceneDirtyKind, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{
    BorderStyle, BoxBorders, BoxShadow, BoxShadows, CornerRadiusMode, DashPattern, Layout,
    Overflow, Visual, register_core_tables,
};

const VP: Viewport = Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 };

#[test]
fn outer_and_inset_shadows_emit_in_css_reverse_order() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let c0 = ColorRgba::rgb(220, 38, 38);
    let c1 = ColorRgba::rgb(37, 99, 235);
    let i0 = ColorRgba::rgb(22, 163, 74);
    let i1 = ColorRgba::rgb(234, 179, 8);

    let card = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(120.0)).height(Length::points(80.0));
        let shadows = BoxShadows::new([
            BoxShadow { offset_x: 1.0, offset_y: 1.0, blur_radius: 4.0, spread_radius: 0.0, color: Rgba::from(c0), inset: false },
            BoxShadow { offset_x: 2.0, offset_y: 2.0, blur_radius: 8.0, spread_radius: 0.0, color: Rgba::from(c1), inset: false },
            BoxShadow { offset_x: 3.0, offset_y: 3.0, blur_radius: 4.0, spread_radius: 0.0, color: Rgba::from(i0), inset: true },
            BoxShadow { offset_x: 4.0, offset_y: 4.0, blur_radius: 8.0, spread_radius: 0.0, color: Rgba::from(i1), inset: true },
        ]);
        tx.edit::<Visual>(n).background(Rgba::WHITE).box_shadows(Some(&shadows));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VP);
    layout.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport: VP,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let meta = comp.chunk_for_node(card).expect("card chunk");
    let outer_ops = &comp.arenas().ops
        [meta.shadow_start as usize..(meta.shadow_start as usize + meta.shadow_len.get() as usize)];
    let outer_colors: Vec<ColorRgba> = outer_ops
        .iter()
        .filter_map(|op| match *op {
            LocalPaintOp::DrawShadow { color, inset: false, .. } => Some(color),
            _ => None,
        })
        .collect();
    assert_eq!(outer_colors, vec![c1, c0], "outer shadows must emit back-to-front (index 1 before 0)");

    let body_ops = &comp.arenas().ops
        [meta.op_start as usize..(meta.op_start as usize + meta.op_len.get() as usize)];
    let inset_colors: Vec<ColorRgba> = body_ops
        .iter()
        .filter_map(|op| match *op {
            LocalPaintOp::DrawShadow { color, inset: true, .. } => Some(color),
            _ => None,
        })
        .collect();
    assert_eq!(inset_colors, vec![i1, i0], "inset shadows must emit back-to-front (index 1 before 0)");
}

#[test]
fn inset_shadow_uses_zero_width_for_border_style_none_and_uniform_width_for_box_borders() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let inset = BoxShadows::new([BoxShadow {
        offset_x: 0.0,
        offset_y: 2.0,
        blur_radius: 4.0,
        spread_radius: 0.0,
        color: Rgba::BLACK,
        inset: true,
    }]);

    let (none_border, per_side) = {
        let mut tx = store.tx();
        let a = tx.create();
        tx.edit::<Layout>(a).width(Length::points(100.0)).height(Length::points(60.0));
        tx.edit::<Visual>(a)
            .border_width(8.0)
            .border_style(BorderStyle::None)
            .box_shadows(Some(&inset));

        let b = tx.create();
        tx.edit::<Layout>(b).width(Length::points(100.0)).height(Length::points(60.0));
        let mut bb = BoxBorders::EMPTY;
        bb.set_side_width(3, 2.0);
        tx.edit::<Visual>(b)
            .border_width(8.0)
            .border_style(BorderStyle::Solid)
            .box_borders(Some(&bb))
            .box_shadows(Some(&inset));

        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VP);
    layout.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport: VP,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let inset_bw_of = |id: NodeId| -> f32 {
        let meta = comp.chunk_for_node(id).expect("chunk");
        let body = &comp.arenas().ops
            [meta.op_start as usize..(meta.op_start as usize + meta.op_len.get() as usize)];
        body.iter()
            .find_map(|op| match *op {
                LocalPaintOp::DrawShadow { border_width, inset: true, .. } => Some(border_width),
                _ => None,
            })
            .expect("inset shadow op")
    };
    assert_eq!(inset_bw_of(none_border), 0.0, "BorderStyle::None must pass 0.0 inset border width");
    assert_eq!(inset_bw_of(per_side), 2.0, "per-side BoxBorders must pass ResolvedBoxBorders::uniform_width()");
}

#[test]
fn paint_only_concentric_update_reemits_dirty_descendant_chunk_and_clip_slot() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer, inner) = {
        let mut tx = store.tx();
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Visual>(outer).border_radius(24.0).background(Rgba::WHITE);

        let inner = tx.create();
        tx.edit::<Layout>(inner)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(inner)
            .background(Rgba::rgb(30, 64, 175))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .corner_radius_mode(CornerRadiusMode::Concentric);

        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, inner)
    };

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VP);
    layout.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    {
        let env = SceneSyncEnv::minimal(&store, &layout, None);
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &changes,
                viewport: VP,
                viewport_dirty: true,
                layout_ran: true,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
    }

    let read_fill_radii = |c: &CompositorScene, id: NodeId| -> [f32; 4] {
        let meta = c.chunk_for_node(id).expect("inner chunk");
        let ops = &c.arenas().ops
            [meta.op_start as usize..(meta.op_start as usize + meta.op_len.get() as usize)];
        let shape_idx = ops
            .iter()
            .find_map(|op| match *op {
                LocalPaintOp::FillShape { shape_idx, .. } => Some(shape_idx),
                _ => None,
            })
            .expect("FillShape op");
        match c.arenas().shape_arena[shape_idx as usize].as_ref().expect("shape") {
            BoxShape::Rect { corners } => corners.map(|cn| cn.radius.px),
            other => panic!("expected BoxShape::Rect, got {other:?}"),
        }
    };
    assert_eq!(read_fill_radii(&comp, inner), [16.0; 4]);

    // Paint-only edit on `outer` radius (24 -> 36) without touching `inner` directly.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(outer).border_radius(36.0);
        tx.commit_into(&mut changes);
    }
    let out = layout.commit_frame(&store, &changes);
    assert!(!out.layout_ran);
    assert_eq!(layout.changed_concentric(), &[inner]);

    let kind = {
        let env = SceneSyncEnv::minimal(&store, &layout, None);
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &changes,
                viewport: VP,
                viewport_dirty: false,
                layout_ran: out.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        )
    };
    assert_eq!(kind, SceneDirtyKind::PaintOnly);
    assert_eq!(read_fill_radii(&comp, inner), [28.0; 4]);

    let clip = comp.clip_for_node(inner).expect("inner clip");
    let (clip_shape, _smooth) =
        comp.props().border_shape(clip.clip_path_idx).expect("inner clip border_shape");
    match clip_shape {
        BoxShape::Rect { corners } => assert_eq!(corners.map(|cn| cn.radius.px), [28.0; 4]),
        other => panic!("expected BoxShape::Rect clip, got {other:?}"),
    }
}

#[test]
fn incremental_layout_delta_sync_stays_incremental_with_clipping_concentric_node() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer, inner) = {
        let mut tx = store.tx();
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Visual>(outer).border_radius(24.0).background(Rgba::WHITE);

        let inner = tx.create();
        tx.edit::<Layout>(inner)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0));
        tx.edit::<Visual>(inner)
            .background(Rgba::rgb(30, 64, 175))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .corner_radius_mode(CornerRadiusMode::Concentric);

        let sibling = tx.create();
        tx.edit::<Layout>(sibling).width(Length::points(40.0)).height(Length::points(40.0));
        tx.edit::<Visual>(sibling).background(Rgba::rgb(220, 38, 38));

        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer, sibling]);
        tx.commit_into(&mut changes);
        (outer, inner)
    };

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VP);
    layout.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    {
        let env = SceneSyncEnv::minimal(&store, &layout, None);
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &changes,
                viewport: VP,
                viewport_dirty: true,
                layout_ran: true,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
    }
    assert!(comp.clip_for_node(inner).is_some(), "concentric clipping node must have a clip");
    let prev_inc = comp.stats().layout_incremental_paths;
    let prev_full = comp.stats().layout_tree_syncs;

    // Resize `outer` without changing tree structure: `has_border_shape` parity keeps sync incremental.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(outer).width(Length::points(240.0));
        tx.commit_into(&mut changes);
    }
    let out = layout.commit_frame(&store, &changes);
    assert!(out.layout_ran);
    {
        let env = SceneSyncEnv::minimal(&store, &layout, None);
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &changes,
                viewport: VP,
                viewport_dirty: false,
                layout_ran: out.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
    }
    assert_eq!(
        comp.stats().layout_incremental_paths,
        prev_inc + 1,
        "layout delta sync must take incremental path with clipping concentric node",
    );
    assert_eq!(
        comp.stats().layout_tree_syncs,
        prev_full,
        "clipping concentric node must not force a full layout tree rebuild",
    );
}

#[test]
fn uniform_borders_with_custom_dash_pattern_emit_stroke_box_borders() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let pat = DashPattern::rounded_even(6.0, 4.0);
    let avatar = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(64.0)).height(Length::points(64.0));
        let mut bb = BoxBorders::EMPTY;
        bb.set_dash(pat);
        tx.edit::<Visual>(n)
            .border_width(2.0)
            .border_color(Rgba::BLACK)
            .border_style(BorderStyle::Dashed)
            .border_radius(32.0)
            .box_borders(Some(&bb));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VP);
    layout.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport: VP,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let meta = comp.chunk_for_node(avatar).expect("avatar chunk");
    let ops = &comp.arenas().ops
        [meta.op_start as usize..(meta.op_start as usize + meta.op_len.get() as usize)];
    assert!(
        !ops.iter().any(|op| matches!(
            op,
            LocalPaintOp::StrokeRoundedRect { .. } | LocalPaintOp::StrokeShape { .. }
        )),
        "uniform border with custom DashPattern must not bypass StrokeBoxBorders: {ops:?}",
    );
    let borders_idx = ops
        .iter()
        .find_map(|op| match *op {
            LocalPaintOp::StrokeBoxBorders { borders_idx, .. } => Some(borders_idx),
            _ => None,
        })
        .expect("expected StrokeBoxBorders op for dashed uniform border");
    let resolved = comp.arenas().box_borders_arena[borders_idx as usize]
        .expect("resolved box borders in arena");
    assert_eq!(resolved.dash, Some(pat));
}
