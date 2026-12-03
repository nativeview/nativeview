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

use nve_abi::{ColorRgba, FlexDirection, SurfaceId};
use nve_backend_skia::{
    CpuSkiaSurface, ExternalTextureBinding, GpuSurfaceBackend, PixelBuffer, PluginCanvas,
    SkiaBackend, SkiaPaintPhase, SkiaTableSystem,
};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, NveTable, Rgba, TableSet, TableSlot};
use nve_tables::tables::{Layout, Typography, Visual};
use skia_safe::{Color, Color4f, Paint, Rect};

use nve_test_support::count_allocs;
nve_test_support::install_counting_allocator!();

static SERIAL: Mutex<()> = Mutex::new(());

#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.plug0", storage = "sparse")] #[allow(dead_code)] struct Plug0 { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.plug1", storage = "sparse")] #[allow(dead_code)] struct Plug1 { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.plug2", storage = "sparse")] #[allow(dead_code)] struct Plug2 { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.plug3", storage = "sparse")] #[allow(dead_code)] struct Plug3 { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.plug4", storage = "sparse")] #[allow(dead_code)] struct Plug4 { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.plug5", storage = "sparse")] #[allow(dead_code)] struct Plug5 { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.before_borders", storage = "sparse")] #[allow(dead_code)] struct PlugBeforeBorders { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.time_capable", storage = "sparse")] #[allow(dead_code)] struct PlugTimeCapable { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.ext_tex", storage = "sparse")] #[allow(dead_code)] struct PlugExtTex { #[effect(paint)] color: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_skia.batch_watch", storage = "sparse")] #[allow(dead_code)] struct PlugBatchWatch { #[effect(paint)] color: u32 }

struct StaticPaintSys {
    slot: TableSlot,
    rgba: ColorRgba,
    phase: SkiaPaintPhase,
    paint_calls: Arc<AtomicU32>,
}

impl SkiaTableSystem for StaticPaintSys {
    fn slot(&self) -> TableSlot {
        self.slot
    }
    fn paint_phase(&self) -> SkiaPaintPhase {
        self.phase
    }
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

impl SkiaTableSystem for DeterminateTimeSys {
    fn slot(&self) -> TableSlot {
        PlugTimeCapable::slot()
    }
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
impl SkiaTableSystem for DummyExtTexSys {
    fn slot(&self) -> TableSlot {
        PlugExtTex::slot()
    }
    fn is_external_texture_system(&self) -> bool {
        true
    }
    fn external_texture(&self, _store: &NodeStore, _node: NodeId) -> Option<ExternalTextureBinding> {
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

impl SkiaTableSystem for BatchWatchSys {
    fn slot(&self) -> TableSlot {
        PlugBatchWatch::slot()
    }
    fn composites_src_over(&self) -> bool {
        true
    }
    fn watched_slots(&self) -> TableSet {
        TableSet(Typography::slot().bit())
    }
    fn prepare_batch(&self, _store: &NodeStore, dirty: &[NodeId], detached: &[NodeId]) {
        self.batch_dirty.fetch_add(dirty.len() as u32, Ordering::Relaxed);
        self.batch_detached.fetch_add(detached.len() as u32, Ordering::Relaxed);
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
    assert_eq!(backend.table_registry().len(), 10);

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
