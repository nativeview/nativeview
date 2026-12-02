//! Strict zero-allocation (`CountingAlloc`) guards for Slice 4C retained `CompositorScene`
//! 120 Hz `COMPOSITE` hot paths (scroll with sticky/opacity/transform/frame-hook, opacity+transform
//! commits including on hook-tracked nodes, in-place `z_index` reorder, `SkiaFrameHook`
//! opacity+transform animation ticks, and Skia CPU raster replay).
//!
//! Run with `--test-threads=1` so the global allocator counter observes only this test's thread.

use std::hint::black_box;
use std::sync::Mutex;

use nve_abi::{ColorRgba, EventSet, InteractionEvent, SurfaceId};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, NveTable, Rgba, TableSlot};
use nve_tables::paint::{BackgroundFill, GradientStop};
use nve_tables::snapshots::VisualSnapshot;
use nve_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, ContainerType, Display, FlexDirection, Image,
    ImageFit, ImageSrc, Interaction, Isolation, Layout, Overflow, Position, Scroll, TextContent,
    Transform, Typography, Visual,
};
use nve_tables::transform::Transform2D;
use skia_safe::{Color, Color4f, Paint, Rect};

use nve_backend_skia::image_cache::ImageCache;
use nve_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SceneDirtyKind, SkiaBackend, SkiaFrameHook,
    PluginCanvas, SkiaTableSystem, TargetsOf,
};

/// Warm Skia CPU raster frame target: the real frame path (`render_scene_cached_with_plugins`
/// on a persistent surface) plus a reused readback buffer.
struct RasterFrame {
    surface: CpuSkiaSurface,
    buf: PixelBuffer,
}

impl RasterFrame {
    fn new(width: u32, height: u32) -> Self {
        Self {
            surface: CpuSkiaSurface::new(width, height).expect("cpu skia surface"),
            buf: PixelBuffer::new(width, height),
        }
    }

    fn render(&mut self, backend: &mut SkiaBackend, store: &NodeStore) {
        let (scene, registry) = backend.scene_paint_parts();
        self.surface
            .render_scene_cached_with_plugins(
                scene,
                1.0,
                ColorRgba::BLACK,
                Some((store, registry)),
            )
            .expect("render scene");
        self.surface.copy_to_pixel_buffer(&mut self.buf).expect("readback");
    }
}

use nve_test_support::count_allocs;
nve_test_support::install_counting_allocator!();

static SERIAL_TEST: Mutex<()> = Mutex::new(());

/// Lightweight local `SkiaFrameHook` driving composite-only (`opacity` + `transform`) animations
/// without depending on `nve-motion`.
struct TestCompositeHook {
    target: NodeId,
    active: bool,
    opacity: f32,
    tx: f32,
}

impl TestCompositeHook {
    fn new(target: NodeId) -> Self {
        Self { target, active: false, opacity: 1.0, tx: 0.0 }
    }
}

impl SkiaFrameHook for TestCompositeHook {
    fn register_tables(&self) {}

    fn after_commit(&mut self, _store: &NodeStore, changes: &ChangeSet, targets: TargetsOf<'_>) {
        if changes.touched.contains(&self.target) {
            let t = targets(self.target);
            if (t.visual.opacity - self.opacity).abs() > 1e-4
                || (t.transform.translate_x - self.tx).abs() > 1e-4
            {
                self.active = true;
            }
        }
    }

    fn sync_nodes(&mut self, _store: &NodeStore, _dirty: &[NodeId], _targets: TargetsOf<'_>) {}

    fn advance(&mut self, dt_s: f32) -> bool {
        if !self.active || !(dt_s.is_finite() && dt_s > 0.0) {
            return false;
        }
        self.opacity = (self.opacity - dt_s * 1.2).max(0.2);
        self.tx = (self.tx + dt_s * 60.0).min(40.0);
        true
    }

    fn advance_collecting(
        &mut self,
        dt_s: f32,
        composite_dirty: &mut Vec<NodeId>,
        _paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        if self.advance(dt_s) {
            composite_dirty.push(self.target);
            true
        } else {
            false
        }
    }

    fn needs_next_frame(&self) -> bool { self.active }
    fn set_reduced_motion(&mut self, _reduced: bool) -> bool { false }

    fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        if self.active && node == self.target {
            style.opacity = self.opacity;
        }
    }

    fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        if self.active && node == self.target {
            Some(Transform2D::translate(self.tx, 0.0))
        } else {
            target
        }
    }

    fn reset(&mut self) {
        self.active = false;
        self.opacity = 1.0;
        self.tx = 0.0;
    }
}

