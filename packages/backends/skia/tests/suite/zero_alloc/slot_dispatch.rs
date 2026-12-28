//! Zero-allocation & behavioral verification for slot-indexed [`SkiaTableRegistry`] dispatch
//! (`[INV:zero-overhead-component-dispatch]`):
//! - 0 Rust heap allocations on warm `commit` (composite, unrelated table, plugin-only epoch bump)
//!   and warm `paint` with 10 registered component modules.
//! - `may_be_time_varying()` prefilter skips vtable scans on static plugins while determinate
//!   time-varying-capable plugins still hit `PluginPictureCache`.
//! - `SkiaPaintPhase::BeforeBorders` paints strictly behind borders and caches independently from
//!   `Foreground` plugins on the same node.
//! - Table-major `prepare_batch` receives dirty/detached slices from `&ChangeSet`, while
//!   `RemovedNodeLog` evicts removed nodes from presenter-owned `PluginPictureCache`.

use std::hint::black_box;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, FlexDirection, SurfaceId};
use nativeview_backend_skia::{
    CompositorTableSystem, CpuSkiaSurface, ExternalTextureBinding, ExternalTextureQuery,
    GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaBackend, SkiaPaintPhase, SkiaTableSystem,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual};
use skia_safe::{Color, Color4f, Paint, Rect};

use nativeview_test_support::count_allocs;

static SERIAL: Mutex<()> = Mutex::new(());

#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.plug0", storage = "sparse")] #[allow(dead_code)] struct Plug0 { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.plug1", storage = "sparse")] #[allow(dead_code)] struct Plug1 { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.plug2", storage = "sparse")] #[allow(dead_code)] struct Plug2 { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.plug3", storage = "sparse")] #[allow(dead_code)] struct Plug3 { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.plug4", storage = "sparse")] #[allow(dead_code)] struct Plug4 { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.plug5", storage = "sparse")] #[allow(dead_code)] struct Plug5 { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.before_borders", storage = "sparse")] #[allow(dead_code)] struct PlugBeforeBorders { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.time_capable", storage = "sparse")] #[allow(dead_code)] struct PlugTimeCapable { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.ext_tex", storage = "sparse")] #[allow(dead_code)] struct PlugExtTex { #[effect(paint)] color: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_skia.batch_watch", storage = "sparse")] #[allow(dead_code)] struct PlugBatchWatch { #[effect(paint)] color: u32 }

struct StaticPaintSys {
    slot: TableSlot,
    rgba: ColorRgba,
    phase: SkiaPaintPhase,
    paint_calls: Arc<AtomicU32>,
}

impl CompositorTableSystem for StaticPaintSys {
    fn slot(&self) -> TableSlot {
        self.slot
    }
    fn paint_phase(&self) -> SkiaPaintPhase {
        self.phase
    }
}

impl SkiaTableSystem for StaticPaintSys {
    fn composites_src_over(&self) -> bool {
        true
    }
    fn paint(&self, _store: &NodeStore, _node: NodeId, target: &PluginCanvas<'_>) -> bool {
        self.paint_calls.fetch_add(1, Ordering::Relaxed);
        let c = self.rgba;
        let paint = Paint::new(Color4f::from(Color::from_argb(c.a, c.r, c.g, c.b)), None);
        target
            .canvas()
            .draw_rect(Rect::from_wh(target.width(), target.height()), &paint);
        true
    }
}

struct DeterminateTimeSys {
    paint_calls: Arc<AtomicU32>,
    tv_checks: Arc<AtomicU32>,
}

impl CompositorTableSystem for DeterminateTimeSys {
    fn slot(&self) -> TableSlot {
        PlugTimeCapable::slot()
    }
}

impl SkiaTableSystem for DeterminateTimeSys {
    fn composites_src_over(&self) -> bool {
        true
    }
    fn may_be_time_varying(&self) -> bool {
        true
    }
    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        self.tv_checks.fetch_add(1, Ordering::Relaxed);
        store
            .try_row::<PlugTimeCapable>(node)
            .is_some_and(|r| r.color() == 1)
    }
    fn paint(&self, _store: &NodeStore, _node: NodeId, target: &PluginCanvas<'_>) -> bool {
        self.paint_calls.fetch_add(1, Ordering::Relaxed);
        let paint = Paint::new(Color4f::from(Color::from_argb(255, 40, 200, 120)), None);
        target
            .canvas()
            .draw_rect(Rect::from_wh(target.width(), target.height()), &paint);
        true
    }
}

