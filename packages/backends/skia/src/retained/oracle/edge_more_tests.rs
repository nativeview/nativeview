//! Edge-case parity & regression tests for [`super::CompositorScene`] (part 2):
//! - `SkiaTableRegistry` plugin parity
//! - Reparenting across different inherited typography & visibility + dynamic HiDPI scale changes
//! - In-place resource redefinition (gradient, box-shadow) + `CompositorFrameHook` composite & paint ticks
//! - Recycled `NodeId` generation ABA safety.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::wire::WireDecoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, TableSlot};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, DebugId, FlexDirection, Layout, Overflow, Overlay,
    OverlayFlags, OverlayLayer, OverlayPlacement, Position, TextContent, Typography, Visibility,
    Visual,
};
use nativeview_tables::transform::Transform2D;

use super::edge_tests::build_redefine_resource_frame;
use super::tests::{assert_scene_matches_fresh_display_list, physical_dims};
use crate::retained::SceneDirtyKind;
use nativeview_compositor::{CompositorFrameHook, TargetsOf};
use crate::table_system::fill_test_rect;
use crate::{PluginCanvas, SkiaBackend, SkiaTableSystem};

#[derive(nativeview_store::NvTable)]
#[nv_table(
    name = "nv.test.oracle_edge.plugin",
    storage = "sparse",
    flags = "publish"
)]
#[allow(dead_code)]
struct EdgePluginTable {
    #[effect(paint)]
    color: u32,
}

struct EdgePluginSystem;

impl crate::CompositorTableSystem for EdgePluginSystem {
    fn slot(&self) -> TableSlot {
        EdgePluginTable::slot()
    }
}

impl SkiaTableSystem for EdgePluginSystem {
    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<EdgePluginTable>(node) else {
            return false;
        };
        let rect = (0.0, 0.0, target.width(), target.height());
        fill_test_rect(target, rect, ColorRgba::from_u32(row.color()));
        true
    }
}

/// Minimal `CompositorFrameHook` exercising both paint (bg + text color) and composite (opacity +
/// transform) dirty collection + `set_reduced_motion` without depending on `nativeview-motion`.
struct TestAnimHook<const COMPOSITE: bool> {
    node: NodeId,
    phase: f32,
    active: bool,
}

impl<const COMPOSITE: bool> CompositorFrameHook for TestAnimHook<COMPOSITE> {
    fn register_tables(&self) {}
    fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
    fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
    fn advance(&mut self, dt_s: f32) -> bool {
        if !self.active || dt_s <= 0.0 {
            return false;
        }
        self.phase = (self.phase + dt_s * 5.0).min(1.0);
        if self.phase >= 1.0 {
            self.active = false;
        }
        true
    }
    fn advance_collecting(
        &mut self,
        dt_s: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        if !self.advance(dt_s) {
            return false;
        }
        if COMPOSITE {
            composite_dirty.push(self.node);
        } else {
            paint_dirty.push(self.node);
        }
        true
    }
    fn needs_next_frame(&self) -> bool {
        self.active
    }
    fn set_reduce_animations(&mut self, reduced: bool) -> bool {
        if reduced && self.active {
            self.phase = 1.0;
            self.active = false;
            true
        } else {
            false
        }
    }
    fn set_reduce_animations_collecting(
        &mut self,
        _store: &NodeStore,
        reduced: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        if !self.set_reduce_animations(reduced) {
            return false;
        }
        composite_dirty.push(self.node);
        paint_dirty.push(self.node);
        true
    }
    fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        if node == self.node && self.phase > 0.0 {
            if COMPOSITE {
                style.opacity = 1.0 - 0.5 * self.phase;
            } else {
                let p = self.phase;
                style.background = ColorRgba::rgb(
                    (20.0 + 200.0 * p) as u8,
                    (40.0 + 160.0 * p) as u8,
                    (80.0 - 40.0 * p) as u8,
                );
                style.text_color = ColorRgba::rgb(
                    (255.0 - 200.0 * p) as u8,
                    240,
                    (255.0 - 75.0 * p) as u8,
                );
            }
        }
    }
    fn overrides_text_color(&self, node: NodeId) -> bool {
        node == self.node && !COMPOSITE && self.phase > 0.0
    }
    fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        if node == self.node && COMPOSITE && self.phase > 0.0 {
            Some(Transform2D::translate(20.0 * self.phase, 0.0))
        } else {
            target
        }
    }
    fn reset(&mut self) {
        self.active = false;
        self.phase = 0.0;
    }
}

