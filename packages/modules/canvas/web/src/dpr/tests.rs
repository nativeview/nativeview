//! Re-entrancy and deferred-reap regression tests for `DprWatcherCore` (`ReentrantSlotSlab`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_store::NodeId;

use super::{DprWatcherCore, WatcherTransition};

struct ClosureToken(Arc<AtomicUsize>);
impl Drop for ClosureToken {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn reentrant_unmount_and_remount_during_active_dpr_callback_defers_active_closure_drop() {
    let mut core: DprWatcherCore<(), &'static str, ClosureToken> = DprWatcherCore::new();
    let n1 = NodeId::new(2, 0);
    let n2 = NodeId::new(3, 0);
    let n3 = NodeId::new(4, 0);

    let gen1_drops = Arc::new(AtomicUsize::new(0));
    let gen2_drops = Arc::new(AtomicUsize::new(0));
    let sibling_drops = Arc::new(AtomicUsize::new(0));

    // Mount canvas on system 1 -> arms closure gen 1.
    assert_eq!(core.upsert(1, |_| {}, n1, "a"), WatcherTransition::Arm);
    let (unwatch, evicted) = core.commit_armed_closure(1, ClosureToken(Arc::clone(&gen1_drops)));
    assert!(!unwatch);
    drop(evicted);
    assert_eq!(core.slab_len(), 1);

    // Enter active DPR callback frame on system 1 (gen 1 is executing on call stack).
    core.enter(1);

    // Re-entrant callback unmounts last canvas on system 1 -> disarms JS, defers gen 1 drop.
    let (disarmed, evicted) = core.untrack(1, n1);
    assert!(disarmed);
    assert!(!core.is_armed(1));
    drop(evicted);
    assert_eq!(
        gen1_drops.load(Ordering::SeqCst),
        0,
        "active gen 1 closure MUST NOT drop while executing on the call stack"
    );

    // Re-entrant callback synchronously mounts a new canvas on system 1 (`track_canvas` runs
    // `reap_deferred()` + `upsert` + `commit_armed_closure` with gen 2).
    drop(core.reap_deferred());
    assert_eq!(
        gen1_drops.load(Ordering::SeqCst),
        0,
        "synchronous reap_deferred() during track_canvas MUST NOT drop active gen 1"
    );
    assert_eq!(core.upsert(1, |_| {}, n2, "b"), WatcherTransition::Arm);
    let (unwatch, evicted) = core.commit_armed_closure(1, ClosureToken(Arc::clone(&gen2_drops)));
    assert!(!unwatch);
    drop(evicted);
    assert_eq!(gen1_drops.load(Ordering::SeqCst), 0);
    assert_eq!(gen2_drops.load(Ordering::SeqCst), 0);

    // Re-entrant callback ALSO mounts a canvas on sibling system 2 (`reap_deferred()` runs again).
    drop(core.reap_deferred());
    assert_eq!(core.upsert(2, |_| {}, n3, "c"), WatcherTransition::Arm);
    let (unwatch, evicted) =
        core.commit_armed_closure(2, ClosureToken(Arc::clone(&sibling_drops)));
    assert!(!unwatch);
    drop(evicted);
    assert_eq!(
        gen1_drops.load(Ordering::SeqCst),
        0,
        "sibling mount MUST NOT reap system 1's active gen 1 closure"
    );
    assert_eq!(core.slab_len(), 3);

    // Unwind system 1's active DPR callback (`ActiveGuard::drop` -> `leave(1)`).
    assert!(
        core.leave(1),
        "leave() must report needs_reap=true once active stack empties with retired gen 1"
    );
    // Microtask reap drops ONLY retired gen 1, leaving live gen 2 and sibling alive.
    drop(core.reap_deferred());
    assert_eq!(gen1_drops.load(Ordering::SeqCst), 1);
    assert_eq!(gen2_drops.load(Ordering::SeqCst), 0);
    assert_eq!(sibling_drops.load(Ordering::SeqCst), 0);
    assert_eq!(core.slab_len(), 2);

    // Subsequent inactive untrack / dispose drops live closures immediately.
    let (disarmed, evicted) = core.untrack(1, n2);
    assert!(disarmed);
    drop(evicted);
    assert_eq!(gen2_drops.load(Ordering::SeqCst), 1);

