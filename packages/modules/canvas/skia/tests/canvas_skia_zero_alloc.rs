//! Thread-local `CountingAlloc` zero-allocation hot-path guards and plugin picture cache tests
//! for `nve-canvas-skia` ([INV:plugins-native-skia]).

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaBackend, SkiaTableSystem,
};
use nve_canvas::{Canvas, CanvasOp, CanvasPainter, DirectCanvasRegistry, DrawList, MAX_CLIP_DEPTH};
use nve_canvas_skia::{CanvasSkiaSystem, SkiaCanvasPainter};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::Layout;

thread_local! {
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

static SERIAL_TEST: Mutex<()> = Mutex::new(());

struct CountingAlloc;

// SAFETY: Delegates directly to `std::alloc::System` while counting per-thread allocations.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
        // SAFETY: Preconditions upheld by caller and delegated to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        // SAFETY: Preconditions upheld by caller and delegated to `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
        let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
        // SAFETY: Preconditions upheld by caller and delegated to `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (usize, R) {
    let before = THREAD_ALLOCS.with(Cell::get);
    let r = f();
    let after = THREAD_ALLOCS.with(Cell::get);
    (after.wrapping_sub(before), r)
}

#[test]
fn counting_alloc_probe_detects_real_heap_allocation() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (probe_allocs, probe_box) = measure_allocs(|| Box::new(black_box([1u64; 16])));
    black_box(&probe_box);
    assert!(
        probe_allocs >= 1,
        "CountingAlloc positive probe must observe >= 1 allocation, got {probe_allocs}"
    );
}

fn read_back(surface: &mut CpuSkiaSurface, size: u32) -> PixelBuffer {
    let mut buf = PixelBuffer::new(size, size);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

#[test]
fn skia_canvas_painter_all_8_ops_allocate_zero() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu surface");
    let poly = [(2.0f32, 28.0), (12.0, 16.0), (22.0, 24.0), (30.0, 8.0)];
    let target = PluginCanvas::new(surface.canvas(), 32.0, 32.0, Rgba::WHITE);
    // Warm Skia-side lazy state (paint, path builder) once outside the measured window.
    drop(SkiaCanvasPainter::new(&target));

    let (allocs, ()) = measure_allocs(|| {
        for _ in 0..16 {
            let (mut p, _) = SkiaCanvasPainter::new(&target);
            p.clear(ColorRgba::BLACK);
            p.fill_rect(2.0, 2.0, 28.0, 28.0, ColorRgba::rgb(20, 40, 60));
            p.fill_rounded_rect(4.0, 4.0, 20.0, 12.0, 4.0, ColorRgba::rgb(0, 200, 120));
            p.fill_circle(24.0, 24.0, 4.0, ColorRgba::rgb(0, 120, 255));
            p.stroke_line(1.0, 1.0, 30.0, 30.0, 2.0, ColorRgba::rgb(255, 180, 0));
            p.stroke_polyline(black_box(&poly), 2.0, ColorRgba::rgb(240, 80, 160));
            for _ in 0..(MAX_CLIP_DEPTH + 2) {
                p.clip_rect(4.0, 4.0, 16.0, 16.0);
            }
            p.restore_clip();
            p.restore_clip();
            p.fill_rect(0.0, 0.0, 32.0, 32.0, ColorRgba::rgb(0, 255, 0));
            p.restore_clip();
        }
    });

    let buf = read_back(&mut surface, 32);
    assert_eq!(buf.get_rgb(8, 8), Some((0, 255, 0)));
    assert_eq!(
        allocs, 0,
        "SkiaCanvasPainter across all 8 ops + clip overflow must make 0 Rust heap allocations"
    );
}