/// Rich 1,000-node scroll scene with `Position::Sticky`, translucent, transformed, and hook nodes.
fn build_1000_node_rich_scroll_scene() -> (
    NodeStore,
    ChangeSet,
    SkiaBackend,
    NodeId,
    NodeId,
    NodeId,
    Vec<NodeId>,
) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
    );

    let (scroll, sticky, anim_node, cards) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(320.0)).height(Length::points(240.0));
        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(320.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

        let sticky = tx.create();
        tx.edit::<Layout>(sticky)
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .width(Length::points(300.0))
            .height(Length::points(24.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(sticky).background(Rgba::rgb(30, 58, 138)).z_index(Some(10));

        let mut children = Vec::with_capacity(1001);
        children.push(sticky);
        let mut cards = Vec::with_capacity(1000);
        for i in 0..1000usize {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(300.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            let v = tx.edit::<Visual>(c)
                .background(Rgba::rgb((i & 255) as u8, 80, 140))
                .border_radius(4.0);
            if i % 8 == 1 {
                v.opacity(0.75);
            }
            if i % 8 == 2 {
                tx.edit::<Transform>(c).translate_x(3.0);
            }
            children.push(c);
            cards.push(c);
        }

        let anim_node = cards[3];
        tx.edit::<Visual>(anim_node).opacity(1.0);
        tx.edit::<Transform>(anim_node).translate_x(0.0);

        tx.set_children(scroll, &children);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, sticky, anim_node, cards)
    };
    backend.register_frame_hook(TestCompositeHook::new(anim_node));
    backend.commit(&store, &changes).expect("initial 1k commit");
    (store, changes, backend, scroll, sticky, anim_node, cards)
}

#[test]
fn counting_alloc_probe_detects_real_heap_allocation() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let ((), allocs) = count_allocs(|| {
        let v: Vec<u8> = black_box(vec![42u8; 128]);
        black_box(v);
    });
    assert!(allocs >= 1, "CountingAlloc positive probe must observe heap allocs, got {allocs}");
}

#[test]
fn scroll_120hz_fast_path_and_skia_replay_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (store, _changes, mut backend, scroll, sticky, _anim_node, _cards) =
        build_1000_node_rich_scroll_scene();
    let mut frame = RasterFrame::new(320, 240);

    backend.set_scroll_offset(&store, scroll, 0.0, 16.0);
    frame.render(&mut backend, &store);
    let pixels_before = frame.buf.pixels().to_vec();
    let emitted_before = backend.scene().stats().chunks_emitted;
    let fast_before = backend.scene().stats().scroll_fast_paths;

    let ((), allocs) = count_allocs(|| {
        for step in 1..=10u32 {
            backend.set_scroll_offset(&store, scroll, 0.0, (step as f32) * 32.0);
            frame.render(&mut backend, &store);
        }
    });

    assert_eq!(backend.scene().stats().scroll_fast_paths, fast_before + 10);
    assert_eq!(backend.scene().stats().chunks_emitted, emitted_before);
    assert_ne!(frame.buf.pixels(), pixels_before.as_slice());
    let sticky_tf = backend.scene().transform_for_node(sticky).expect("sticky chunk live");
    assert!(sticky_tf.sticky_y > 0.0, "sticky header must update (got {})", sticky_tf.sticky_y);
    assert_eq!(allocs, 0, "10x 120 Hz scroll + Skia raster replay must perform 0 allocs, got {allocs}");
}