    drop(core.dispose_system(2));
    assert_eq!(sibling_drops.load(Ordering::SeqCst), 1);
    assert_eq!(core.slab_len(), 0);
}

#[test]
fn reentrant_clear_and_dispose_during_active_dpr_callback_defer_drop_until_unwind() {
    let mut core: DprWatcherCore<(), &'static str, ClosureToken> = DprWatcherCore::new();
    let n1 = NodeId::new(10, 0);
    let clear_drops = Arc::new(AtomicUsize::new(0));
    let dispose_drops = Arc::new(AtomicUsize::new(0));

    // Re-entrant clear_system during active DPR callback.
    assert_eq!(core.upsert(8, |_| {}, n1, "x"), WatcherTransition::Arm);
    let (_, evicted) = core.commit_armed_closure(8, ClosureToken(Arc::clone(&clear_drops)));
    drop(evicted);
    core.enter(8);
    let (disarmed, evicted) = core.clear_system(8);
    assert!(disarmed);
    assert!(!core.is_armed(8));
    drop(evicted);
    assert_eq!(clear_drops.load(Ordering::SeqCst), 0);
    assert!(core.leave(8));
    drop(core.reap_deferred());
    assert_eq!(clear_drops.load(Ordering::SeqCst), 1);

    // Re-entrant dispose_system during active DPR callback.
    assert_eq!(core.upsert(9, |_| {}, n1, "y"), WatcherTransition::Arm);
    let (_, evicted) = core.commit_armed_closure(9, ClosureToken(Arc::clone(&dispose_drops)));
    drop(evicted);
    core.enter(9);
    drop(core.dispose_system(9));
    assert_eq!(dispose_drops.load(Ordering::SeqCst), 0);
    assert!(core.leave(9));
    drop(core.reap_deferred());
    assert_eq!(dispose_drops.load(Ordering::SeqCst), 1);
    assert_eq!(core.slab_len(), 0);
}

#[test]
fn responsive_resize_helpers_prefer_live_css_box_and_coalesce_subpixel_jitter() {
    use super::needs_resize_repaint;
    use crate::painter::{
        auto_axis_needs_css_lock, compute_canvas_backing_size, resolve_canvas_logical_size,
        should_skip_hidden_resize_repaint,
    };

    // Live CSS container constraint wins over explicit layout points.
    assert_eq!(resolve_canvas_logical_size(240.0, 120.0, Some(400.0), Some(200.0)), (240.0, 120.0));
    // Unlaid-out / display:none (0x0) falls back to explicit layout points, then 300x150.
    assert_eq!(resolve_canvas_logical_size(0.0, 0.0, Some(400.0), Some(200.0)), (400.0, 200.0));
    assert_eq!(resolve_canvas_logical_size(0.0, 0.0, None, None), (300.0, 150.0));
    assert_eq!(resolve_canvas_logical_size(f64::NAN, -10.0, Some(180.0), None), (180.0, 150.0));

    // Hidden 0x0 canvases are skipped on ResizeObserver ticks (!force_all), never reallocating
    // fallback 300x150 buffers during sibling resizes; DPR transitions (force_all) or visible
    // canvases still proceed.
    assert!(should_skip_hidden_resize_repaint(false, 0.0, 0.0));
    assert!(should_skip_hidden_resize_repaint(false, 200.0, 0.0));
    assert!(should_skip_hidden_resize_repaint(false, 0.0, 100.0));
    assert!(should_skip_hidden_resize_repaint(false, f64::NAN, 100.0));
    assert!(!should_skip_hidden_resize_repaint(false, 240.0, 120.0));
    assert!(!should_skip_hidden_resize_repaint(true, 0.0, 0.0));

    // DPR > 1 auto-size stability: raising backing store from 300 -> 600 on an unconstrained
    // CSS-auto axis expands clientWidth to 600 and triggers the CSS lock; CSS-constrained axes
    // (clientWidth stays 300) and DPR == 1 (backing == 300) are never locked.
    assert!(auto_axis_needs_css_lock(300.0, 600.0, 600));
    assert!(!auto_axis_needs_css_lock(300.0, 300.0, 600));
    assert!(!auto_axis_needs_css_lock(300.0, 300.0, 300));
    assert!(!auto_axis_needs_css_lock(240.0, 240.0, 480));
    assert!(!auto_axis_needs_css_lock(300.0, f64::NAN, 600));

    // DPR backing store scaling clamps cleanly to [1, 8192].
    assert_eq!(compute_canvas_backing_size(240.0, 120.0, 2.0), (480, 240));
    assert_eq!(compute_canvas_backing_size(5000.0, 5000.0, 2.0), (8192, 8192));

    // Container resize triggers repaint even when DPR is unchanged; tiny jitter is ignored.
    assert!(needs_resize_repaint(None, (240.0, 120.0, 2.0)));
    assert!(!needs_resize_repaint(Some((240.0, 120.0, 2.0)), (240.1, 120.2, 2.0)));
    assert!(needs_resize_repaint(Some((240.0, 120.0, 2.0)), (320.0, 120.0, 2.0)));
    assert!(needs_resize_repaint(Some((240.0, 120.0, 2.0)), (240.0, 120.0, 1.5)));

    // Replacing a node's element returns the previous entry for unobserve; untracking returns removed.
    let mut core: DprWatcherCore<(), &'static str, ClosureToken> = DprWatcherCore::new();
    let n1 = NodeId::new(20, 0);
    assert_eq!(core.upsert_entry(3, |_| {}, n1, "el-v1"), (WatcherTransition::Arm, None));
    assert_eq!(core.upsert_entry(3, |_| {}, n1, "el-v2"), (WatcherTransition::None, Some("el-v1")));
    let (disarmed, _, removed) = core.untrack_entry(3, n1);
    assert!(disarmed);
    assert_eq!(removed, Some("el-v2"));
}
