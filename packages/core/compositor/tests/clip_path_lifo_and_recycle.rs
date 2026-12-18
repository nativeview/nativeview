//! Verification for `PropertyTrees::clip_paths` free-list recycling (> 70,000 toggles),
//! strict LIFO `ReplaySink` clip-stack balance with escaping `position: fixed` descendants under
//! `clip-path`, and `CornerCurve::Continuous` propagation on `DisplayList` shadows & gradients.

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    ChunkIdx, ClipNode, CompositorScene, DisplayList, EffectNode, LocalPaintOp, PaintOp,
    PropertyTrees, ReplaySink, SceneSyncEnv, SyncCommitParams, TransformNode,
    materialize_scene_display_list, replay_scene_into,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, CornerCurve, Layout, Overflow, Position, Visual,
    register_core_tables,
};
use nativeview_tables::{BoxShape, BoxShapeRes, PolyVertex, pct};

#[test]
fn property_trees_clip_paths_recycles_over_70k_toggles_and_drops_arcs() {
    let mut props = PropertyTrees::default();
    props.push_slot(
        TransformNode::default(),
        ClipNode::default(),
        EffectNode::default(),
    );

    let pts: Arc<[PolyVertex]> = Arc::from([
        PolyVertex::new(pct(50.0), pct(0.0)),
        PolyVertex::new(pct(100.0), pct(100.0)),
        PolyVertex::new(pct(0.0), pct(100.0)),
    ]);
    for _ in 0..70_000u32 {
        PropertyTrees::set_clip_slot(
            &mut props.clip_slots,
            &mut props.free_clip_slots,
            &mut props.clips[0],
            Some(BoxShape::RoundedPolygon(Arc::clone(&pts))),
            None,
            0.0,
        );
        assert!(props.clips[0].has_clip_slot());
        assert!(props.clip_path(props.clips[0].clip_path_idx).is_some());
        assert_eq!(Arc::strong_count(&pts), 2);

        PropertyTrees::set_clip_slot(
            &mut props.clip_slots,
            &mut props.free_clip_slots,
            &mut props.clips[0],
            None,
            None,
            0.0,
        );
        assert!(!props.clips[0].has_clip_slot());
        assert_eq!(Arc::strong_count(&pts), 1, "polygon Arc must drop immediately on clear");
    }
    assert_eq!(props.clip_slots.len(), 1, "clip_slots slab must recycle without growing");
    assert_eq!(props.free_clip_slots.len(), 1);

    // `reset_slot` also releases the slot and drops the Arc immediately.
    PropertyTrees::set_clip_slot(
        &mut props.clip_slots,
        &mut props.free_clip_slots,
        &mut props.clips[0],
        Some(BoxShape::RoundedPolygon(Arc::clone(&pts))),
        None,
        0.0,
    );
    assert_eq!(Arc::strong_count(&pts), 2);
    props.reset_slot(ChunkIdx(0));
    assert!(!props.clips[0].has_clip_slot());
    assert_eq!(Arc::strong_count(&pts), 1, "reset_slot must drop polygon Arc immediately");
    assert_eq!(props.free_clip_slots.len(), 1);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopeTag {
    Opacity,
    Transform,
    Clip,
    ClipPath,
    FadingEdge,
}

#[derive(Default)]
struct LifoCheckingSink {
    stack: Vec<ScopeTag>,
    fixed_child_seen_with_clip_path: bool,
    fixed_child_seen_with_overflow_clip: bool,
    fixed_color: ColorRgba,
}

impl ReplaySink for LifoCheckingSink {
    fn push_opacity(&mut self, _: f32) { self.stack.push(ScopeTag::Opacity); }
    fn pop_opacity(&mut self) { assert_eq!(self.stack.pop(), Some(ScopeTag::Opacity), "non-LIFO pop_opacity"); }
    fn push_transform(&mut self, _: [f32; 6]) { self.stack.push(ScopeTag::Transform); }
    fn pop_transform(&mut self) { assert_eq!(self.stack.pop(), Some(ScopeTag::Transform), "non-LIFO pop_transform"); }
    fn push_clip(&mut self, _: LayoutRect, _: f32) { self.stack.push(ScopeTag::Clip); }
    fn pop_clip(&mut self) { assert_eq!(self.stack.pop(), Some(ScopeTag::Clip), "non-LIFO pop_clip"); }
    fn push_clip_path(&mut self, _: LayoutRect, _: &BoxShape) { self.stack.push(ScopeTag::ClipPath); }
    fn pop_clip_path(&mut self) { assert_eq!(self.stack.pop(), Some(ScopeTag::ClipPath), "non-LIFO pop_clip_path"); }
    fn push_fading_edge(&mut self, _: LayoutRect, _: nativeview_tables::tables::FadingEdgeExtents) {
        self.stack.push(ScopeTag::FadingEdge);
    }
    fn pop_fading_edge(&mut self) {
        assert_eq!(self.stack.pop(), Some(ScopeTag::FadingEdge), "non-LIFO pop_fading_edge");
    }
    fn paint_local_op(&mut self, _: &CompositorScene, op: LocalPaintOp, _: f32, _: f32, _: f32, _: f32) {
        if let LocalPaintOp::FillRoundedRect { color, .. } = op
            && color == self.fixed_color
        {
            self.fixed_child_seen_with_clip_path = self.stack.contains(&ScopeTag::ClipPath);
            self.fixed_child_seen_with_overflow_clip = self.stack.contains(&ScopeTag::Clip);
        }
    }
    fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
    fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
}

#[test]
fn clip_path_with_escaping_fixed_descendant_preserves_strict_lifo_stack() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let fixed_rgba = Rgba::rgb(220, 38, 38);
    {
        let mut tx = store.tx();
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(outer)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .background(Rgba::rgb(15, 23, 42));

        let mid = tx.create();
        tx.edit::<Layout>(mid)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(mid)
            .background(Rgba::rgb(30, 41, 59))
            .clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));

        let fixed_child = tx.create();
        tx.edit::<Layout>(fixed_child)
            .position(Position::Fixed)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(fixed_child).background(fixed_rgba);

        tx.set_children(mid, &[fixed_child]);
        tx.set_children(outer, &[mid]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
    }

    let viewport = Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 };
    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let outcome = layout_scene.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let mut sink = LifoCheckingSink {
        fixed_color: ColorRgba::from(fixed_rgba),
        ..Default::default()
    };
    replay_scene_into(&comp, &mut sink);
    assert!(sink.stack.is_empty(), "scope stack must be empty after replay: {:?}", sink.stack);
    assert!(
        sink.fixed_child_seen_with_clip_path,
        "escaping position:fixed child must still be clipped by ancestor clip-path"
    );
    assert!(
        !sink.fixed_child_seen_with_overflow_clip,
        "escaping position:fixed child must not be clipped by ancestor overflow:hidden"
    );
}

