//! Skia-free consumer verification for `nativeview-compositor`: proves `CompositorScene`,
//! `SceneSyncEnv::minimal`, `DisplayList`, and a custom `ReplaySink` run end-to-end with
//! `CountingAlloc == 0` on warm replay & 120 Hz `COMPOSITE` updates without linking `skia-safe`.

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    materialize_scene_display_list, replay_scene_into, CompositorScene, DisplayList, LocalPaintOp,
    PaintOp, ReplaySink, SceneDirtyKind, SceneSyncEnv, SyncCommitParams,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Scroll, ScrollAxes, TextContent, Visual,
};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

/// Second Skia-free `ReplaySink` (distinct from `DisplayListSink` and `SkiaReplaySink`)
/// counting emitted primitives and verifying balanced scope push/pop transitions.
#[derive(Default)]
struct CountingReplaySink {
    opacity_depth: i32,
    transform_depth: i32,
    clip_depth: i32,
    fill_rects: usize,
    stroke_rects: usize,
    text_ops: usize,
    scrollbar_thumbs: usize,
    backdrops: usize,
    max_opacity_depth: i32,
    max_clip_depth: i32,
}

impl CountingReplaySink {
    fn reset(&mut self) {
        *self = Self::default();
    }
}

impl ReplaySink for CountingReplaySink {
    fn push_opacity(&mut self, _alpha: f32) {
        self.opacity_depth += 1;
        self.max_opacity_depth = self.max_opacity_depth.max(self.opacity_depth);
    }

    fn pop_opacity(&mut self) {
        self.opacity_depth -= 1;
    }

    fn push_transform(&mut self, _matrix: [f32; 6]) {
        self.transform_depth += 1;
    }

    fn pop_transform(&mut self) {
        self.transform_depth -= 1;
    }

    fn push_clip(&mut self, _rect: LayoutRect, _radius: f32) {
        self.clip_depth += 1;
        self.max_clip_depth = self.max_clip_depth.max(self.clip_depth);
    }

    fn pop_clip(&mut self) {
        self.clip_depth -= 1;
    }

    fn paint_local_op(
        &mut self,
        _scene: &CompositorScene,
        op: LocalPaintOp,
        _wx: f32,
        _wy: f32,
        _width: f32,
        _height: f32,
    ) {
        match op {
            LocalPaintOp::FillRoundedRect { .. }
            | LocalPaintOp::FillSnappedRect { .. }
            | LocalPaintOp::FillRoundedRectGradient { .. } => self.fill_rects += 1,
            LocalPaintOp::StrokeRoundedRect { .. } => self.stroke_rects += 1,
            LocalPaintOp::DrawText { .. } | LocalPaintOp::DrawParagraph { .. } => self.text_ops += 1,
            _ => {}
        }
    }

    fn paint_scrollbar_thumb(&mut self, _rect: LayoutRect, _radius: f32, _color: ColorRgba) {
        self.scrollbar_thumbs += 1;
    }

    fn paint_backdrop(&mut self, _rect: LayoutRect, _color: ColorRgba) {
        self.backdrops += 1;
    }
}

