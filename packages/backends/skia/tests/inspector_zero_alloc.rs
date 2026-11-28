//! Strict `CountingAlloc` zero-allocation guards for `SkiaBackend`'s Visual Layout Inspector:
//!
//! 1. **Inspector OFF**: `size_of::<Option<Box<InspectorState>>>() == size_of::<usize>()`,
//!    `box_edges_capacity() == 0`, steady-state 1,000-node `commit` + `build_inspector_overlays`
//!    performs **0 heap allocations**.
//! 2. **Inspector ON steady-state**: hovered box-model + 64 active paint flashes + stacking
//!    context badges + flash decay perform **0 heap allocations** after warm-up.
//!
//! Run with `--test-threads=1`.

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use nve_abi::SurfaceId;
use nve_backend_skia::{InspectorFlags, InspectorState, SkiaBackend};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{FlexDirection, Layout, Position, Visual};

struct CountingAlloc;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

// SAFETY: Delegates directly to `System`; `try_with` guards against TLS teardown panics.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Forwards the caller's validated `GlobalAlloc::alloc` contract to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        // SAFETY: Forwards the caller's validated `GlobalAlloc::dealloc` contract to `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Forwards the caller's validated `GlobalAlloc::realloc` contract to `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn measure_allocs<F: FnOnce()>(f: F) -> usize {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    let _ = COUNTING.try_with(|c| c.set(true));
    f();
    let _ = COUNTING.try_with(|c| c.set(false));
    ALLOC_COUNT.load(Ordering::SeqCst)
}

fn build_1k_scene() -> (NodeStore, ChangeSet, SkiaBackend, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );

    let nodes = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(800.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);
        let mut children = Vec::with_capacity(1000);
        for i in 0..1000usize {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(240.0))
                .height(Length::points(24.0))
                .margin_left(Length::points(8.0))
                .padding_left(Length::points(12.0))
                .padding_top(Length::points(4.0))
                .position(if i % 64 == 0 {
                    Position::Relative
                } else {
                    Position::Static
                });
            let vis = tx
                .edit::<Visual>(n)
                .background(Rgba::rgb((i % 200) as u8, 80, 140))
                .border_width(1.0);
            if i % 64 == 0 {
                vis.z_index(Some((i / 64) as i32 + 1));
            }
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
        children
    };
    backend.commit(&store, &changes).expect("initial 1k commit");
    (store, changes, backend, nodes)
}

#[test]
fn inspector_disabled_zero_allocs_and_8b_pointer_footprint() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(
        core::mem::size_of::<Option<Box<InspectorState>>>(),
        core::mem::size_of::<usize>()
    );

    let (mut store, mut changes, mut backend, nodes) = build_1k_scene();
    assert_eq!(backend.inspector_flags(), InspectorFlags::NONE);
    assert_eq!(backend.layout_engine().box_edges_capacity(), 0);

    // Warm up COMPOSITE edit scratch.
    for frame in 0..4u32 {
        let mut tx = store.tx();
        tx.edit::<Visual>(nodes[0])
            .opacity(if frame % 2 == 0 { 0.8 } else { 0.9 });
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("warm commit");
    }

    let allocs = measure_allocs(|| {
        for frame in 0..40u32 {
            let mut tx = store.tx();
            tx.edit::<Visual>(nodes[0])
                .opacity(if frame % 2 == 0 { 0.7 } else { 0.95 });
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("steady off commit");
            assert!(black_box(backend.build_inspector_overlays(&store, 250)).is_none());
            assert!(black_box(backend.inspector_node_snapshot(&store, nodes[0])).is_some());
        }
    });
    assert_eq!(allocs, 0, "inspector OFF steady state must do 0 allocs");
    assert_eq!(backend.layout_engine().box_edges_capacity(), 0);
}

#[test]
fn inspector_enabled_steady_state_64_flashes_zero_allocs() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut store, mut changes, mut backend, nodes) = build_1k_scene();

    backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
    backend.inspector_set_inspected_node(Some(nodes[0]));

    // Warm up 64 active paint flashes, stacking badges, box-model bands, and overlay scratch.
    for frame in 0..3u8 {
        let mut tx = store.tx();
        for (i, &n) in nodes.iter().take(64).enumerate() {
            tx.edit::<Visual>(n).background(Rgba::rgb(
                ((i as u8).wrapping_add(frame.wrapping_mul(17))) | 1,
                90,
                180,
            ));
        }
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("warm on commit");
        let ov = backend
            .build_inspector_overlays(&store, 420)
            .expect("overlays present");
        assert!(ov.rects.len() >= 64, "expected >=64 flash+box rects");
        assert!(!ov.labels.is_empty(), "expected HUD + tooltip + SC labels");
    }

    let allocs = measure_allocs(|| {
        for frame in 3..15u8 {
            let mut tx = store.tx();
            for (i, &n) in nodes.iter().take(64).enumerate() {
                tx.edit::<Visual>(n).background(Rgba::rgb(
                    ((i as u8).wrapping_add(frame.wrapping_mul(19))) | 1,
                    110,
                    200,
                ));
            }
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("steady on commit");
            let ov = backend
                .build_inspector_overlays(&store, 420)
                .expect("overlays");
            black_box(ov.rects.len());
            black_box(ov.labels.len());
            assert!(black_box(backend.inspector_node_snapshot(&store, nodes[0])).is_some());
            black_box(backend.inspector_advance_frame());
        }
    });
    assert_eq!(
        allocs, 0,
        "inspector ON steady-state (64 flashes + box-model + SC badges + decay) must do 0 allocs"
    );

    // Disabling reclaims opt-in Taffy box_edges capacity back to 0.
    backend.set_inspector_flags(InspectorFlags::NONE);
    assert_eq!(backend.layout_engine().box_edges_capacity(), 0);
}
