//! Shared Skia scene fixtures, plugin workloads, and `CountingAlloc` harness reused by both CPU
//! raster (`skia_plugins`) and hardware GPU (`skia_gpu`: Metal / Vulkan / D3D12) Criterion benches.

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion};
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::gpu::{GpuSurface, GpuSurfaceError};
use nativeview_backend_skia::{
    CompositorScene, CpuSkiaSurface, MemoryPressureLevel, SkiaBackend, SkiaTableRegistry,
};
use nativeview_canvas::{Canvas, DirectCanvasRegistry, DrawList, DrawListRecorder};
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, TxCore};
use nativeview_svg::{FillRule, Svg, SvgPicture, VectorPathCmd, VectorShape};
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_tables::tables::{
    FlexWrap, Layout as LayoutTable, TextContent, Typography, Visual,
};
use nativeview_test_support::count_allocs;

pub const ALLOC_SAMPLE_FRAMES: usize = 16;
pub const ZOOM_SCALES: [f32; 5] = [1.0, 1.5, 2.0, 2.5, 3.0];
pub const HIDPI: f32 = 2.0;

pub const STAR: &str = "M12 2 L15.09 8.26 L22 9.27 L17 14.14 L18.18 21.02 L12 17.77 L5.82 21.02 L7 14.14 L2 9.27 L8.91 8.26 Z";

/// Surface abstraction shared across `CpuSkiaSurface` and hardware `GpuSurface`.
pub trait SkiaBenchSurface {
    fn render_scene(
        &mut self,
        scene: &CompositorScene,
        scale: f32,
        clear_color: ColorRgba,
        plugins: Option<(&NodeStore, &SkiaTableRegistry)>,
    ) -> Result<(), GpuSurfaceError>;

    fn trim(&mut self, level: MemoryPressureLevel);
}

impl SkiaBenchSurface for CpuSkiaSurface {
    fn render_scene(
        &mut self,
        scene: &CompositorScene,
        scale: f32,
        clear_color: ColorRgba,
        plugins: Option<(&NodeStore, &SkiaTableRegistry)>,
    ) -> Result<(), GpuSurfaceError> {
        self.render_scene_cached_with_plugins(scene, scale, clear_color, plugins)
    }

    fn trim(&mut self, level: MemoryPressureLevel) {
        self.trim_memory(level);
    }
}

impl SkiaBenchSurface for GpuSurface {
    fn render_scene(
        &mut self,
        scene: &CompositorScene,
        scale: f32,
        clear_color: ColorRgba,
        plugins: Option<(&NodeStore, &SkiaTableRegistry)>,
    ) -> Result<(), GpuSurfaceError> {
        self.render_scene_cached_with_plugins(scene, scale, clear_color, plugins)
    }

    fn trim(&mut self, level: MemoryPressureLevel) {
        self.trim_gpu_memory(level);
    }
}

/// One Skia scene: committed `NodeStore` + `SkiaBackend` paired with a CPU or GPU surface.
pub struct Fixture<S: SkiaBenchSurface> {
    store: NodeStore,
    backend: SkiaBackend,
    surface: S,
    frame: usize,
}

impl<S: SkiaBenchSurface> Fixture<S> {
    pub fn new(
        register: impl FnOnce(&mut SkiaBackend),
        logical: (f32, f32),
        max_scale: f32,
        make_surface: impl FnOnce(u32, u32) -> S,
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
        register(&mut backend);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: logical.0,
                height: logical.1,
                scale_factor: HIDPI,
            },
        );
        backend.commit(&store, &changes).expect("commit bench scene");
        let px = |v: f32| (v * max_scale).ceil() as u32;
        let surface = make_surface(px(logical.0), px(logical.1));
        Self {
            store,
            backend,
            surface,
            frame: 0,
        }
    }

    pub fn render(&mut self, scale: f32) {
        let (scene, registry) = self.backend.scene_paint_parts();
        self.surface
            .render_scene(scene, scale, ColorRgba::BLACK, Some((&self.store, registry)))
            .expect("render bench scene");
    }

    pub fn cold(&mut self) {
        self.surface.trim(MemoryPressureLevel::Critical);
        self.backend
            .table_registry()
            .trim_memory(MemoryPressureLevel::Critical);
        self.render(HIDPI);
    }

    pub fn zoom(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.render(ZOOM_SCALES[self.frame % ZOOM_SCALES.len()]);
    }
}

pub fn report_allocs<S: SkiaBenchSurface>(
    label: &str,
    fixture: &mut Fixture<S>,
    mut frame: impl FnMut(&mut Fixture<S>),
) {
    frame(fixture);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..ALLOC_SAMPLE_FRAMES {
            frame(fixture);
        }
    });
    let per_frame = allocs as f64 / ALLOC_SAMPLE_FRAMES as f64;
    eprintln!("allocs/frame {label}: {per_frame:.1}");
}