#[test]
fn skia_free_replay_sink_parity_and_zero_alloc_composite_replay() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let viewport = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 2.0,
    };

    let (scroll_box, card, label) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let scroll_box = tx.create();
        tx.edit::<Layout>(scroll_box)
            .width(Length::points(300.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(scroll_box)
            .overflow_y(Overflow::Scroll)
            .background(Rgba::rgb(30, 41, 59));
        tx.edit::<Scroll>(scroll_box).axes(ScrollAxes::Vertical);

        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(260.0))
            .height(Length::points(280.0));
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(51, 65, 85))
            .border_width(2.0)
            .border_color(Rgba::rgb(148, 163, 184))
            .opacity(0.85);

        let label = tx.create();
        tx.edit::<TextContent>(label).text("Skia-free compositor");

        tx.set_children(card, &[label]);
        tx.set_children(scroll_box, &[card]);
        tx.set_children(NodeId::ROOT, &[scroll_box]);
        tx.commit_into(&mut changes);
        (scroll_box, card, label)
    };

    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let outcome = layout_scene.commit_frame(&store, &changes);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    let kind = comp.sync_commit(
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
    assert_eq!(kind, SceneDirtyKind::LayoutOrTree);
    assert!(comp.is_initialized());

    // Materialize DisplayList and compare counts with our independent CountingReplaySink.
    let mut dl = DisplayList::default();
    materialize_scene_display_list(&comp, viewport.scale_factor, &mut dl);
    let dl_fills = dl
        .ops
        .iter()
        .filter(|op| matches!(op, PaintOp::FillRoundedRect { .. }))
        .count();
    let dl_strokes = dl
        .ops
        .iter()
        .filter(|op| matches!(op, PaintOp::StrokeRoundedRect { .. }))
        .count();
    let dl_texts = dl
        .ops
        .iter()
        .filter(|op| matches!(op, PaintOp::DrawText { .. } | PaintOp::DrawParagraph { .. }))
        .count();

    let mut sink = CountingReplaySink::default();
    replay_scene_into(&comp, &mut sink);
    assert_eq!(sink.opacity_depth, 0);
    assert_eq!(sink.transform_depth, 0);
    assert_eq!(sink.clip_depth, 0);
    assert!(sink.max_opacity_depth >= 1, "expected translucent card group opacity");
    assert!(sink.max_clip_depth >= 1, "expected scroll container clip");
    assert_eq!(sink.backdrops, 0);
    assert_eq!(sink.fill_rects + sink.scrollbar_thumbs + sink.backdrops, dl_fills);
    assert_eq!(sink.stroke_rects, dl_strokes);
    assert_eq!(sink.text_ops, dl_texts);
    assert_eq!(sink.text_ops, 1);

    // 120 Hz COMPOSITE opacity update must not emit chunks.
    let emitted_before = comp.stats().chunks_emitted;
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).opacity(0.6);
        tx.commit_into(&mut changes);
    }
    let outcome = layout_scene.commit_frame(&store, &changes);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    let kind = comp.sync_commit(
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
    assert_eq!(kind, SceneDirtyKind::CompositeOnly);
    assert_eq!(comp.stats().chunks_emitted, emitted_before);

    // Warm replay and warm 120 Hz scroll updates allocate zero heap bytes.
    layout_scene.set_scroll_offset_raw(scroll_box, 0.0, 24.0);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    assert!(comp.update_scroll(&env, scroll_box, 0.0, 24.0));
    sink.reset();
    replay_scene_into(&comp, &mut sink);

    let (_, stats) = measure_allocs(|| {
        for step in 0..32u32 {
            let y = (step as f32) * 2.0;
            let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
            assert!(comp.update_scroll(&env, scroll_box, 0.0, y));
            sink.reset();
            replay_scene_into(&comp, &mut sink);
            assert_eq!(sink.text_ops, 1);
            assert_eq!(sink.clip_depth, 0);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "warm update_scroll + replay_scene_into must perform 0 heap allocations, got {stats:?}"
    );

    // Open modal overlay paints its scrim through `ReplaySink::paint_backdrop`, never `paint_scrollbar_thumb`.
    let thumbs_before_modal = sink.scrollbar_thumbs;
    {
        let mut tx = store.tx();
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(modal).background(Rgba::rgb(241, 245, 249));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.set_children(NodeId::ROOT, &[scroll_box, modal]);
        tx.commit_into(&mut changes);
    }
    let outcome = layout_scene.commit_frame(&store, &changes);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    let _ = comp.sync_commit(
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
    sink.reset();
    replay_scene_into(&comp, &mut sink);
    assert_eq!(sink.backdrops, 1, "open modal overlay must dispatch paint_backdrop");
    assert_eq!(
        sink.scrollbar_thumbs, thumbs_before_modal,
        "modal backdrop must not route through paint_scrollbar_thumb"
    );
    let _ = label;
}

#[test]
fn ancestor_layout_direction_flip_invalidates_cached_descendant_plugin_is_rtl() {
    use nativeview_compositor::{CompositorPlugins, NoFrameHooks, PluginPaintPhase};
    use nativeview_tables::tables::Direction;

    struct DummyPlugin {
        target: NodeId,
    }
    impl CompositorPlugins for DummyPlugin {
        fn is_empty(&self) -> bool { false }
        fn has_slot(&self, _slot: nativeview_store::TableSlot) -> bool { true }
        fn active_mask(&self, _store: &NodeStore, id: NodeId) -> u128 {
            if id == self.target { 1 } else { 0 }
        }
        fn before_borders_mask(&self) -> u128 { 1 }
        fn foreground_mask(&self) -> u128 { 0 }
        fn suppresses_text_mask(&self) -> u128 { 0 }
    }

    #[derive(Default)]
    struct PluginRtlSink {
        seen: Vec<(NodeId, PluginPaintPhase, bool, bool)>,
    }
    impl ReplaySink for PluginRtlSink {
        fn push_opacity(&mut self, _: f32) {}
        fn pop_opacity(&mut self) {}
        fn push_transform(&mut self, _: [f32; 6]) {}
        fn pop_transform(&mut self) {}
        fn push_clip(&mut self, _: LayoutRect, _: f32) {}
        fn pop_clip(&mut self) {}
        fn paint_local_op(
            &mut self,
            _: &CompositorScene,
            op: LocalPaintOp,
            _: f32,
            _: f32,
            _: f32,
            _: f32,
        ) {
            if let LocalPaintOp::Plugin { node_id, phase, is_rtl, is_dark_color_scheme, .. } = op {
                self.seen.push((node_id, phase, is_rtl, is_dark_color_scheme));
            }
        }
        fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
        fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (anc, _mid, icon) = {
        let mut tx = store.tx();
        let anc = tx.create();
        let mid = tx.create();
        let icon = tx.create();
        tx.edit::<Layout>(anc)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .direction(Direction::Ltr);
        tx.edit::<Layout>(mid)
            .width(Length::points(100.0))
            .height(Length::points(50.0));
        tx.edit::<Layout>(icon)
            .width(Length::points(24.0))
            .height(Length::points(24.0));
        tx.set_children(mid, &[icon]);
        tx.set_children(anc, &[mid]);
        tx.set_children(NodeId::ROOT, &[anc]);
        tx.commit_into(&mut changes);
        (anc, mid, icon)
    };

    let viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let mut comp = CompositorScene::default();
    let plugins = DummyPlugin { target: icon };

    let sync_and_read = |store: &NodeStore,
                         changes: &ChangeSet,
                         layout_scene: &mut LaidOutScene<TaffyStoreLayout>,
                         comp: &mut CompositorScene| {
        let outcome = layout_scene.commit_frame(store, changes);
        let env = SceneSyncEnv {
            store,
            layout_scene,
            focused_node: None,
            frame_hooks: &NoFrameHooks,
            plugins: &plugins,
            plugin_epochs: &[],
            base_plugin_epoch: 0,
        };
        comp.sync_commit(
            &env,
            SyncCommitParams {
                changes,
                viewport,
                viewport_dirty: false,
                layout_ran: outcome.layout_ran,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
        let mut sink = PluginRtlSink::default();
        replay_scene_into(comp, &mut sink);
        sink.seen
    };

    assert_eq!(
        sync_and_read(&store, &changes, &mut layout_scene, &mut comp),
        vec![(icon, PluginPaintPhase::BeforeBorders, false, false)]
    );

    // Flip ONLY ancestor `Layout::direction` to RTL (descendant `icon` is untouched & same size).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(anc).direction(Direction::Rtl);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        sync_and_read(&store, &changes, &mut layout_scene, &mut comp),
        vec![(icon, PluginPaintPhase::BeforeBorders, true, false)],
        "flipping ancestor direction to RTL must re-emit cached descendant plugin op with is_rtl = true"
    );

    // Flip ancestor `Visual::color_scheme` to Dark (descendant `icon` is untouched).
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(anc).color_scheme(nativeview_tables::tables::ColorSchemeHint::Dark);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        sync_and_read(&store, &changes, &mut layout_scene, &mut comp),
        vec![(icon, PluginPaintPhase::BeforeBorders, true, true)],
        "flipping ancestor color_scheme to Dark must re-emit cached descendant plugin op with is_dark_color_scheme = true"
    );

    // Flip back to LTR + Light.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(anc).direction(Direction::Ltr);
        tx.edit::<Visual>(anc).color_scheme(nativeview_tables::tables::ColorSchemeHint::Light);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        sync_and_read(&store, &changes, &mut layout_scene, &mut comp),
        vec![(icon, PluginPaintPhase::BeforeBorders, false, false)],
        "flipping ancestor direction/color_scheme back to LTR/Light must re-emit cached descendant plugin op"
    );
}
