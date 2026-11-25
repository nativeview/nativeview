//! Research helper (docs/research/wasm-size/architecture.md): live heap bytes after building each
//! app and rendering frame 0, i.e. what a Wizer snapshot would bake into the data segment.
//! Native pointers are 8 B (wasm32: 4 B), so this is an upper bound.
#![cfg(all(not(target_arch = "wasm32"), feature = "counter", feature = "studio"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

use nve_engine::NveApp;

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn frame0_live_heap() {
    let base = LIVE.load(Ordering::Relaxed);
    let mut counter = nve_example_counter::create_surface(1);
    let (_, _, cb) = counter.render_frame(1);
    let counter_heap = LIVE.load(Ordering::Relaxed) - base;
    drop(cb);
    let base = LIVE.load(Ordering::Relaxed);
    let mut studio = nve_studio_workspace::StudioWorkspaceModule::create(1);
    let n = studio.render(1).len();
    let studio_heap = LIVE.load(Ordering::Relaxed) - base;
    println!("live heap after frame0: counter {counter_heap} B, studio {studio_heap} B (cb {n} B)");
    assert!(counter_heap > 0 && studio_heap > counter_heap);
}