struct DummyExtTexSys;
impl CompositorTableSystem for DummyExtTexSys {
    fn slot(&self) -> TableSlot {
        PlugExtTex::slot()
    }
}
impl SkiaTableSystem for DummyExtTexSys {
    fn is_external_texture_system(&self) -> bool {
        true
    }
    fn external_texture(
        &self,
        _store: &NodeStore,
        _node: NodeId,
        _rect: LayoutRect,
        _query: &mut ExternalTextureQuery<'_>,
    ) -> Option<ExternalTextureBinding> {
        None
    }
    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }
}

struct BatchWatchSys {
    batch_dirty: Arc<AtomicU32>,
    batch_detached: Arc<AtomicU32>,
    paint_calls: Arc<AtomicU32>,
}

impl CompositorTableSystem for BatchWatchSys {
    fn slot(&self) -> TableSlot {
        PlugBatchWatch::slot()
    }
    fn watched_slots(&self) -> TableSet {
        TableSet(Typography::slot().bit())
    }
    fn prepare_batch(&self, _store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        self.batch_dirty.fetch_add(dirty.len() as u32, Ordering::Relaxed);
        self.batch_detached.fetch_add(detached.len() as u32, Ordering::Relaxed);
    }
}

impl SkiaTableSystem for BatchWatchSys {
    fn composites_src_over(&self) -> bool {
        true
    }
    fn paint(&self, _store: &NodeStore, _node: NodeId, target: &PluginCanvas<'_>) -> bool {
        self.paint_calls.fetch_add(1, Ordering::Relaxed);
        let paint = Paint::new(Color4f::from(Color::from_argb(255, 80, 120, 240)), None);
        target
            .canvas()
            .draw_rect(Rect::from_wh(target.width(), target.height()), &paint);
        true
    }
}

