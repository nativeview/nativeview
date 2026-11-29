//! Skia plugin paint-path benchmarks (`[INV:bench-and-alloc-guards]`): canvas `DrawList` and SVG
//! nodes rendered through `SkiaCanvasRenderer` on a CPU raster `CpuSkiaSurface`.
//!
//! Per case: cold (renderer plugin cache purged every frame), warm (steady state), and a zoom
//! sequence (backing scale cycling `1.0..3.0` every frame). Rust heap allocations per frame are
//! printed once per case (`allocs/frame`); Skia's own C++ allocations are not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::{CpuSkiaSurface, MemoryPressureLevel, SkiaBackend, SkiaTableSystem};
use nve_canvas::{Canvas, DirectCanvasRegistry, DrawList, DrawListRecorder};
use nve_canvas_skia::CanvasSkiaSystem;
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, TxCore};
use nve_svg::{FillRule, Svg, SvgPicture, VectorPathCmd, VectorShape};
use nve_svg_skia::SvgSkiaSystem;
use nve_tables::tables::{FlexWrap, Layout as LayoutTable};

struct CountingAlloc;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Delegates directly to `System`; the thread-local flag only gates counting.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Forwards a valid layout to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was allocated by `System` with `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `ptr` was allocated by `System` with `layout`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

const ALLOC_SAMPLE_FRAMES: usize = 16;
const ZOOM_SCALES: [f32; 5] = [1.0, 1.5, 2.0, 2.5, 3.0];
const HIDPI: f32 = 2.0;

/// One plugin scene: a `SkiaBackend` with committed nodes plus a CPU raster surface.
struct Fixture {
    store: NodeStore,
    backend: SkiaBackend,
    surface: CpuSkiaSurface,
    frame: usize,
}

impl Fixture {
    fn new(
        system: impl SkiaTableSystem,
        logical: (f32, f32),
        max_scale: f32,
        build: impl FnOnce(&mut TxCore<'_>) -> Vec<NodeId>,
    ) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let root = tx.create();
            tx.set_children(NodeId::ROOT, &[root]);
            tx.edit::<LayoutTable>(root)
                .width(Length::points(logical.0))
                .height(Length::points(logical.1))
                .flex_wrap(FlexWrap::Wrap);
            let children = build(&mut tx);
            tx.set_children(root, &children);
            tx.commit_into(&mut changes);
        }
        let mut backend = SkiaBackend::new();
        backend.register_table_system(system);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: logical.0,
                height: logical.1,
                scale_factor: HIDPI,
            },
        );
        backend.commit(&store, &changes).expect("commit plugin scene");
        let px = |v: f32| (v * max_scale).ceil() as u32;
        let surface = CpuSkiaSurface::new(px(logical.0), px(logical.1)).expect("raster surface");
        Self {
            store,
            backend,
            surface,
            frame: 0,
        }
    }

    fn render(&mut self, scale: f32) {
        let (scene, registry, events) = self.backend.scene_paint_parts_mut();
        self.surface
            .render_scene_cached_with_plugins(
                scene,
                scale,
                ColorRgba::BLACK,
                Some((&self.store, registry, events)),
            )
            .expect("render plugin scene");
    }

    fn cold(&mut self) {
        self.surface.trim_memory(MemoryPressureLevel::Critical);
        self.backend.table_registry().trim_memory(MemoryPressureLevel::Critical);
        self.render(HIDPI);
    }

    fn zoom(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.render(ZOOM_SCALES[self.frame % ZOOM_SCALES.len()]);
    }
}

fn report_allocs(label: &str, fixture: &mut Fixture, mut frame: impl FnMut(&mut Fixture)) {
    frame(fixture);
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    COUNTING.with(|c| c.set(true));
    for _ in 0..ALLOC_SAMPLE_FRAMES {
        frame(fixture);
    }
    COUNTING.with(|c| c.set(false));
    let per_frame = ALLOC_COUNT.load(Ordering::SeqCst) as f64 / ALLOC_SAMPLE_FRAMES as f64;
    eprintln!("allocs/frame {label}: {per_frame:.1}");
}

fn bench_case(c: &mut Criterion, group: &str, id: &str, mut fixture: Fixture) {
    let mut g = c.benchmark_group(group);
    type Frame = fn(&mut Fixture);
    let modes: [(&str, Frame); 3] = [
        ("cold", Fixture::cold),
        ("warm", |f| f.render(HIDPI)),
        ("zoom", Fixture::zoom),
    ];
    for (mode, frame) in modes {
        report_allocs(&format!("{group}/{mode}/{id}"), &mut fixture, frame);
        g.bench_function(BenchmarkId::new(mode, id), |b| b.iter(|| frame(black_box(&mut fixture))));
    }
    g.finish();
}

// ---- canvas ---------------------------------------------------------------------------------

/// Chart-like content: background, grid, bars, a 120-point series and markers (~60 ops).
fn record_chart(rec: &mut DrawListRecorder, size: f32) {
    let k = size / 256.0;
    rec.clear(ColorRgba::rgb(14, 18, 28));
    for i in 0..10 {
        let y = (12.0 + i as f32 * 24.0) * k;
        rec.stroke_line(0.0, y, size, y, k, ColorRgba::rgba(255, 255, 255, 40));
    }
    rec.clip_rect(8.0 * k, 8.0 * k, 240.0 * k, 240.0 * k);
    for i in 0..12 {
        let h = (40.0 + (i * 37 % 150) as f32) * k;
        rec.fill_rounded_rect((10.0 + i as f32 * 20.0) * k, 248.0 * k - h, 14.0 * k, h, 3.0 * k, ColorRgba::rgb(60, 130, 240));
    }
    let series: Vec<(f32, f32)> = (0..120)
        .map(|i| {
            let x = i as f32 * 2.1;
            (x * k, (128.0 + (x * 0.07).sin() * 80.0) * k)
        })
        .collect();
    rec.stroke_polyline(&series, 2.0 * k, ColorRgba::rgb(250, 190, 60));
    for (x, y) in series.iter().step_by(6) {
        rec.fill_circle(*x, *y, 3.0 * k, ColorRgba::rgb(255, 120, 80));
    }
    rec.restore_clip();
}

/// Stress content: ~5k mixed primitives including translucent polylines.
fn record_stress(rec: &mut DrawListRecorder, size: f32) {
    let k = size / 256.0;
    rec.clear(ColorRgba::BLACK);
    for i in 0..5_000u32 {
        let (x, y) = ((i * 53 % 256) as f32 * k, (i * 97 % 256) as f32 * k);
        let color = ColorRgba::rgba((i * 7) as u8, (i * 13) as u8, (i * 29) as u8, 200);
        match i % 5 {
            0 => rec.fill_rect(x, y, 6.0 * k, 4.0 * k, color),
            1 => rec.fill_rounded_rect(x, y, 8.0 * k, 8.0 * k, 2.0 * k, color),
            2 => rec.fill_circle(x, y, 3.0 * k, color),
            3 => rec.stroke_line(x, y, x + 10.0 * k, y + 5.0 * k, k, color),
            _ => rec.stroke_polyline(&[(x, y), (x + 4.0 * k, y + 8.0 * k), (x + 8.0 * k, y)], k, color),
        };
    }
}

/// Records one canvas payload at a given logical size.
type RecordContent = fn(&mut DrawListRecorder, f32);

fn canvas_fixture(size: f32, content: RecordContent, direct: bool) -> Fixture {
    let registry = DirectCanvasRegistry::new();
    let system = CanvasSkiaSystem::with_direct(registry.clone());
    Fixture::new(system, (size, size), ZOOM_SCALES[4], |tx| {
        let node = tx.create();
        tx.edit::<LayoutTable>(node)
            .width(Length::points(size))
            .height(Length::points(size));
        if direct {
            registry.bind(tx, node, move |p, sz| {
                let dl = DrawList::record(|rec| content(rec, sz.width));
                dl.replay(p);
            });
        } else {
            let dl = DrawList::record(|rec| content(rec, size));
            tx.edit::<Canvas>(node).draw_list_ephemeral(dl).generation(1);
        }
        vec![node]
    })
}

/// Records one canvas content into a `size x size` draw list.
type RecordContent = fn(&mut DrawListRecorder, f32);

fn bench_canvas(c: &mut Criterion) {
    let contents: [(&str, RecordContent); 2] =
        [("chart", record_chart), ("stress5k", record_stress)];
    for (name, content) in contents {
        for size in [32.0f32, 256.0, 1024.0] {
            let id = format!("{name}_{size}");
            bench_case(c, "skia_plugin/canvas_recorded", &id, canvas_fixture(size, content, false));
        }
    }
    bench_case(c, "skia_plugin/canvas_direct", "chart_256", canvas_fixture(256.0, record_chart, true));
}

// ---- svg ------------------------------------------------------------------------------------

const STAR: &str = "M12 2 L15.09 8.26 L22 9.27 L17 14.14 L18.18 21.02 L12 17.77 L5.82 21.02 L7 14.14 L2 9.27 L8.91 8.26 Z";

/// Even-odd filled spiral of 512 cubic segments plus a stroked outline (~1.5k commands).
fn complex_picture() -> SvgPicture {
    let mut cmds = vec![VectorPathCmd::MoveTo(256.0, 256.0)];
    let mut prev = (256.0f32, 256.0f32);
    for i in 1..=512 {
        let t = i as f32 * 0.11;
        let r = 4.0 + i as f32 * 0.46;
        let p = (256.0 + r * t.cos(), 256.0 + r * t.sin());
        let c1 = (prev.0 + (p.1 - prev.1) * 0.3, prev.1 - (p.0 - prev.0) * 0.3);
        let c2 = (p.0 + (p.1 - prev.1) * 0.3, p.1 - (p.0 - prev.0) * 0.3);
        cmds.push(VectorPathCmd::CubicTo(c1.0, c1.1, c2.0, c2.1, p.0, p.1));
        prev = p;
    }
    cmds.push(VectorPathCmd::Close);
    let fill = VectorShape::filled(cmds.clone(), ColorRgba::rgb(90, 200, 160)).with_fill_rule(FillRule::EvenOdd);
    let stroke = VectorShape::stroked(cmds, ColorRgba::rgb(240, 240, 255), 3.0);
    SvgPicture::new((0.0, 0.0, 512.0, 512.0), vec![fill, stroke])
}

fn svg_fixture(picture: &SvgPicture, count: usize, size: f32) -> Fixture {
    let cols = (count as f32).sqrt().ceil();
    Fixture::new(SvgSkiaSystem, (cols * size, cols * size), ZOOM_SCALES[4], |tx| {
        (0..count)
            .map(|i| {
                let node = tx.create();
                tx.edit::<LayoutTable>(node)
                    .width(Length::points(size))
                    .height(Length::points(size));
                let tint = (i % 2 == 0).then(|| Rgba::rgb(24, 144, 255));
                tx.edit::<Svg>(node).picture(Some(picture.clone())).tint(tint);
                node
            })
            .collect()
    })
}

fn bench_svg(c: &mut Criterion) {
    let icon = SvgPicture::from_paths(24.0, 24.0, &[STAR]);
    for size in [16.0f32, 24.0, 48.0] {
        bench_case(c, "skia_plugin/svg_icons64", &format!("{size}"), svg_fixture(&icon, 64, size));
    }
    let complex = complex_picture();
    for size in [64.0f32, 256.0, 1024.0] {
        bench_case(c, "skia_plugin/svg_complex", &format!("{size}"), svg_fixture(&complex, 1, size));
    }
}

criterion_group!(benches, bench_canvas, bench_svg);
criterion_main!(benches);