#[test]
fn composite_only_opacity_transform_and_hook_node_commit_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut store, mut changes, mut backend, _scroll, _sticky, anim_node, cards) =
        build_1000_node_rich_scroll_scene();
    let target = cards[0];

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(target).opacity(0.9);
        tx.edit::<Transform>(target).translate_x(4.0);
        tx.edit::<Visual>(anim_node).opacity(0.8);
        tx.edit::<Transform>(anim_node).translate_x(6.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warmup composite");
    let emitted_before = backend.scene().stats().chunks_emitted;
    let comp_before = backend.scene().stats().composite_fast_paths;

    let ((), allocs) = count_allocs(|| {
        for step in 1..=10u32 {
            let mut tx = store.tx();
            tx.edit::<Visual>(target).opacity(0.5 + (step as f32) * 0.04);
            tx.edit::<Transform>(target).translate_x((step as f32) * 2.0);
            tx.edit::<Visual>(anim_node).opacity(0.4 + (step as f32) * 0.05);
            tx.edit::<Transform>(anim_node).translate_x((step as f32) * 3.0);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("composite commit succeeds");
        }
    });

    assert_eq!(backend.scene().stats().last_dirty_kind, Some(SceneDirtyKind::CompositeOnly));
    assert_eq!(backend.scene().stats().composite_fast_paths, comp_before + 10);
    assert_eq!(backend.scene().stats().chunks_emitted, emitted_before);
    let eff = backend.scene().effect_for_node(target).expect("target effect live");
    assert!((eff.opacity - 0.9).abs() < 1e-4, "opacity mismatch: {}", eff.opacity);
    let tf = backend.scene().transform_for_node(target).expect("target transform live");
    assert!((tf.local_transform.translate_x - 20.0).abs() < 1e-4);
    assert_eq!(allocs, 0, "10x COMPOSITE-only commits must perform 0 allocs, got {allocs}");
}

#[test]
fn composite_only_z_index_reorder_1000_nodes_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut store, mut changes, mut backend, scroll, _sticky, _anim_node, cards) =
        build_1000_node_rich_scroll_scene();
    let target = cards[0];

    // Make `scroll` a real SC with 1,000 mixed-z cards so in-place resort genuinely sorts 1,000+ items.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(scroll).isolation(Isolation::Isolate);
        for (i, &c) in cards.iter().enumerate() {
            tx.edit::<Visual>(c).z_index(Some(((i * 7) % 13) as i32 - 6));
        }
        tx.edit::<Visual>(target).z_index(Some(2));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warmup 1000-item z_index scope");
    let sc_idx = backend.scene().stacking_plan().node_to_scope[scroll.index()];
    assert!(
        backend.scene().stacking_plan().scopes[sc_idx.index()].items_len.get() >= 1000,
        "z_index zero-alloc test must resort a >=1000-item scope"
    );
    let emitted_before = backend.scene().stats().chunks_emitted;
    let items_len_before = backend.scene().ordered_items_len();

    let ((), allocs) = count_allocs(|| {
        for step in 1..=10i32 {
            let mut tx = store.tx();
            tx.edit::<Visual>(target).z_index(Some(if step % 2 == 0 { 5 } else { -1 }));
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("z_index composite commit succeeds");
        }
    });

    assert_eq!(backend.scene().stats().last_dirty_kind, Some(SceneDirtyKind::CompositeOnly));
    assert_eq!(backend.scene().stats().chunks_emitted, emitted_before);
    assert_eq!(backend.scene().ordered_items_len(), items_len_before);
    let item_idx = backend
        .scene()
        .stacking_plan()
        .item_idx_for_node(target)
        .expect("live target item");
    assert_eq!(backend.scene().stacking_plan().ordered_items[item_idx].z_index.0, 5);
    assert_eq!(allocs, 0, "10x z_index reorders must perform 0 allocs, got {allocs}");
}

#[test]
fn advance_animations_opacity_and_transform_120hz_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut store, mut changes, mut backend, _scroll, _sticky, anim_node, _cards) =
        build_1000_node_rich_scroll_scene();
    let mut frame = RasterFrame::new(320, 240);

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(anim_node).opacity(0.2);
        tx.edit::<Transform>(anim_node).translate_x(40.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("trigger hook");
    assert!(backend.needs_next_frame());

    assert!(backend.advance_animations(&store, 1.0 / 120.0));
    frame.render(&mut backend, &store);
    let emitted_before = backend.scene().stats().chunks_emitted;
    let op_before = backend.scene().effect_for_node(anim_node).expect("live").opacity;

    let ((), allocs) = count_allocs(|| {
        for _ in 0..10 {
            assert!(backend.advance_animations(&store, 1.0 / 120.0));
            frame.render(&mut backend, &store);
        }
    });

    let op_after = backend.scene().effect_for_node(anim_node).expect("live").opacity;
    assert!(op_after < op_before, "animated opacity must progress ({op_before} -> {op_after})");
    assert_eq!(backend.scene().stats().chunks_emitted, emitted_before);
    assert_eq!(allocs, 0, "10x animation ticks + Skia raster replay must perform 0 allocs, got {allocs}");
}

#[derive(NveTable)]
#[nve_table(name = "nve.test.compositor_zero_alloc.plugin", storage = "sparse")]
#[allow(dead_code)]
struct RichPluginTable {
    #[effect(paint)]
    color: u32,
}