#[test]
fn display_list_propagates_continuous_corner_curve_on_shadow_and_gradient() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(card)
            .border_radius(20.0)
            .corner_curve(CornerCurve::Continuous)
            .box_shadows(Some(&BoxShadows::new(vec![BoxShadow::new(
                0.0,
                4.0,
                12.0,
                Rgba::new(0, 0, 0, 96),
            )])))
            .background_fill(Some(&BackgroundFillRes(BackgroundFill::linear(
                90.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::rgb(37, 99, 235)),
                    GradientStop::new(1.0, ColorRgba::rgb(16, 185, 129)),
                ],
            ))));
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
    }

    let viewport = Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 };
    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let outcome = layout_scene.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let mut dl = DisplayList::default();
    materialize_scene_display_list(&comp, 1.0, &mut dl);
    assert!(
        dl.ops.iter().any(|op| matches!(
            op,
            PaintOp::DrawShadow { corner_curve: CornerCurve::Continuous, .. }
        )),
        "expected DrawShadow with CornerCurve::Continuous in DisplayList"
    );
    assert!(
        dl.ops.iter().any(|op| matches!(
            op,
            PaintOp::FillRoundedRectGradient { corner_curve: CornerCurve::Continuous, .. }
        )),
        "expected FillRoundedRectGradient with CornerCurve::Continuous in DisplayList"
    );
}