#[test]
fn table_plugin_parity() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(EdgePluginSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 120.0,
            height: 80.0,
            scale_factor: 1.0,
        },
    );

    let plug_node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(80.0))
            .flex_direction(FlexDirection::Row);
        let plug = tx.create();
        tx.edit::<Layout>(plug)
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<EdgePluginTable>(plug)
            .color(ColorRgba::rgb(120, 80, 240).to_u32());
        tx.set_children(NodeId::ROOT, &[plug]);
        tx.commit_into(&mut changes);
        plug
    };
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 80, "plugin init");

    {
        let mut tx = store.tx();
        tx.edit::<EdgePluginTable>(plug_node)
            .color(ColorRgba::rgb(250, 180, 20).to_u32());
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("update plugin");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 120, 80, "updated plugin");
}

#[test]
fn reparenting_typography_visibility_and_dynamic_hidpi_scale_changes() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 180.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );

    let (p1, p2, child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(180.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row);
        let p1 = tx.create();
        tx.edit::<Layout>(p1)
            .width(Length::points(90.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(p1).visibility(Visibility::Hidden);
        tx.edit::<Typography>(p1)
            .color(Rgba::rgb(240, 50, 50))
            .font_size(14.0);

        let p2 = tx.create();
        tx.edit::<Layout>(p2)
            .width(Length::points(90.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(p2).visibility(Visibility::Visible);
        tx.edit::<Typography>(p2)
            .color(Rgba::rgb(50, 230, 120))
            .font_size(11.0);

        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(80.0))
            .height(Length::points(30.0));
        tx.edit::<TextContent>(child).text("Moved");
        tx.set_children(p1, &[child]);
        tx.set_children(NodeId::ROOT, &[p1, p2]);
        tx.commit_into(&mut changes);
        (p1, p2, child)
    };
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 100, "before reparent");

    // Reparent `child` from hidden/red p1 into visible/green p2.
    {
        let mut tx = store.tx();
        tx.set_children(p1, &[]);
        tx.set_children(p2, &[child]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("reparent");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 100, "after reparent");

    // Dynamic HiDPI scale changes: 1.0 -> 2.0 -> 1.25.
    for scale in [2.0f32, 1.25f32] {
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 180.0,
                height: 100.0,
                scale_factor: scale,
            },
        );
        backend
            .commit(&store, &ChangeSet::default())
            .expect("scale commit");
        assert_scene_matches_fresh_display_list(
            &mut backend,
            &store,
            180,
            100,
            &format!("scale {scale}"),
        );
    }
}