struct RichPluginSystem;

/// Fills `(x, y, w, h)` (node-local logical units) on a plugin canvas.
fn fill(target: &PluginCanvas<'_>, (x, y, w, h): (f32, f32, f32, f32), c: ColorRgba) {
    let paint = Paint::new(Color4f::from(Color::from_argb(c.a, c.r, c.g, c.b)), None);
    target.canvas().draw_rect(Rect::from_xywh(x, y, w, h), &paint);
}

impl SkiaTableSystem for RichPluginSystem {
    fn slot(&self) -> TableSlot {
        RichPluginTable::slot()
    }
    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let Some(row) = store.try_row::<RichPluginTable>(node) else {
            return false;
        };
        let (w, h) = (target.width().min(16.0), target.height().min(16.0));
        fill(target, (0.0, 0.0, w, h), ColorRgba::from_u32(row.color()));
        true
    }
}

/// Extends warm retained-scene zero-alloc guard to cover `DrawText`, `DrawImage`,
/// `FillRoundedRectGradient`, `DrawShadow` (outer + inset), and `Plugin` ops together.
#[test]
fn warm_retained_scene_replay_covers_text_image_gradient_shadows_and_plugin_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let img_uri = "nve-test://compositor-zero-alloc-rich-img";
    ImageCache::shared()
        .insert_raw_rgba(img_uri, 8, 8, vec![180u8; 8 * 8 * 4])
        .expect("insert test image");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(RichPluginSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        },
    );

    let scroll = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0));
        let scroll = tx.create();
        tx.edit::<Layout>(scroll)
            .width(Length::points(320.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll);
        tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(260.0))
            .height(Length::points(64.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(card)
            .border_radius(8.0)
            .border_width(2.0)
            .border_color(Rgba::rgb(148, 163, 184))
            .background_fill(Some(BackgroundFillRes(BackgroundFill::linear(
                90.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::rgb(37, 99, 235)),
                    GradientStop::new(1.0, ColorRgba::rgb(16, 185, 129)),
                ],
            ))))
            .box_shadows(Some(BoxShadows::new(vec![
                BoxShadow::new(0.0, 4.0, 8.0, Rgba::new(0, 0, 0, 180)),
                BoxShadow::new(0.0, 3.0, 6.0, Rgba::new(15, 23, 42, 180)).inset(),
            ])));

        let img_node = tx.create();
        tx.edit::<Layout>(img_node)
            .width(Length::points(48.0))
            .height(Length::points(48.0))
            .flex_shrink(0.0);
        tx.edit::<Image>(img_node)
            .src(Some(ImageSrc::Url(img_uri.to_owned())))
            .fit(ImageFit::Cover);

        let text_node = tx.create();
        tx.edit::<Layout>(text_node)
            .width(Length::points(240.0))
            .height(Length::points(32.0))
            .flex_shrink(0.0);
        tx.edit::<Typography>(text_node)
            .font_size(14.0)
            .color(Rgba::WHITE);
        tx.edit::<TextContent>(text_node).text("Warm Retained Text");

        let plugin_node = tx.create();
        tx.edit::<Layout>(plugin_node)
            .width(Length::points(48.0))
            .height(Length::points(48.0))
            .flex_shrink(0.0);
        tx.edit::<RichPluginTable>(plugin_node)
            .color(ColorRgba::rgb(250, 204, 21).to_u32());

        let filler = tx.create();
        tx.edit::<Layout>(filler)
            .width(Length::points(260.0))
            .height(Length::points(300.0))
            .flex_shrink(0.0);

        tx.set_children(scroll, &[card, img_node, text_node, plugin_node, filler]);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        scroll
    };
    backend.commit(&store, &changes).expect("commit rich scene");

    // Skia raster replay: warm up then assert 0 allocations across scroll + replay.
    let mut frame = RasterFrame::new(320, 240);
    backend.set_scroll_offset(&store, scroll, 0.0, 4.0);
    frame.render(&mut backend, &store);
    let pixels_before = frame.buf.pixels().to_vec();
    let ((), raster_allocs) = count_allocs(|| {
        for step in 1..=4u32 {
            backend.set_scroll_offset(&store, scroll, 0.0, (step as f32) * 8.0);
            frame.render(&mut backend, &store);
        }
    });
    assert_ne!(
        frame.buf.pixels(),
        pixels_before.as_slice(),
        "warm Skia scroll replay must actually move rendered pixels"
    );
    assert_eq!(
        raster_allocs, 0,
        "warm Skia raster replay of gradient+outer/inset shadows+image+text+plugin must perform 0 allocs"
    );

    {
        let mut surface = CpuSkiaSurface::new(320, 240).expect("cpu skia surface");
        // Cold warm-up populates TextBlob, ImageSlotHandle, Plugin texture, and MaskFilter caches.
        {
            let (scene, reg) = backend.scene_paint_parts();
            surface
                .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
                .expect("cold rich skia scene");
        }
        surface.reset_cache_stats();
        let ((), skia_allocs) = count_allocs(|| {
            for step in 1..=5u32 {
                backend.set_scroll_offset(&store, scroll, 0.0, (step as f32) * 6.0);
                let (scene, reg) = backend.scene_paint_parts();
                surface
                    .render_scene_cached_with_plugins(
                        scene,
                        1.0,
                        ColorRgba::BLACK,
                        Some((&store, reg)),
                    )
                    .expect("warm rich skia scene");
            }
        });
        let st = surface.cache_stats();
        assert_eq!(st.text_blob_misses, 0);
        assert!(st.text_blob_hits >= 5);
        assert_eq!(st.image_misses, 0);
        assert_eq!(st.image_fast_hits, 5);
        assert_eq!(st.plugin_recordings, 0);
        assert_eq!(st.plugin_hits, 5);
        assert_eq!(st.mask_filter_misses, 0);
        assert_eq!(st.mask_filter_hits, 5, "inset shadow must hit blur mask-filter cache");
        assert_eq!(st.shadow_tile_misses, 0);
        assert_eq!(st.shadow_tile_hits, 5, "outer shadow must hit 9-slice tile cache");
        assert_eq!(
            skia_allocs, 0,
            "warm Skia CPU replay of gradient+outer/inset shadows+image+text+plugin must perform 0 Rust heap allocs"
        );
    }
}

