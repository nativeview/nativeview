//! Criterion micro-benchmarks for `nativeview-text-input-skia`: warm direct-paint `TextInputSkiaSystem`
//! rendering onto `CpuSkiaSurface` and BiDi caret / selection geometry calculation.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Typography};
use nativeview_text_input::{InputKind, TextInput};
use nativeview_text_input_skia::TextInputSkiaSystem;

fn bench_text_input_skia_direct_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut children = Vec::with_capacity(16);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(640.0));
        for i in 0..16u32 {
            let n = tx.create();
            let val = format!("Sample input line {i}");
            tx.edit::<Layout>(n)
                .width(Length::points(360.0))
                .height(Length::points(32.0));
            tx.edit::<Typography>(n).font_size(14.0);
            tx.edit::<TextInput>(n)
                .value(&val)
                .placeholder("Type here...")
                .input_kind(if i % 5 == 0 {
                    InputKind::Password
                } else {
                    InputKind::Text
                });
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
    }

    let ti_sys = TextInputSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ti_sys.clone());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 400.0, height: 640.0, scale_factor: 2.0 },
    );
    backend.commit(&store, &changes).expect("initial commit");
    backend.set_focused_node(&store, Some(children[0]));

    let mut cpu = CpuSkiaSurface::new_with_scale(800, 1280, 2.0).expect("cpu skia surface");
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 2.0, ColorRgba::WHITE, Some((&store, registry)))
        .expect("warmup render");

    c.bench_function("text_input_skia_warm_direct_paint_16", |b| {
        b.iter(|| {
            let ok = cpu
                .render_scene_cached_with_plugins(
                    black_box(scene),
                    2.0,
                    ColorRgba::WHITE,
                    Some((&store, registry)),
                )
                .is_ok();
            black_box(ok)
        });
    });

    let vrect = backend.visual_rect_of(&store, children[0]).expect("visual rect");
    c.bench_function("text_input_skia_ime_cursor_and_selection_rects", |b| {
        b.iter(|| {
            let caret = ti_sys.ime_cursor_rect(
                black_box(&store),
                backend.text_engine(),
                children[0],
                vrect,
                2.0,
            );
            let sel = ti_sys.selection_rects_for_range(
                black_box(&store),
                backend.text_engine(),
                children[0],
                vrect,
                0,
                12,
            );
            black_box((caret.is_some(), sel.len()))
        });
    });
}

criterion_group!(benches, bench_text_input_skia_direct_paint);
criterion_main!(benches);
