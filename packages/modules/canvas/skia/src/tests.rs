use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaBackend};
use nativeview_canvas::{CanvasOp, CanvasPaintSize, CanvasPainter, DrawListRecorder, MAX_CLIP_DEPTH};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, Rgba, ValidatedWords};
use nativeview_tables::tables::{Layout, Visual};
use skia_safe::Color;

use super::*;

fn paint_all_edge_cases(p: &mut impl CanvasPainter) {
    p.clear(ColorRgba::rgb(12, 16, 24));
    // Valid primitives across all 8 ops.
    p.fill_rect(2.0, 2.0, 20.0, 12.0, ColorRgba::rgb(220, 40, 40));
    p.fill_rounded_rect(6.0, 18.0, 24.0, 16.0, 5.0, ColorRgba::rgb(40, 200, 110));
    p.fill_circle(48.0, 16.0, 8.0, ColorRgba::rgb(50, 120, 240));
    p.stroke_line(4.0, 40.0, 58.0, 52.0, 2.5, ColorRgba::rgb(245, 190, 40));
    // 1-point polyline dot.
    p.stroke_polyline(&[(50.0, 44.0)], 4.0, ColorRgba::rgb(255, 90, 180));
    // Multi-point polyline containing NaN / Inf gaps (must split cleanly without drawing to 0,0).
    p.stroke_polyline(
        &[
            (6.0, 56.0),
            (20.0, 48.0),
            (f32::NAN, 10.0),
            (30.0, 58.0),
            (44.0, 50.0),
            (f32::INFINITY, f32::NEG_INFINITY),
            (56.0, 58.0),
        ],
        2.0,
        ColorRgba::rgb(180, 240, 255),
    );
    // Degenerate / non-finite inputs that must be skipped identically.
    p.fill_rect(f32::NAN, 0.0, 10.0, 10.0, ColorRgba::WHITE);
    p.fill_rect(0.0, 0.0, -5.0, 10.0, ColorRgba::WHITE);
    p.fill_rounded_rect(
        4.0,
        4.0,
        10.0,
        10.0,
        -3.0,
        ColorRgba::rgba(255, 255, 255, 80),
    );
    p.fill_circle(10.0, 10.0, -4.0, ColorRgba::WHITE);
    p.fill_circle(10.0, f32::INFINITY, 4.0, ColorRgba::WHITE);
    p.stroke_line(0.0, 0.0, f32::NAN, 10.0, 2.0, ColorRgba::WHITE);
    p.stroke_line(0.0, 0.0, 10.0, 10.0, -1.0, ColorRgba::WHITE);
    // 66 nested clips + 2 restores -> 64th clip stays active; 3rd restore pops 64th.
    for _ in 0..(MAX_CLIP_DEPTH - 1) {
        p.clip_rect(0.0, 0.0, 64.0, 64.0);
    }
    p.clip_rect(10.0, 10.0, 14.0, 14.0);
    p.clip_rect(0.0, 0.0, 1.0, 1.0);
    p.clip_rect(0.0, 0.0, 1.0, 1.0);
    p.restore_clip();
    p.restore_clip();
    p.fill_rect(0.0, 0.0, 64.0, 64.0, ColorRgba::rgba(0, 255, 128, 140));
    p.restore_clip();
    p.fill_rect(34.0, 26.0, 10.0, 10.0, ColorRgba::rgb(255, 255, 0));
    // Intentionally leave 63 clips unclosed to exercise the painter's unwind on drop.
}