#[test]
fn skia_cpu_scene_warm_scroll_replay_zero_rust_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());

    let (store, _changes, mut backend, scroll, _sticky, _anim_node, _cards) =
        build_1000_node_rich_scroll_scene();
    let mut surface = CpuSkiaSurface::new(320, 240).expect("cpu skia surface");
    let mut before_buf = PixelBuffer::new(320, 240);
    let mut after_buf = PixelBuffer::new(320, 240);

    // Warm up one scroll + Skia render.
    backend.set_scroll_offset(&store, scroll, 0.0, 24.0);
    surface
        .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::BLACK, None)
        .expect("warm skia scene");
    surface
        .copy_to_pixel_buffer(&mut before_buf)
        .expect("readback before");
    let fast_before = backend.scene().stats().scroll_fast_paths;

    let ((), allocs) = count_allocs(|| {
        for step in 1..=5u32 {
            backend.set_scroll_offset(&store, scroll, 0.0, (step as f32) * 40.0);
            surface
                .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::BLACK, None)
                .expect("warm skia scene render");
        }
    });

    surface
        .copy_to_pixel_buffer(&mut after_buf)
        .expect("readback after");
    assert_eq!(backend.scene().stats().scroll_fast_paths, fast_before + 5);
    assert_ne!(
        before_buf.pixels(),
        after_buf.pixels(),
        "Skia CPU scrolled output must actually change"
    );
    assert_eq!(
        allocs, 0,
        "warm Skia CPU CompositorScene scroll replay must perform 0 Rust heap allocations, got {allocs}"
    );
}