#[test]
fn recorded_draw_list_replay_through_canvas_skia_system_allocates_zero() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut ops = vec![
        CanvasOp::Clear {
            color: ColorRgba::BLACK,
        },
        CanvasOp::FillRect {
            x: 2.0,
            y: 2.0,
            w: 28.0,
            h: 28.0,
            color: ColorRgba::rgb(20, 40, 60),
        },
        CanvasOp::FillRoundedRect {
            x: 4.0,
            y: 4.0,
            w: 20.0,
            h: 12.0,
            radius: 4.0,
            color: ColorRgba::rgb(0, 200, 120),
        },
        CanvasOp::FillCircle {
            cx: 24.0,
            cy: 24.0,
            radius: 4.0,
            color: ColorRgba::rgb(0, 120, 255),
        },
        CanvasOp::StrokeLine {
            x0: 1.0,
            y0: 1.0,
            x1: 30.0,
            y1: 30.0,
            width: 2.0,
            color: ColorRgba::rgb(255, 180, 0),
        },
        CanvasOp::StrokePolyline {
            points: vec![(2.0, 28.0), (12.0, 16.0), (22.0, 24.0), (30.0, 8.0)],
            width: 2.0,
            color: ColorRgba::rgb(240, 80, 160),
        },
    ];
    for _ in 0..(MAX_CLIP_DEPTH + 2) {
        ops.push(CanvasOp::ClipRect {
            x: 4.0,
            y: 4.0,
            w: 16.0,
            h: 16.0,
        });
    }
    ops.push(CanvasOp::RestoreClip);
    ops.push(CanvasOp::RestoreClip);
    ops.push(CanvasOp::FillRect {
        x: 0.0,
        y: 0.0,
        w: 32.0,
        h: 32.0,
        color: ColorRgba::rgb(0, 255, 0),
    });
    ops.push(CanvasOp::RestoreClip);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<Canvas>(node)
        .draw_list_ephemeral(DrawList::from_ops(ops))
        .generation(1);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = CanvasSkiaSystem::new();
    let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu surface");
    let target = PluginCanvas::new(surface.canvas(), 32.0, 32.0, Rgba::WHITE);
    assert!(sys.paint(&store, node, &target));
    let (allocs, ()) = measure_allocs(|| {
        for _ in 0..16 {
            assert!(sys.paint(black_box(&store), node, &target));
        }
    });

    assert_eq!(read_back(&mut surface, 32).get_rgb(8, 8), Some((0, 255, 0)));
    assert_eq!(
        allocs, 0,
        "CanvasSkiaSystem::paint recorded replay must make 0 Rust heap allocations"
    );
}

#[test]
fn direct_mode_120hz_invalidate_record_and_replay_allocates_zero() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let reg = DirectCanvasRegistry::new();
    let frame = Arc::new(AtomicU32::new(0));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        let f = Arc::clone(&frame);
        reg.bind(&mut tx, n, move |p, size| {
            let step = (f.load(Ordering::Relaxed) % 255) as u8;
            p.clear(ColorRgba::rgb(step, 40, 80));
            p.fill_rect(
                4.0,
                4.0,
                size.width - 8.0,
                size.height - 8.0,
                ColorRgba::rgb(20, step, 200),
            );
        });
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::with_direct(reg.clone()));
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 32.0,
            height: 32.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("initial commit");

    // A persistent CPU Skia surface: the frame loop of a real presenter.
    let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu skia surface");
    let mut buf = PixelBuffer::new(32, 32);
    let mut render = |backend: &mut SkiaBackend, store: &NodeStore, buf: &mut PixelBuffer| {
        let (scene, registry) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, registry)))
            .expect("render scene");
        surface.copy_to_pixel_buffer(buf).expect("readback");
    };
    // Warm 2 frames so `ChangeSet`, `CompositorScene`, and `SkiaBackend` scratch buffers stabilize.
    for warm in 1..=2u32 {
        frame.store(warm, Ordering::Relaxed);
        {
            let mut tx = store.tx();
            assert!(reg.invalidate(&mut tx, node).is_some());
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("warm commit");
        render(&mut backend, &store, &mut buf);
    }

    let (allocs, ()) = measure_allocs(|| {
        for f in 3..63u32 {
            frame.store(f, Ordering::Relaxed);
            {
                let mut tx = store.tx();
                let g = reg.invalidate(&mut tx, node).expect("bound node");
                black_box(g);
                tx.commit_into(&mut changes);
            }
            backend.commit(&store, &changes).expect("steady commit");
            render(&mut backend, &store, &mut buf);
        }
    });

    assert_eq!(buf.get_rgb(10, 10), Some((20, 62, 200)));
    assert_eq!(
        allocs, 0,
        "120 Hz DirectCanvasRegistry::invalidate + SkiaBackend::commit + CPU Skia frame must make 0 Rust heap allocations"
    );
}

fn set_scale(backend: &mut SkiaBackend, store: &NodeStore, size: f32, scale: f32) {
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: size,
            height: size,
            scale_factor: scale,
        },
    );
    backend
        .commit(store, &ChangeSet::default())
        .expect("viewport commit");
}

