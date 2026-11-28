//! Zero-allocation steady-state inline `:hover` guard (`[INV:inline-hover-zero-relayout]`):
//! hovering into and out of an inline `a { href }` inside a 10-run rich paragraph performs
//! **0 heap allocations**, **0 layout passes**, and repaints strictly **1 paragraph chunk**.

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use nve_abi::SurfaceId;
use nve_backend_skia::{CursorKind, SkiaBackend};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nve_tables::interaction::{InteractionState, StateStyleRule};
use nve_tables::tables::{
    Interaction, Layout, Link, StateRules, TextContent, TextDecoration, Typography,
};

struct CountingAlloc;

static RECORDING: AtomicBool = AtomicBool::new(false);
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static SERIAL_TEST: Mutex<()> = Mutex::new(());

// SAFETY: Delegates directly to `System` global allocator while bumping a lock-free counter.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        if RECORDING.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Delegates to `System::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        // SAFETY: Delegates to `System::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
        if RECORDING.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Delegates to `System::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_allocs(f: impl FnOnce()) -> usize {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    RECORDING.store(true, Ordering::SeqCst);
    f();
    RECORDING.store(false, Ordering::SeqCst);
    ALLOC_COUNT.load(Ordering::SeqCst)
}

#[test]
fn counting_alloc_positive_probe() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let allocs = measure_allocs(|| {
        let v = black_box(vec![9u8; 64]);
        black_box(v);
    });
    assert!(allocs >= 1, "CountingAlloc must detect heap allocations");
}

#[test]
fn inline_link_hover_toggle_is_zero_alloc_zero_relayout_single_chunk() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 600.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let (para, link_node) = {
        let mut tx = store.tx();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.edit::<Layout>(p).width(Length::points(560.0));
        tx.edit::<Typography>(p).font_size(16.0).color(Rgba::BLACK);
        tx.edit::<TextContent>(p).text("");

        let mut hover_patch = RowPatch::new();
        hover_patch
            .set(Typography::COLOR, Rgba::rgb(220, 38, 38))
            .set(Typography::TEXT_DECORATION, TextDecoration::UNDERLINE);
        let rules = StateRules::new(vec![StateStyleRule::new(
            InteractionState::HOVER,
            hover_patch,
        )]);

        let mut children = Vec::with_capacity(10);
        let mut link_id = NodeId::NULL;
        for i in 0..10usize {
            let child = tx.create();
            if i == 5 {
                tx.edit::<Link>(child).href("/docs");
                tx.edit::<Interaction>(child)
                    .cursor(CursorKind::Pointer)
                    .state_rules(Some(rules.clone()));
                tx.edit::<Typography>(child).color(Rgba::rgb(37, 99, 235));
                tx.edit::<TextContent>(child).text("docs-link");
                link_id = child;
            } else {
                tx.edit::<TextContent>(child).text("word ");
            }
            children.push(child);
        }
        tx.set_children(p, &children);
        tx.commit_into(&mut changes);
        (p, link_id)
    };

    backend
        .commit(&store, &changes)
        .expect("commit 10-run paragraph");

    let link_bounds = backend
        .inline_node_bounds(&store, para, link_node)
        .expect("inline link must have non-empty visual bounds");
    let link_x = link_bounds.x + link_bounds.width * 0.5;
    let link_y = link_bounds.y + link_bounds.height * 0.5;
    let outside_x = 590.0f32;
    let outside_y = 190.0f32;

    // Warm up hit-test cache, hover chain, and in-place paragraph snapshot buffers.
    assert!(backend.pointer_move(&store, link_x, link_y));
    assert_eq!(backend.current_cursor(&store), CursorKind::Pointer);
    assert!(backend.pointer_move(&store, outside_x, outside_y));
    assert_eq!(backend.current_cursor(&store), CursorKind::Default);

    let stats_before = backend.scene().stats();
    let allocs = measure_allocs(|| {
        for _ in 0..100 {
            let enter_dirty = backend.pointer_move(&store, link_x, link_y);
            black_box(enter_dirty);
            let leave_dirty = backend.pointer_move(&store, outside_x, outside_y);
            black_box(leave_dirty);
        }
    });
    let stats_after = backend.scene().stats();

    assert_eq!(
        allocs, 0,
        "200x inline `:hover` enter/leave toggles must perform 0 heap allocations, got {allocs}"
    );
    assert_eq!(
        stats_after.layout_tree_syncs - stats_before.layout_tree_syncs,
        0,
        "inline `:hover` color/underline toggle must trigger 0 layout passes"
    );
    assert_eq!(
        stats_after.chunks_emitted - stats_before.chunks_emitted,
        200,
        "each hover enter/leave must repaint strictly 1 paragraph chunk"
    );
}