#[test]
fn composite_sc_flip_and_skia_hit_test_1000_nodes_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut store, mut changes, mut backend, _scroll, _sticky, _anim_node, cards) =
        build_1000_node_rich_scroll_scene();
    let target = cards[0];
    let mut frame = RasterFrame::new(320, 240);
    {
        let mut tx = store.tx();
        for &c in &cards {
            tx.edit::<Interaction>(c).listeners(EventSet::one(InteractionEvent::Press));
        }
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("attach hit listeners");
    }

    // Warm up both Non-SC <-> Real-SC rebuild path, Skia raster replay, and real-hit Skia hit_test.
    for op in [0.5f32, 1.0f32] {
        let mut tx = store.tx();
        tx.edit::<Visual>(target)
            .opacity(op)
            .z_index(if op < 1.0 { Some(0) } else { None });
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("warmup sc flip");
        frame.render(&mut backend, &store);
        assert!(
            backend.hit_test(&store, 20.0, 30.0).is_some(),
            "hit_test zero-alloc guard must resolve a real Some(...) target"
        );
    }

    let emitted_before = backend.scene().stats().chunks_emitted;
    let mut all_hit = true;
    let ((), allocs) = count_allocs(|| {
        for step in 0..10u32 {
            let mut tx = store.tx();
            if step % 2 == 0 {
                tx.edit::<Visual>(target).opacity(0.5).z_index(Some(0));
            } else {
                tx.edit::<Visual>(target).opacity(1.0).z_index(None);
            }
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("sc flip commit");
            all_hit &= black_box(backend.hit_test(&store, 20.0, 30.0)).is_some();
            frame.render(&mut backend, &store);
        }
    });
    assert!(all_hit, "every hit_test iteration must return Some(...)");

    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::CompositeOnly)
    );
    assert_eq!(
        backend.scene().stats().chunks_emitted,
        emitted_before,
        "Non-SC <-> Real-SC flip must re-emit 0 paint chunks"
    );
    assert_eq!(
        allocs, 0,
        "10x 1,000-node SC-flip + Skia hit_test + Skia raster replay must perform 0 allocs, got {allocs}"
    );
}

#[test]
fn incremental_layout_delta_1000_nodes_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let target = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .width(Length::points(320.0))
            .height(Length::points(240.0));
        let mut panels = Vec::with_capacity(20);
        let mut target = NodeId::NULL;
        for p in 0..20usize {
            let panel = tx.create();
            tx.edit::<Layout>(panel)
                .display(Display::Block)
                .width(Length::points(320.0))
                .height(Length::points(12.0))
                .container_type(ContainerType::Size);
            let mut cards = Vec::with_capacity(50);
            for c in 0..50usize {
                let card = tx.create();
                tx.edit::<Layout>(card)
                    .display(Display::Block)
                    .width(Length::points(160.0))
                    .height(Length::points(10.0));
                tx.edit::<Visual>(card)
                    .background(Rgba::rgb(((p * 50 + c) & 255) as u8, 80, 140))
                    .border_radius(2.0);
                if p == 0 && c == 0 {
                    target = card;
                }
                cards.push(card);
            }
            tx.set_children(panel, &cards);
            panels.push(panel);
        }
        tx.set_children(NodeId::ROOT, &panels);
        tx.commit_into(&mut changes);
        target
    };

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("init 1k block");

    let mut headless_only = nve_backend_headless::HeadlessBackend::new();
    headless_only.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
    );
    headless_only.commit(&store, &changes).expect("init headless 1k block");

    // Warm up incremental layout delta buffers identically on both.
    for step in 0..3u32 {
        let mut tx = store.tx();
        tx.edit::<Layout>(target).width(Length::points(if step % 2 == 0 { 180.0 } else { 160.0 }));
        tx.commit_into(&mut changes);
        headless_only.commit(&store, &changes).expect("warmup headless");
        backend.commit(&store, &changes).expect("warmup layout delta");
    }

    let inc_before = backend.scene().stats().layout_incremental_paths;
    let full_before = backend.scene().stats().layout_tree_syncs;
    let emitted_before = backend.scene().stats().chunks_emitted;
    let mut tx_allocs = 0usize;
    let mut layout_allocs = 0usize;
    let mut total_commit_allocs = 0usize;
    for step in 0..6u32 {
        let ((), a_tx) = count_allocs(|| {
            let mut tx = store.tx();
            tx.edit::<Layout>(target)
                .width(Length::points(if step % 2 == 0 { 200.0 } else { 160.0 }));
            tx.commit_into(&mut changes);
        });
        let ((), a_layout) = count_allocs(|| {
            headless_only.commit(&store, &changes).expect("headless layout");
        });
        let ((), a_skia) = count_allocs(|| {
            backend.commit(&store, &changes).expect("measured layout delta");
        });
        tx_allocs += a_tx;
        layout_allocs += a_layout;
        total_commit_allocs += a_skia;
    }

    assert_eq!(backend.scene().stats().layout_incremental_paths, inc_before + 6);
    assert_eq!(backend.scene().stats().layout_tree_syncs, full_before);
    assert_eq!(backend.scene().stats().chunks_emitted, emitted_before + 6);
    assert_eq!(tx_allocs, 0, "store tx + commit_into must allocate 0 bytes");
    assert_eq!(
        total_commit_allocs, layout_allocs,
        "Skia incremental layout delta sync must add 0 allocs beyond upstream Taffy layout (total={total_commit_allocs}, taffy_layout={layout_allocs})"
    );
}
