//! `nativeview-canvas-skia` painter benches: recording direct closures and recorded `DrawList`s into a
//! Skia picture (the plugin cache miss path) and replaying that picture (the warm path).

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
use nativeview_canvas::{Canvas, CanvasPainter, DirectCanvasRegistry, DrawList, DrawListRecorder};
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use skia_safe::{PictureRecorder, Rect};

const SIZE: f32 = 256.0;

fn emit_compact_primitives(p: &mut dyn CanvasPainter, count: usize) {
    let poly = [
        (4.0f32, 6.0),
        (9.0, 10.0),
        (14.0, 6.0),
        (19.0, 12.0),
        (24.0, 8.0),
        (29.0, 14.0),
        (34.0, 10.0),
        (39.0, 16.0),
    ];
    p.clear(ColorRgba::rgb(12, 16, 24));
    for i in 0..count {
        let x = ((i * 11) % 240) as f32;
        let y = ((i * 7) % 240) as f32;
        let color = ColorRgba::rgb((i & 0xFF) as u8, ((i * 5) & 0xFF) as u8, 220);
        match i % 5 {
            0 => p.fill_rect(x, y, 6.0, 5.0, color),
            1 => p.fill_rounded_rect(x, y, 6.0, 6.0, 2.0, color),
            2 => p.fill_circle(x + 3.0, y + 3.0, 2.5, color),
            3 => p.stroke_line(x, y, x + 6.0, y + 4.0, 1.5, color),
            _ => p.stroke_polyline(&poly, 1.5, color),
        }
    }
}

/// One canvas node painted either by a direct closure or by a recorded `DrawList`.
fn canvas_node(n: usize, direct: bool) -> (NodeStore, NodeId, CanvasSkiaSystem) {
    let reg = DirectCanvasRegistry::new();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    if direct {
        reg.bind(&mut tx, node, move |p, _| {
            emit_compact_primitives(p, black_box(n))
        });
    } else {
        let mut rec = DrawListRecorder::new();
        emit_compact_primitives(&mut rec, n);
        tx.edit::<Canvas>(node)
            .draw_list_ephemeral(&rec.finish())
            .generation(1);
    }
    tx.commit_into(&mut changes);
    (store, node, CanvasSkiaSystem::with_direct(reg))
}

fn bench_canvas_skia(c: &mut Criterion) {
    let mut group = c.benchmark_group("canvas_skia");
    let bounds = Rect::from_wh(SIZE, SIZE);
    for &n in &[10usize, 100, 1_000] {
        for (mode, direct) in [("direct", true), ("recorded", false)] {
            let (store, node, sys) = canvas_node(n, direct);
            let mut recorder = PictureRecorder::new();
            group.bench_with_input(BenchmarkId::new(format!("record_{mode}"), n), &n, |b, _| {
                b.iter(|| {
                    let canvas = recorder.begin_recording(bounds, false);
                    let target = PluginCanvas::new(canvas, SIZE, SIZE, Rgba::WHITE);
                    assert!(sys.paint(black_box(&store), node, &target));
                    black_box(recorder.finish_recording_as_picture(Some(&bounds)))
                });
            });
        }

        // Warm path: replay the recorded picture onto a CPU Skia raster.
        let (store, node, sys) = canvas_node(n, false);
        let mut recorder = PictureRecorder::new();
        let target = PluginCanvas::new(
            recorder.begin_recording(bounds, false),
            SIZE,
            SIZE,
            Rgba::WHITE,
        );
        assert!(sys.paint(&store, node, &target));
        let picture = recorder
            .finish_recording_as_picture(Some(&bounds))
            .expect("picture");
        let mut surface = CpuSkiaSurface::new(SIZE as u32, SIZE as u32).expect("cpu surface");
        group.bench_with_input(BenchmarkId::new("replay_cpu_raster", n), &n, |b, _| {
            b.iter(|| {
                surface
                    .canvas()
                    .draw_picture(black_box(&picture), None, None);
            });
        });
    }
    group.finish();
}

fn bench_draw_list_record(c: &mut Criterion) {
    c.bench_function("canvas_skia/draw_list_record_1000", |b| {
        b.iter(|| black_box(DrawList::record(|p| emit_compact_primitives(p, 1_000))));
    });
}

criterion_group!(benches, bench_canvas_skia, bench_draw_list_record);
criterion_main!(benches);
