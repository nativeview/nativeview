//! Strict zero-allocation (`CountingAlloc`) guards for Slice 4C retained `CompositorScene`
//! 120 Hz `COMPOSITE` hot paths (scroll, opacity/transform animation, and single-node composite
//! commits + software/Skia replay).
//!
//! Run with `--test-threads=1` so the global allocator counter observes only this test's thread.

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use nve_abi::ColorRgba;
use nve_components::motion::{EasingCurve, TransitionProperty, TransitionSpec};
use nve_components::tables::{
    FlexDirection, Layout, Motion, Overflow, Scroll, Transform, Transitions, Visual,
};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

use nve_backend_skia::raster::PixelBuffer;
use nve_backend_skia::{SceneDirtyKind, SkiaBackend};

struct CountingAlloc;

static TRACKING: AtomicBool = AtomicBool::new(false);
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

// SAFETY: Delegates directly to the system allocator and increments a relaxed atomic counter.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        if TRACKING.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Delegates directly to the system allocator with caller-provided layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        // SAFETY: Delegates directly to the system allocator for a pointer allocated by `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
        if TRACKING.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Delegates directly to the system allocator with caller-provided invariants.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn measure_allocs<F: FnOnce()>(f: F) -> usize {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    TRACKING.store(true, Ordering::SeqCst);
    f();
    TRACKING.store(false, Ordering::SeqCst);
    ALLOC_COUNT.load(Ordering::SeqCst)
}

fn build_1000_node_scroll_scene() -> (NodeStore, ChangeSet, SkiaBackend, NodeId, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        1,
        Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        },
    );

    let (scroll, cards) = {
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

        let mut cards = Vec::with_capacity(1000);
        for i in 0..1000usize {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(300.0))
                .height(Length::points(20.0));
            tx.edit::<Visual>(c)
                .background(Rgba::rgb((i & 255) as u8, 80, 140))
                .border_radius(4.0);
            cards.push(c);
        }
        tx.set_children(scroll, &cards);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, cards)
    };
    backend.commit(&store, &changes).expect("initial 1k commit");
    (store, changes, backend, scroll, cards)
}

#[test]
fn scroll_120hz_fast_path_and_software_replay_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (store, _changes, mut backend, scroll, _cards) = build_1000_node_scroll_scene();
    let mut buf = PixelBuffer::new(320, 240);

    // Warm up one scroll + software replay so scroll_offsets map already contains `scroll`.
    backend.set_scroll_offset(&store, scroll, 0.0, 16.0);
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);
    let emitted_before = backend.scene().stats().chunks_emitted;

    let allocs = measure_allocs(|| {
        for step in 1..=10u32 {
            backend.set_scroll_offset(&store, scroll, 0.0, (step as f32) * 32.0);
            backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);
        }
    });

    assert_eq!(
        backend.scene().stats().chunks_emitted,
        emitted_before,
        "120 Hz scroll must emit 0 paint chunks"
    );
    assert_eq!(
        allocs, 0,
        "10x 120 Hz scroll + software CompositorScene replay must perform 0 heap allocations, got {allocs}"
    );
}

#[test]
fn composite_only_opacity_and_transform_commit_1000_nodes_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut store, mut changes, mut backend, _scroll, cards) = build_1000_node_scroll_scene();
    let target = cards[0];

    // Pre-attach Transform + warm up one COMPOSITE commit so `ChangeSet` vecs have capacity.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(target).opacity(0.9);
        tx.edit::<Transform>(target).translate_x(4.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warmup composite");
    let emitted_before = backend.scene().stats().chunks_emitted;

    let allocs = measure_allocs(|| {
        for step in 1..=10u32 {
            let mut tx = store.tx();
            tx.edit::<Visual>(target).opacity(0.5 + (step as f32) * 0.04);
            tx.edit::<Transform>(target).translate_x((step as f32) * 2.0);
            tx.commit_into(&mut changes);
            let _ = backend.commit(&store, &changes);
        }
    });

    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::CompositeOnly)
    );
    assert_eq!(
        backend.scene().stats().chunks_emitted,
        emitted_before,
        "COMPOSITE-only commit must emit 0 paint chunks"
    );
    assert_eq!(
        allocs, 0,
        "10x 1,000-node COMPOSITE-only opacity+transform commits must perform 0 heap allocations, got {allocs}"
    );
}

#[test]
fn advance_animations_opacity_and_transform_120hz_zero_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut store, mut changes, mut backend, _scroll, cards) = build_1000_node_scroll_scene();
    let target = cards[0];
    let mut buf = PixelBuffer::new(320, 240);

    {
        let mut tx = store.tx();
        tx.edit::<Motion>(target).transitions(Some(Transitions::new(vec![
            TransitionSpec {
                property: TransitionProperty::Opacity,
                duration_ms: 500,
                delay_ms: 0,
                easing: EasingCurve::Linear,
                reduced_motion_instant: true,
            },
            TransitionSpec {
                property: TransitionProperty::Transform,
                duration_ms: 500,
                delay_ms: 0,
                easing: EasingCurve::Linear,
                reduced_motion_instant: true,
            },
        ])));
        tx.edit::<Visual>(target).opacity(1.0);
        tx.edit::<Transform>(target).translate_x(0.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("attach motion");

    // Trigger transition.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(target).opacity(0.2);
        tx.edit::<Transform>(target).translate_x(40.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("trigger motion");
    assert!(backend.needs_next_frame());

    // Warm one tick so motion_scratch has capacity >= 1.
    backend.advance_animations(&store, 1.0 / 120.0);
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);
    let emitted_before = backend.scene().stats().chunks_emitted;

    let allocs = measure_allocs(|| {
        for _ in 0..10 {
            let _ = backend.advance_animations(&store, 1.0 / 120.0);
            backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);
        }
    });

    assert_eq!(
        backend.scene().stats().chunks_emitted,
        emitted_before,
        "opacity+transform animation ticks must emit 0 paint chunks"
    );
    assert_eq!(
        allocs, 0,
        "10x 120 Hz opacity+transform animation ticks + software replay must perform 0 heap allocations, got {allocs}"
    );
}

#[cfg(feature = "skia")]
#[test]
fn skia_cpu_scene_warm_scroll_replay_zero_rust_allocs() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    use nve_backend_skia::gpu::CpuSkiaSurface;

    let (store, _changes, mut backend, scroll, _cards) = build_1000_node_scroll_scene();
    let mut surface = CpuSkiaSurface::new(320, 240).expect("cpu skia surface");

    // Warm up one scroll + Skia render.
    backend.set_scroll_offset(&store, scroll, 0.0, 24.0);
    surface
        .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::BLACK, None)
        .expect("warm skia scene");

    let allocs = measure_allocs(|| {
        for step in 1..=5u32 {
            backend.set_scroll_offset(&store, scroll, 0.0, (step as f32) * 40.0);
            let _ = surface.render_scene_cached_with_plugins(
                backend.scene(),
                1.0,
                ColorRgba::BLACK,
                None,
            );
        }
    });

    assert_eq!(
        allocs, 0,
        "warm Skia CPU CompositorScene scroll replay must perform 0 Rust heap allocations, got {allocs}"
    );
}