/// Static recorded sibling stays a picture hit while the direct sibling re-records exactly once
/// per invalidation; backing-scale changes replay without re-recording; removal leaks nothing.
#[test]
fn plugin_pictures_record_once_per_epoch_and_replay_across_scales_with_zero_leak() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let reg = DirectCanvasRegistry::new();
    let anim_calls = Arc::new(AtomicU32::new(0));
    let anim_red = Arc::new(AtomicU32::new(10));
    let static_dl = DrawList::record(|p| {
        p.clear(ColorRgba::rgb(16, 185, 129));
        p.fill_rect(4.0, 4.0, 32.0, 32.0, ColorRgba::rgb(16, 185, 129));
    });

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (static_node, anim_node) = {
        let mut tx = store.tx();
        let s = tx.create();
        let a = tx.create();
        tx.set_children(NodeId::ROOT, &[s, a]);
        for n in [s, a] {
            tx.edit::<Layout>(n)
                .width(Length::points(40.0))
                .height(Length::points(40.0));
        }
        tx.edit::<Canvas>(s)
            .draw_list_ephemeral(static_dl)
            .generation(1);
        let ac = Arc::clone(&anim_calls);
        let ar = Arc::clone(&anim_red);
        reg.bind(&mut tx, a, move |p, size| {
            ac.fetch_add(1, Ordering::Relaxed);
            let r = (ar.load(Ordering::Relaxed) % 255) as u8;
            p.fill_rect(
                0.0,
                0.0,
                size.width,
                size.height,
                ColorRgba::rgb(r, 40, 220),
            );
        });
        tx.commit_into(&mut changes);
        (s, a)
    };

    let mut backend = SkiaBackend::new();
    backend.register_table_system(CanvasSkiaSystem::with_direct(reg.clone()));
    set_scale(&mut backend, &store, 120.0, 1.0);
    backend.commit(&store, &changes).expect("initial commit");

    let mut surface = CpuSkiaSurface::new(240, 240).expect("cpu surface");
    let render = |surface: &mut CpuSkiaSurface, b: &mut SkiaBackend, s: &NodeStore, scale: f32| {
        surface.reset_cache_stats();
        let (scene, table_reg) = b.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, scale, ColorRgba::BLACK, Some((s, table_reg)))
            .expect("render scene");
        surface.cache_stats()
    };

    let f0 = render(&mut surface, &mut backend, &store, 1.0);
    assert_eq!(
        (f0.plugin_recordings, f0.plugin_hits),
        (2, 0),
        "cold frame records both"
    );
    assert_eq!(anim_calls.load(Ordering::Relaxed), 1);

    for frame in 1..=10u32 {
        anim_red.store(frame * 20, Ordering::Relaxed);
        {
            let mut tx = store.tx();
            assert!(reg.invalidate(&mut tx, anim_node).is_some());
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("anim commit");
        let st = render(&mut surface, &mut backend, &store, 1.0);
        assert_eq!(
            st.plugin_recordings, 1,
            "frame {frame}: only the invalidated canvas re-records"
        );
        assert_eq!(
            st.plugin_hits, 1,
            "frame {frame}: static sibling replays its picture"
        );
    }
    assert_eq!(anim_calls.load(Ordering::Relaxed), 11);
    let buf = read_back(&mut surface, 240);
    assert_eq!(buf.get_rgb(20, 20), Some((16, 185, 129)));
    assert_eq!(buf.get_rgb(20, 60), Some((200, 40, 220)));

    // HiDPI / zoom: new backing scales replay the same pictures (vector, resolution independent).
    for scale in [2.0f32, 1.5, 1.0] {
        set_scale(&mut backend, &store, 120.0, scale);
        let st = render(&mut surface, &mut backend, &store, scale);
        assert_eq!(
            st.plugin_recordings, 0,
            "@{scale}x must replay, not re-record"
        );
        assert_eq!(st.plugin_hits, 2, "@{scale}x");
    }
    assert_eq!(
        anim_calls.load(Ordering::Relaxed),
        11,
        "scale changes never call the closure"
    );

    {
        let mut tx = store.tx();
        tx.detach::<Canvas>(static_node);
        tx.remove(anim_node);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("cleanup commit");
    assert_eq!(reg.len(), 0);
    assert_eq!(Arc::strong_count(&anim_calls), 1);
    assert_eq!(Arc::strong_count(&anim_red), 1);
}