#[test]
fn skia_ten_plugins_warm_commit_and_paint_zero_allocs_and_before_borders_order() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());

    // Positive control: CountingAlloc must detect a real heap allocation.
    let (_, probe) = count_allocs(|| {
        let b = black_box(Box::new([1u64; 16]));
        black_box(b);
    });
    assert!(probe >= 1, "CountingAlloc positive probe must observe >= 1 alloc");

    let static_calls = Arc::new(AtomicU32::new(0));
    let bb_calls = Arc::new(AtomicU32::new(0));
    let tv_paints = Arc::new(AtomicU32::new(0));
    let tv_checks = Arc::new(AtomicU32::new(0));
    let batch_dirty = Arc::new(AtomicU32::new(0));
    let batch_detached = Arc::new(AtomicU32::new(0));
    let batch_paints = Arc::new(AtomicU32::new(0));

    let mut backend = SkiaBackend::new();
    for slot in [
        Plug0::slot(),
        Plug1::slot(),
        Plug2::slot(),
        Plug3::slot(),
        Plug4::slot(),
        Plug5::slot(),
    ] {
        backend.register_table_system(StaticPaintSys {
            slot,
            rgba: ColorRgba::rgb(20, 180, 240),
            phase: SkiaPaintPhase::Foreground,
            paint_calls: Arc::clone(&static_calls),
        });
    }
    backend.register_table_system(StaticPaintSys {
        slot: PlugBeforeBorders::slot(),
        rgba: ColorRgba::rgb(220, 30, 30),
        phase: SkiaPaintPhase::BeforeBorders,
        paint_calls: Arc::clone(&bb_calls),
    });
    backend.register_table_system(DeterminateTimeSys {
        paint_calls: Arc::clone(&tv_paints),
        tv_checks: Arc::clone(&tv_checks),
    });
    backend.register_table_system(DummyExtTexSys);
    backend.register_table_system(BatchWatchSys {
        batch_dirty: Arc::clone(&batch_dirty),
        batch_detached: Arc::clone(&batch_detached),
        paint_calls: Arc::clone(&batch_paints),
    });
    assert_eq!(backend.table_registry().retained().len(), 10);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain_n, static_n, bb_bordered_n, determinate_n, batch_n) = {
        let mut tx = store.tx();
        let plain = tx.create();
        let stat = tx.create();
        let bb = tx.create();
        let det = tx.create();
        let bw = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
        tx.set_children(NodeId::ROOT, &[plain, stat, bb, det, bw]);
        for n in [plain, stat, bb, det, bw] {
            tx.edit::<Layout>(n)
                .width(Length::points(32.0))
                .height(Length::points(32.0));
        }
        tx.edit::<Visual>(plain).background(Rgba::rgb(10, 20, 30)).opacity(1.0);
        tx.edit::<Plug0>(stat).color(1);
        tx.edit::<Visual>(bb)
            .border_width(4.0)
            .border_color(Rgba::rgb(0, 255, 0));
        tx.edit::<PlugBeforeBorders>(bb).color(1);
        // Determinate (color=0 -> is_time_varying()==false) so PluginPictureCache caches it.
        tx.edit::<PlugTimeCapable>(det).color(0);
        tx.edit::<PlugBatchWatch>(bw).color(1);
        tx.commit_into(&mut changes);
        (plain, stat, bb, det, bw)
    };

    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 64.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("initial commit");
    assert_eq!(batch_dirty.load(Ordering::Relaxed), 1, "prepare_batch sees initial dirty node");

    let mut surface = CpuSkiaSurface::new(200, 64).expect("cpu surface");
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("cold paint");

    // Verify BeforeBorders paints strictly BEHIND the green 4px border on `bb_bordered_n`
    // (positioned at x=64..96, y=0..32): border pixel (65, 1) is green, interior (80, 16) is red.
    let mut pb = PixelBuffer::new(200, 64);
    surface.copy_to_pixel_buffer(&mut pb).expect("readback");
    assert_eq!(pb.get_rgb(65, 1), Some((0, 255, 0)), "border must draw on top of BeforeBorders plugin");
    assert_eq!(pb.get_rgb(80, 16), Some((220, 30, 30)), "BeforeBorders plugin must paint interior");

    // Warm paint with 10 registered plugins: 0 Rust heap allocs, 0 re-recordings, static plugins
    // do not invoke DeterminateTimeSys::is_time_varying.
    let paints_before = (
        static_calls.load(Ordering::Relaxed),
        bb_calls.load(Ordering::Relaxed),
        tv_paints.load(Ordering::Relaxed),
        batch_paints.load(Ordering::Relaxed),
    );
    tv_checks.store(0, Ordering::Relaxed);
    let (_, warm_paint_allocs) = count_allocs(|| {
        for _ in 0..8 {
            let (scene, reg) = backend.scene_paint_parts();
            surface
                .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
                .expect("warm paint");
        }
    });
    assert_eq!(warm_paint_allocs, 0, "warm paint with 10 registered plugins must allocate 0 times");
    assert_eq!(
        (
            static_calls.load(Ordering::Relaxed),
            bb_calls.load(Ordering::Relaxed),
            tv_paints.load(Ordering::Relaxed),
            batch_paints.load(Ordering::Relaxed),
        ),
        paints_before,
        "warm paint must hit PluginPictureCache (including determinate time-capable plugin)"
    );
    // Only the 1 node carrying PlugTimeCapable runs is_time_varying (8 frames -> 8 checks, never 5*8=40).
    assert_eq!(tv_checks.load(Ordering::Relaxed), 8);

    // Warm commit: composite-only update on plain node -> 0 allocs with 10 plugins registered.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(plain_n).opacity(0.9);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("prime composite commit");
    let (_, composite_allocs) = count_allocs(|| {
        for i in 0..8 {
            let mut tx = store.tx();
            tx.edit::<Visual>(plain_n).opacity(if i % 2 == 0 { 0.8 } else { 0.9 });
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("warm composite commit");
        }
    });
    assert_eq!(composite_allocs, 0, "warm composite commit with 10 plugins must allocate 0 times");

    // Warm commit: plugin-only epoch bump on static_n -> 0 allocs (in-place patch).
    {
        let mut tx = store.tx();
        tx.edit::<Plug0>(static_n).color(2);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("prime plugin commit");
    let (_, plugin_commit_allocs) = count_allocs(|| {
        for i in 0..8u32 {
            let mut tx = store.tx();
            tx.edit::<Plug0>(static_n).color(10 + i);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("warm plugin commit");
        }
    });
    assert_eq!(plugin_commit_allocs, 0, "warm plugin-only commit with 10 plugins must allocate 0 times");

    // Watched-slot invalidation (Typography -> PlugBatchWatch) and detach -> prepare_batch.
    let epoch_before = backend.plugin_epoch_of(batch_n);
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(batch_n).font_size(18.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("watched commit");
    assert!(backend.plugin_epoch_of(batch_n) > epoch_before, "watched Typography edit must bump epoch");

    {
        let mut tx = store.tx();
        tx.detach::<PlugBatchWatch>(batch_n);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach commit");
    assert_eq!(batch_detached.load(Ordering::Relaxed), 1, "prepare_batch sees detached owner");

    let _ = (bb_bordered_n, determinate_n);
}

struct CenteredFgSys {
    rgba: ColorRgba,
}
impl CompositorTableSystem for CenteredFgSys {
    fn slot(&self) -> TableSlot { Plug0::slot() }
}
impl SkiaTableSystem for CenteredFgSys {
    fn composites_src_over(&self) -> bool { true }
    fn paint(&self, _store: &NodeStore, _node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let c = self.rgba;
        let paint = Paint::new(Color4f::from(Color::from_argb(c.a, c.r, c.g, c.b)), None);
        target.canvas().draw_rect(Rect::from_xywh(10.0, 10.0, 12.0, 12.0), &paint);
        true
    }
}

fn render_oracle_pixels(store: &NodeStore, w: u32, h: u32, fg_rgba: ColorRgba, bb_rgba: ColorRgba) -> PixelBuffer {
    let mut oracle = SkiaBackend::new();
    oracle.register_table_system(CenteredFgSys { rgba: fg_rgba });
    oracle.register_table_system(StaticPaintSys {
        slot: PlugBeforeBorders::slot(),
        rgba: bb_rgba,
        phase: SkiaPaintPhase::BeforeBorders,
        paint_calls: Arc::new(AtomicU32::new(0)),
    });
    oracle.set_viewport(SurfaceId::ROOT, Viewport { width: w as f32, height: h as f32, scale_factor: 1.0 });
    oracle.commit(store, &ChangeSet::default()).expect("oracle full commit");
    let mut surf = CpuSkiaSurface::new(w, h).expect("oracle cpu surface");
    let (scene, reg) = oracle.scene_paint_parts();
    surf.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, reg)))
        .expect("oracle paint");
    let mut pb = PixelBuffer::new(w, h);
    surf.copy_to_pixel_buffer(&mut pb).expect("oracle readback");
    pb
}