/// Runs `paint` with a [`SkiaCanvasPainter`] on a fresh transparent `w x h` CPU Skia raster.
fn paint_raster(
    w: u32,
    h: u32,
    paint: impl FnOnce(&mut SkiaCanvasPainter<'_>, CanvasPaintSize),
) -> PixelBuffer {
    let mut surface = CpuSkiaSurface::new(w, h).expect("cpu surface");
    let canvas = surface.canvas();
    canvas.clear(Color::TRANSPARENT);
    let saved = canvas.save_count();
    {
        let target = PluginCanvas::new(canvas, w as f32, h as f32, Rgba::WHITE);
        let (mut painter, size) = SkiaCanvasPainter::new(&target);
        paint(&mut painter, size);
    }
    assert_eq!(
        canvas.save_count(),
        saved,
        "painter must unwind every clip it opened"
    );
    let mut buf = PixelBuffer::new_transparent_rgba(w, h);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

#[test]
fn direct_and_recorded_wire_draw_list_render_identically_across_all_ops_and_edge_cases() {
    let direct = paint_raster(64, 64, |p, size| {
        assert_eq!(size, CanvasPaintSize::new(64.0, 64.0));
        paint_all_edge_cases(p);
    });

    // Recorded DrawList -> flat wire words -> ValidatedWords -> DrawListView::replay.
    let dl = DrawList::record(paint_all_edge_cases);
    let mut words = Vec::new();
    assert!(dl.write_words(&mut words));
    let vw = ValidatedWords::<DrawList>::try_new(&words).expect("valid wire DrawList");
    let recorded = paint_raster(64, 64, |p, _| DrawList::view(vw).replay(p));

    assert_eq!(
        direct.pixels(),
        recorded.pixels(),
        "direct and recorded paths must match"
    );
    assert_eq!(direct.alpha(), recorded.alpha());
    assert_eq!(direct.get_rgb(3, 3), Some((220, 40, 40)));
    // The 64th clip (10..24) bounds the translucent green fill.
    assert_ne!(direct.get_rgb(12, 12), direct.get_rgb(30, 30));
    assert_eq!(direct.get_rgb(38, 30), Some((255, 255, 0)));
}

/// Builds a red 64x64 backdrop with a direct canvas child painted by `paint`.
fn backdrop_with_direct_canvas(
    paint: impl Fn(&mut dyn CanvasPainter, CanvasPaintSize) + Send + Sync + 'static,
) -> (NodeStore, SkiaBackend) {
    let reg = DirectCanvasRegistry::new();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let bg = tx.create();
        let canvas_node = tx.create();
        tx.set_children(NodeId::ROOT, &[bg]);
        tx.set_children(bg, &[canvas_node]);
        tx.edit::<Layout>(bg)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        tx.edit::<Visual>(bg).background(Rgba::rgb(200, 40, 20));
        tx.edit::<Layout>(canvas_node)
            .width(Length::points(64.0))
            .height(Length::points(64.0));
        reg.bind(&mut tx, canvas_node, move |p, size| paint(p, size));
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::with_direct(reg));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 64.0,
            height: 64.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    (store, backend)
}

#[test]
fn clear_transparent_and_translucent_stay_plugin_local_over_backdrop() {
    let (store, mut backend) = backdrop_with_direct_canvas(|p, _| {
        // Initial transparent clear (like `paint_sparkline`) must preserve the backdrop.
        p.clear(ColorRgba::TRANSPARENT);
        // Solid white left half, then post-draw transparent clear over the top-left quadrant.
        p.fill_rect(0.0, 0.0, 32.0, 64.0, ColorRgba::WHITE);
        p.clip_rect(0.0, 0.0, 32.0, 32.0);
        p.clear(ColorRgba::TRANSPARENT);
        p.restore_clip();
        // Yellow bottom-right replaced by a translucent blue `Src` clear over the red backdrop.
        p.clip_rect(32.0, 32.0, 32.0, 32.0);
        p.fill_rect(32.0, 32.0, 32.0, 32.0, ColorRgba::rgb(255, 255, 0));
        p.clear(ColorRgba::rgba(0, 80, 240, 128));
        p.restore_clip();
    });
    for scale in [1.0f32, 2.0] {
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 64.0,
                height: 64.0,
                scale_factor: scale,
            },
        );
        backend
            .commit(&store, &ChangeSet::default())
            .expect("scale commit");
        let px = (64.0 * scale) as u32;
        let mut buf = PixelBuffer::new(px, px);
        backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);
        let at = |x: f32, y: f32| buf.get_rgb((x * scale) as u32, (y * scale) as u32);
        assert_eq!(
            at(48.0, 16.0),
            Some((200, 40, 20)),
            "@{scale}x untouched backdrop"
        );
        assert_eq!(
            at(16.0, 16.0),
            Some((200, 40, 20)),
            "@{scale}x cleared hole shows backdrop"
        );
        assert_eq!(
            at(16.0, 48.0),
            Some((255, 255, 255)),
            "@{scale}x white fill"
        );
        let (r, g, b) = at(48.0, 48.0).expect("bottom-right pixel");
        assert!(
            r.abs_diff(100) <= 2 && g.abs_diff(60) <= 2 && b.abs_diff(130) <= 2,
            "@{scale}x translucent clear over red backdrop ~(100,60,130), got ({r},{g},{b})"
        );
    }
}