#[test]
fn in_place_resource_redef_gradient_shadow_frame_hook_and_recycled_node_id_aba() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 180.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let (grad_node, anim_node, comp_node, temp_node) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(180.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column);

        let grad_node = tx.create();
        tx.edit::<Layout>(grad_node)
            .width(Length::points(120.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(grad_node)
            .background_fill_ephemeral(&BackgroundFillRes(BackgroundFill::linear(
                0.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                    GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
                ],
            )))
            .box_shadows_ephemeral(&BoxShadows::new(vec![BoxShadow::new(
                2.0,
                2.0,
                3.0,
                Rgba::new(0, 0, 0, 128),
            )]));

        let anim_node = tx.create();
        tx.edit::<Layout>(anim_node)
            .width(Length::points(120.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(anim_node).background(Rgba::rgb(20, 40, 80));
        tx.edit::<Typography>(anim_node).color(Rgba::rgb(255, 255, 255));
        tx.edit::<TextContent>(anim_node).text("Color Tick");

        let comp_node = tx.create();
        tx.edit::<Layout>(comp_node)
            .width(Length::points(120.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(comp_node).background(Rgba::rgb(59, 130, 246));

        let temp_node = tx.create();
        tx.edit::<Layout>(temp_node)
            .width(Length::points(120.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(temp_node).background(Rgba::rgb(240, 20, 20));
        tx.edit::<TextContent>(temp_node).text("Gen 1");

        tx.set_children(NodeId::ROOT, &[grad_node, anim_node, comp_node, temp_node]);
        tx.commit_into(&mut changes);
        (grad_node, anim_node, comp_node, temp_node)
    };
    backend.register_frame_hook(TestAnimHook::<false> {
        node: anim_node,
        phase: 0.0,
        active: true,
    });
    backend.register_frame_hook(TestAnimHook::<true> {
        node: comp_node,
        phase: 0.0,
        active: true,
    });
    backend.commit(&store, &changes).expect("init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "res+hook init");

    // 1. In-place gradient & box-shadow resource redefinition via Op::DefineResources.
    let grad_rid = store.row::<Visual>(grad_node).background_fill();
    let shadow_rid = store.row::<Visual>(grad_node).box_shadows();
    let grad_frame = build_redefine_resource_frame(
        grad_rid,
        &BackgroundFillRes(BackgroundFill::linear(
            90.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(16, 185, 129)),
                GradientStop::new(1.0, ColorRgba::rgb(245, 158, 11)),
            ],
        )),
    );
    let shadow_frame = build_redefine_resource_frame(
        shadow_rid,
        &BoxShadows::new(vec![
            BoxShadow::new(4.0, 5.0, 6.0, Rgba::new(255, 0, 128, 204)),
            BoxShadow::new(1.0, 2.0, 3.0, Rgba::new(0, 0, 0, 180)).inset(),
        ]),
    );
    let mut dec = WireDecoder::default();
    {
        let mut tx = store.tx();
        dec.apply(&mut tx, &grad_frame).expect("redef grad");
        dec.apply(&mut tx, &shadow_frame).expect("redef shadow");
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("in-place res redef");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "in-place grad+shadow");

    // 2. Precede CompositorFrameHook paint+composite tick with a `CompositeOnly` commit so the
    //    `last_dirty_kind == PaintOnly` check genuinely falsifies a stale dirty tier!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(comp_node).opacity(0.95);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("preceding composite");
    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::CompositeOnly)
    );
    assert!(backend.advance_animations(&store, 0.1));
    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::PaintOnly)
    );
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "frame hook tick");
    backend.set_reduce_animations(&store, true);
    assert!(!backend.needs_next_frame());
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "reduced motion snap");

    // 3. Recycled NodeId index with bumped generation (ABA safety across frame recycling).
    let old_idx = temp_node.index();
    {
        let mut tx = store.tx();
        tx.remove(temp_node);
        tx.set_children(NodeId::ROOT, &[grad_node, anim_node, comp_node]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("aba remove");
    assert!(backend.scene().live_chunk_idx(temp_node).is_none());

    let recycled_node = {
        let mut tx = store.tx();
        let replacement = tx.create();
        tx.edit::<Layout>(replacement)
            .width(Length::points(120.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(replacement).background(Rgba::rgb(34, 197, 94));
        tx.edit::<TextContent>(replacement).text("Gen 2");
        tx.set_children(
            NodeId::ROOT,
            &[grad_node, anim_node, comp_node, replacement],
        );
        tx.commit_into(&mut changes);
        replacement
    };
    backend.commit(&store, &changes).expect("aba replace");
    assert_eq!(
        recycled_node.index(),
        old_idx,
        "test setup expects NodeStore to recycle freed slot index"
    );
    assert_ne!(recycled_node, temp_node);
    assert!(
        backend.scene().live_chunk_idx(temp_node).is_none(),
        "stale generation NodeId MUST NOT alias live recycled chunk"
    );
    assert!(backend.scene().live_chunk_idx(recycled_node).is_some());
    assert_scene_matches_fresh_display_list(&mut backend, &store, 180, 120, "recycled NodeId ABA");

    // Keep physical_dims helper explicitly exercised.
    assert_eq!(physical_dims(180, 120, 1.5), (270, 180));
}

#[test]
fn top_layer_overlay_and_modal_scrim_match_fresh_display_list_oracle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 160.0,
            scale_factor: 1.0,
        },
    );

    let ov = {
        let mut tx = store.tx();
        let bg = tx.create();
        tx.edit::<Layout>(bg)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(bg).background(Rgba::rgb(37, 99, 235));

        let clipper = tx.create();
        tx.edit::<Layout>(clipper)
            .position(Position::Absolute)
            .inset_left(Length::points(110.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(clipper)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .background(Rgba::rgb(71, 85, 105));
        tx.edit::<DebugId>(clipper).id("oracle-anchor");

        let ov = tx.create();
        tx.edit::<Layout>(ov)
            .position(Position::Fixed)
            .width(Length::points(90.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(ov).background(Rgba::rgb(16, 185, 129));
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Popover)
            .anchor_id("oracle-anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(6.0)
            .options(OverlayFlags::NONE);

        tx.set_children(clipper, &[ov]);
        tx.set_children(NodeId::ROOT, &[bg, clipper]);
        tx.commit_into(&mut changes);
        ov
    };

    backend.commit(&store, &changes).expect("closed init");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 240, 160, "overlay closed");

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov).options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("open popover");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 240, 160, "overlay popover");

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov).layer(OverlayLayer::Modal);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("modal overlay");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 240, 160, "overlay modal scrim");

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov).options(OverlayFlags::NONE);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("re-closed");
    assert_scene_matches_fresh_display_list(&mut backend, &store, 240, 160, "overlay re-closed");
}