#[test]
fn skia_mixed_phase_paint_only_dynamic_attach_detach_matches_oracle_and_evicts_both_cache_entries() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let fg_rgba = ColorRgba::rgb(20, 100, 240);
    let bb_rgba = ColorRgba::rgb(220, 30, 30);
    let bb_calls = Arc::new(AtomicU32::new(0));

    let mut backend = SkiaBackend::new();
    backend.register_table_system(CenteredFgSys { rgba: fg_rgba });
    backend.register_table_system(StaticPaintSys {
        slot: PlugBeforeBorders::slot(),
        rgba: bb_rgba,
        phase: SkiaPaintPhase::BeforeBorders,
        paint_calls: Arc::clone(&bb_calls),
    });
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 96.0, height: 48.0, scale_factor: 1.0 });

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (node_fg_first, node_bb_first) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
        tx.set_children(NodeId::ROOT, &[a, b]);
        for n in [a, b] {
            tx.edit::<Layout>(n).width(Length::points(32.0)).height(Length::points(32.0));
            tx.edit::<Visual>(n).border_width(4.0).border_color(Rgba::rgb(0, 255, 0));
        }
        tx.edit::<Plug0>(a).color(1);
        tx.edit::<PlugBeforeBorders>(b).color(1);
        tx.commit_into(&mut changes);
        (a, b)
    };
    backend.commit(&store, &changes).expect("initial commit");

    let mut surface = CpuSkiaSurface::new(96, 48).expect("cpu surface");
    let mut pb = PixelBuffer::new(96, 48);
    let render_and_check = |backend: &SkiaBackend, surface: &mut CpuSkiaSurface, store: &NodeStore, pb: &mut PixelBuffer, label: &str| {
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, reg)))
            .expect(label);
        surface.copy_to_pixel_buffer(pb).expect(label);
        let oracle = render_oracle_pixels(store, 96, 48, fg_rgba, bb_rgba);
        assert_eq!(pb.pixels(), oracle.pixels(), "{label}: incremental scene must match fresh oracle");
    };

    render_and_check(&backend, &mut surface, &store, &mut pb, "initial single-phase");
    assert_eq!(surface.cache_stats().plugin_entries, 2, "1 fg on a + 1 bb on b");

    // Direction 1: PaintOnly attach of BeforeBorders onto node_fg_first (already has Foreground).
    {
        let mut tx = store.tx();
        tx.edit::<PlugBeforeBorders>(node_fg_first).color(2);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("attach bb to fg node");
    render_and_check(&backend, &mut surface, &store, &mut pb, "attach bb onto fg");
    assert_eq!(pb.get_rgb(1, 1), Some((0, 255, 0)), "border draws on top of newly attached BeforeBorders");
    assert_eq!(pb.get_rgb(6, 6), Some((220, 30, 30)), "BeforeBorders paints outer interior");
    assert_eq!(pb.get_rgb(16, 16), Some((20, 100, 240)), "Foreground paints center on top");
    assert_eq!(surface.cache_stats().plugin_entries, 3, "dual-phase entries (idx<<1)|0 and |1 exist independently");

    // Direction 2: PaintOnly attach of Foreground onto node_bb_first (already has BeforeBorders).
    {
        let mut tx = store.tx();
        tx.edit::<Plug0>(node_bb_first).color(2);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("attach fg to bb node");
    render_and_check(&backend, &mut surface, &store, &mut pb, "attach fg onto bb");
    assert_eq!(pb.get_rgb(38, 6), Some((220, 30, 30)), "BeforeBorders stays intact on b");
    assert_eq!(pb.get_rgb(48, 16), Some((20, 100, 240)), "Foreground paints center on b");
    assert_eq!(surface.cache_stats().plugin_entries, 4, "both nodes now hold 2 independent phase entries");

    // Warm replay hits all 4 phase entries with 0 new recordings.
    surface.reset_cache_stats();
    let (scene, reg) = backend.scene_paint_parts();
    surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg))).expect("warm replay");
    let stats = surface.cache_stats();
    assert_eq!(stats.plugin_hits, 4);
    assert_eq!(stats.plugin_recordings, 0);

    // Detach BeforeBorders from node_fg_first and Foreground from node_bb_first -> oracle parity.
    {
        let mut tx = store.tx();
        tx.detach::<PlugBeforeBorders>(node_fg_first);
        tx.detach::<Plug0>(node_bb_first);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach phases");
    render_and_check(&backend, &mut surface, &store, &mut pb, "after mixed detach");

    // Re-attach both on node_fg_first then remove BOTH nodes -> RemovedNodeLog must evict both phase keys.
    {
        let mut tx = store.tx();
        tx.edit::<PlugBeforeBorders>(node_fg_first).color(3);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("re-attach dual phase");
    render_and_check(&backend, &mut surface, &store, &mut pb, "before removal");
    {
        let mut tx = store.tx();
        tx.remove(node_fg_first);
        tx.remove(node_bb_first);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("remove both nodes");
    let (scene, reg) = backend.scene_paint_parts();
    surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg))).expect("post-remove paint");
    assert_eq!(surface.cache_stats().plugin_entries, 0, "RemovedNodeLog must evict both (idx<<1)|0 and |1 entries");
}