#[test]
fn hostile_wire_draw_list_from_ops_balances_66_clips_and_unmatched_restores() {
    let mut ops = vec![
        CanvasOp::RestoreClip, // unmatched leading restore
        CanvasOp::Clear {
            color: ColorRgba::BLACK,
        },
    ];
    for _ in 0..(MAX_CLIP_DEPTH - 1) {
        ops.push(CanvasOp::ClipRect {
            x: 0.0,
            y: 0.0,
            w: 32.0,
            h: 32.0,
        });
    }
    // 64th live clip, then 65th & 66th overflow clips.
    ops.push(CanvasOp::ClipRect {
        x: 4.0,
        y: 4.0,
        w: 8.0,
        h: 8.0,
    });
    ops.push(CanvasOp::ClipRect {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    });
    ops.push(CanvasOp::ClipRect {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    });
    // Two restores absorb overflow; green fill stays inside 64th clip.
    ops.push(CanvasOp::RestoreClip);
    ops.push(CanvasOp::RestoreClip);
    ops.push(CanvasOp::FillRect {
        x: 0.0,
        y: 0.0,
        w: 32.0,
        h: 32.0,
        color: ColorRgba::rgb(0, 255, 0),
    });
    // Third restore pops 64th clip; blue fill paints outside (4..12).
    ops.push(CanvasOp::RestoreClip);
    ops.push(CanvasOp::FillRect {
        x: 16.0,
        y: 16.0,
        w: 8.0,
        h: 8.0,
        color: ColorRgba::rgb(0, 0, 255),
    });

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Canvas>(n)
        .draw_list_ephemeral(&DrawList::from_ops(ops))
        .generation(1);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu surface");
    let canvas = surface.canvas();
    let saved = canvas.save_count();
    let target = PluginCanvas::new(canvas, 32.0, 32.0, Rgba::WHITE);
    assert!(CanvasSkiaSystem::new().paint(&store, n, &target));
    assert_eq!(canvas.save_count(), saved);
    let mut buf = PixelBuffer::new(32, 32);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(6, 6), Some((0, 255, 0)));
    assert_eq!(buf.get_rgb(1, 1), Some((0, 0, 0)));
    assert_eq!(buf.get_rgb(20, 20), Some((0, 0, 255)));
}

#[test]
fn skia_backend_direct_lifecycle_cleans_up_on_detach_remove_recycle_and_reset() {
    let reg = DirectCanvasRegistry::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::with_direct(reg.clone()));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 64.0,
            height: 64.0,
            scale_factor: 1.0,
        },
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let guard_a = Arc::new(AtomicU32::new(0));
    let guard_b = Arc::new(AtomicU32::new(0));
    let guard_c = Arc::new(AtomicU32::new(0));

    let (na, nb, nc) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        for (n, g) in [(a, &guard_a), (b, &guard_b), (c, &guard_c)] {
            tx.edit::<Layout>(n)
                .width(Length::points(16.0))
                .height(Length::points(16.0));
            let g = Arc::clone(g);
            reg.bind(&mut tx, n, move |p, size| {
                g.fetch_add(1, Ordering::Relaxed);
                p.fill_rect(
                    0.0,
                    0.0,
                    size.width,
                    size.height,
                    ColorRgba::rgb(0, 200, 100),
                );
            });
        }
        tx.commit_into(&mut changes);
        (a, b, c)
    };
    backend.commit(&store, &changes).expect("initial commit");
    assert_eq!(reg.len(), 3);
    assert_eq!(Arc::strong_count(&guard_a), 2);

    // 1. Detach `Canvas` from `na` -> drops closure immediately.
    {
        let mut tx = store.tx();
        tx.detach::<Canvas>(na);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach commit");
    assert_eq!(reg.len(), 2);
    assert!(!reg.contains(na));
    assert_eq!(Arc::strong_count(&guard_a), 1);

    // 2. Remove `nb` -> drops closure immediately & recycled NodeId has no stale entry.
    {
        let mut tx = store.tx();
        tx.remove(nb);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("remove commit");
    assert_eq!(reg.len(), 1);
    assert!(!reg.contains(nb));
    assert_eq!(Arc::strong_count(&guard_b), 1);

    let recycled = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[na, nc, n]);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(recycled.index(), nb.index());
    assert_ne!(recycled, nb);
    assert!(!reg.contains(recycled));

    // 3. `backend.reset()` -> clears all remaining direct entries (`nc`) and drops its Arc.
    backend.reset();
    assert_eq!(reg.len(), 0);
    assert!(!reg.contains(nc));
    assert_eq!(Arc::strong_count(&guard_c), 1);

    // Recorded DrawList fallback still works when `CanvasSkiaSystem` has an empty registry.
    let mut rec = DrawListRecorder::new();
    rec.clear(ColorRgba::rgb(30, 40, 50));
    let mut store2 = NodeStore::new();
    let mut tx = store2.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Canvas>(n)
        .draw_list_ephemeral(&rec.finish())
        .generation(1);
    tx.commit_into(&mut changes);
    let mut surface = CpuSkiaSurface::new(16, 16).expect("cpu surface");
    let target = PluginCanvas::new(surface.canvas(), 16.0, 16.0, Rgba::WHITE);
    assert!(CanvasSkiaSystem::with_direct(reg).paint(&store2, n, &target));
    let mut buf = PixelBuffer::new(16, 16);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(4, 4), Some((30, 40, 50)));
}