#[test]
fn border_shape_emits_shape_ops_clip_outline_and_invalidates_dirty_cleanly() {
    use nativeview_engine::shape::{BoxShapeExt, Cutout};
    use nativeview_tables::shape::{BoxShape, BoxShapeRes, Corner};

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let shape = BoxShape::rect(16.0).cutout(Corner::TopLeft, Cutout::circle(36.0).gap(4.0));
    let card = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(180.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(30, 41, 59))
            .border_width(2.0)
            .border_color(Rgba::rgb(148, 163, 184))
            .outline_width(3.0)
            .outline_offset(2.0)
            .outline_color(Rgba::rgb(59, 130, 246))
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .border_shape(Some(&BoxShapeRes(shape.clone())))
            .box_shadows(Some(&BoxShadows::new(vec![
                BoxShadow::new(0.0, 4.0, 12.0, Rgba::new(0, 0, 0, 96)),
                BoxShadow {
                    offset_x: 0.0,
                    offset_y: 2.0,
                    blur_radius: 6.0,
                    spread_radius: 0.0,
                    color: Rgba::new(255, 255, 255, 64),
                    inset: true,
                },
            ])));
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(16, 185, 129));
        tx.set_children(card, &[child]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        card
    };

    let viewport = Viewport { width: 240.0, height: 200.0, scale_factor: 1.0 };
    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let outcome = layout_scene.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let mut dl = DisplayList::default();
    materialize_scene_display_list(&comp, 1.0, &mut dl);
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::DrawShapeShadow { inset: false, .. })));
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::FillShape { .. })));
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::DrawShapeShadow { inset: true, .. })));
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::StrokeShape { inset_px, .. } if *inset_px == 0.0)));
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::StrokeShape { inset_px, .. } if (*inset_px + 5.0).abs() < 1e-4)));
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::PushBorderShapeClip { border_width, .. } if (*border_width - 2.0).abs() < 1e-4)));
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::PopBorderShapeClip)));

    // All five shape ops of the card (2 shadows, fill, border, outline) share one arena slot, and
    // that sharing survives repeated re-emission plus arena compaction.
    let live_shapes = |comp: &CompositorScene| comp.arenas().shape_arena.iter().flatten().count();
    assert_eq!(live_shapes(&comp), 1);
    let compactions_before = comp.arenas().compactions;
    for i in 0..140u8 {
        {
            let mut tx = store.tx();
            tx.edit::<Visual>(card).border_color(Rgba::rgb(i, 163, 184));
            tx.commit_into(&mut changes);
        }
        let outcome = layout_scene.commit_frame(&store, &changes);
        let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes: &changes,
                viewport,
                viewport_dirty: false,
                layout_ran: outcome.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
        assert_eq!(live_shapes(&comp), 1);
    }
    assert!(comp.arenas().compactions != compactions_before, "expected shape arena compaction");
    materialize_scene_display_list(&comp, 1.0, &mut dl);
    let shape_ops = dl
        .ops
        .iter()
        .filter(|op| matches!(op, PaintOp::DrawShapeShadow { .. } | PaintOp::FillShape { .. } | PaintOp::StrokeShape { .. }))
        .count();
    assert_eq!(shape_ops, 5);

    // Clearing `Visual::border_shape` via dirty paint sync must revert to RoundedRect ops and clip.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).border_shape(None);
        tx.commit_into(&mut changes);
    }
    let outcome = layout_scene.commit_frame(&store, &changes);
    assert!(!outcome.layout_ran);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: false,
            layout_ran: false,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
    materialize_scene_display_list(&comp, 1.0, &mut dl);
    assert!(!dl.ops.iter().any(|op| matches!(op, PaintOp::FillShape { .. } | PaintOp::PushBorderShapeClip { .. })));
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::FillRoundedRect { .. })));
    assert!(dl.ops.iter().any(|op| matches!(op, PaintOp::PushClip { .. })));
}