pub fn bench_case<S: SkiaBenchSurface>(
    c: &mut Criterion,
    group: &str,
    id: &str,
    mut fixture: Fixture<S>,
) {
    let mut g = c.benchmark_group(group);
    type Frame<T> = fn(&mut Fixture<T>);
    let modes: [(&str, Frame<S>); 3] = [
        ("cold", Fixture::cold),
        ("warm", |f| f.render(HIDPI)),
        ("zoom", Fixture::zoom),
    ];
    for (mode, frame) in modes {
        report_allocs(&format!("{group}/{mode}/{id}"), &mut fixture, frame);
        g.bench_function(BenchmarkId::new(mode, id), |b| {
            b.iter(|| frame(black_box(&mut fixture)))
        });
    }
    g.finish();
}

/// Chart-like content: background, grid, bars, a 120-point series and markers (~60 ops).
pub fn record_chart(rec: &mut DrawListRecorder, size: f32) {
    let k = size / 256.0;
    rec.clear(ColorRgba::rgb(14, 18, 28));
    for i in 0..10 {
        let y = (12.0 + i as f32 * 24.0) * k;
        rec.stroke_line(0.0, y, size, y, k, ColorRgba::rgba(255, 255, 255, 40));
    }
    rec.clip_rect(8.0 * k, 8.0 * k, 240.0 * k, 240.0 * k);
    for i in 0..12 {
        let h = (40.0 + (i * 37 % 150) as f32) * k;
        rec.fill_rounded_rect(
            (10.0 + i as f32 * 20.0) * k,
            248.0 * k - h,
            14.0 * k,
            h,
            3.0 * k,
            ColorRgba::rgb(60, 130, 240),
        );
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
pub fn record_stress(rec: &mut DrawListRecorder, size: f32) {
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
            _ => rec.stroke_polyline(
                &[(x, y), (x + 4.0 * k, y + 8.0 * k), (x + 8.0 * k, y)],
                k,
                color,
            ),
        };
    }
}

pub type RecordContent = fn(&mut DrawListRecorder, f32);

pub fn canvas_fixture<S: SkiaBenchSurface>(
    size: f32,
    content: RecordContent,
    direct: bool,
    make_surface: impl FnOnce(u32, u32) -> S,
) -> Fixture<S> {
    let registry = DirectCanvasRegistry::new();
    let system = CanvasSkiaSystem::with_direct(registry.clone());
    Fixture::new(
        move |b| {
            b.register_table_system(system);
        },
        (size, size),
        ZOOM_SCALES[4],
        make_surface,
        |tx| {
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
            tx.edit::<Canvas>(node).draw_list_ephemeral(&dl).generation(1);
        }
        vec![node]
    })
}

/// Even-odd filled spiral of 512 cubic segments plus a stroked outline (~1.5k commands).
pub fn complex_picture() -> SvgPicture {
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
    let fill = VectorShape::filled(cmds.clone(), ColorRgba::rgb(90, 200, 160))
        .with_fill_rule(FillRule::EvenOdd);
    let stroke = VectorShape::stroked(cmds, ColorRgba::rgb(240, 240, 255), 3.0);
    SvgPicture::new((0.0, 0.0, 512.0, 512.0), vec![fill, stroke])
}

pub fn svg_fixture<S: SkiaBenchSurface>(
    picture: &SvgPicture,
    count: usize,
    size: f32,
    make_surface: impl FnOnce(u32, u32) -> S,
) -> Fixture<S> {
    let cols = (count as f32).sqrt().ceil();
    Fixture::new(
        |b| {
            b.register_table_system(SvgSkiaSystem);
        },
        (cols * size, cols * size),
        ZOOM_SCALES[4],
        make_surface,
        |tx| {
            (0..count)
                .map(|i| {
                    let node = tx.create();
                    tx.edit::<LayoutTable>(node)
                        .width(Length::points(size))
                        .height(Length::points(size));
                    let tint = (i % 2 == 0).then(|| Rgba::rgb(24, 144, 255));
                    tx.edit::<Svg>(node).picture(Some(picture)).tint(tint);
                    node
                })
                .collect()
        },
    )
}

/// Core retained UI workload: `count` rounded, bordered cards with text labels laid out in a grid.
#[allow(dead_code)]
pub fn ui_cards_fixture<S: SkiaBenchSurface>(
    count: usize,
    make_surface: impl FnOnce(u32, u32) -> S,
) -> Fixture<S> {
    Fixture::new(|_| {}, (1280.0, 720.0), HIDPI, make_surface, |tx| {
        (0..count)
            .map(|i| {
                let card = tx.create();
                tx.edit::<LayoutTable>(card)
                    .width(Length::points(60.0))
                    .height(Length::points(26.0))
                    .margin_top(Length::points(2.0))
                    .margin_left(Length::points(2.0))
                    .padding_top(Length::points(4.0))
                    .padding_left(Length::points(4.0));
                tx.edit::<Visual>(card)
                    .background(Rgba::rgb(28 + (i % 40) as u8, 34, 48))
                    .border_color(Rgba::rgb(72, 92, 128))
                    .border_width(1.0)
                    .border_radius(6.0);
                let label = tx.create();
                tx.edit::<TextContent>(label).text(&format!("Card {i}"));
                tx.edit::<Typography>(label)
                    .font_size(11.0)
                    .color(Rgba::rgb(236, 240, 248));
                tx.set_children(card, &[label]);
                card
            })
            .collect()
    })
}