#[test]
fn skia_registry_out_of_range_slot_replacement_and_stateless_remove_skip() {
    use nativeview_backend_skia::SkiaTableRegistry;

    let mut reg = SkiaTableRegistry::new();
    assert!(reg.retained().get(TableSlot::NONE).is_none());
    assert_eq!(reg.retained().watchers_of(TableSlot::NONE), 0);
    assert!(reg.retained().get(TableSlot(128)).is_none());
    assert_eq!(reg.retained().watchers_of(TableSlot(128)), 0);

    struct BroadSys(Arc<AtomicU32>);
    impl CompositorTableSystem for BroadSys {
        fn slot(&self) -> TableSlot { Plug0::slot() }
        fn paint_phase(&self) -> SkiaPaintPhase { SkiaPaintPhase::BeforeBorders }
        fn watched_slots(&self) -> TableSet { TableSet(Typography::slot().bit()) }
        fn invalidates_on_children(&self) -> bool { true }
        fn may_handle_remove_node(&self) -> bool { true }
        fn remove_node(&self, _node: NodeId) { self.0.fetch_add(1, Ordering::Relaxed); }
    }
    impl SkiaTableSystem for BroadSys {
        fn is_external_texture_system(&self) -> bool { true }
        fn may_be_time_varying(&self) -> bool { true }
        fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool { false }
    }

    struct NarrowSys(Arc<AtomicU32>);
    impl CompositorTableSystem for NarrowSys {
        fn slot(&self) -> TableSlot { Plug0::slot() }
        fn remove_node(&self, _node: NodeId) { self.0.fetch_add(1, Ordering::Relaxed); }
    }
    impl SkiaTableSystem for NarrowSys {
        fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool { false }
    }

    let broad_removals = Arc::new(AtomicU32::new(0));
    let narrow_removals = Arc::new(AtomicU32::new(0));
    let bit = Plug0::slot().bit();
    reg.register(BroadSys(Arc::clone(&broad_removals)));
    assert_eq!(reg.retained().before_borders_mask() & bit, bit);
    assert_eq!(reg.external_texture_mask() & bit, bit);
    assert_eq!(reg.retained().invalidates_on_children_mask() & bit, bit);
    assert_eq!(reg.may_be_time_varying_mask() & bit, bit);
    assert_eq!(reg.retained().remove_node_mask() & bit, bit);
    assert_eq!(reg.retained().watchers_of(Typography::slot()) & bit, bit);
    reg.remove_node(NodeId::new(1, 0));
    assert_eq!(broad_removals.load(Ordering::Relaxed), 1);

    // Replace same slot with narrower caps -> every stale bit and watcher clears, stateless remove skips.
    reg.register(NarrowSys(Arc::clone(&narrow_removals)));
    assert_eq!(reg.retained().len(), 1);
    assert_eq!(reg.retained().before_borders_mask() & bit, 0);
    assert_eq!(reg.retained().foreground_mask() & bit, bit);
    assert_eq!(reg.external_texture_mask() & bit, 0);
    assert_eq!(reg.retained().invalidates_on_children_mask() & bit, 0);
    assert_eq!(reg.may_be_time_varying_mask() & bit, 0);
    assert_eq!(reg.retained().remove_node_mask() & bit, 0);
    assert_eq!(reg.retained().watchers_of(Typography::slot()) & bit, 0);
    reg.remove_node(NodeId::new(2, 0));
    assert_eq!(narrow_removals.load(Ordering::Relaxed), 0, "stateless plugin must be skipped on remove_node");
    assert!(reg.retained().get(TableSlot::NONE).is_none());
    assert_eq!(reg.retained().watchers_of(TableSlot::NONE), 0);
}

#[test]
#[should_panic(expected = "out of range")]
fn skia_registry_register_panics_on_out_of_range_slot() {
    struct BadSlotSys;
    impl CompositorTableSystem for BadSlotSys {
        fn slot(&self) -> TableSlot { TableSlot(128) }
    }
    impl SkiaTableSystem for BadSlotSys {
        fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool { false }
    }
    let mut reg = nativeview_backend_skia::SkiaTableRegistry::new();
    reg.register(BadSlotSys);
}
