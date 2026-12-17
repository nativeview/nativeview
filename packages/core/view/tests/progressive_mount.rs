//! Integration tests for `ProgressiveMount`, `Deferred`, `MountBudget`, and `ProgressiveHandle`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_reactive::{current_scope_id, set_scope_activity, ScopeActivity, ScopeId, Signal};
use nativeview_tables::tables::{register_core_tables, TextContent};
use nativeview_view::{
    Deferred, MountBudget, Node, ProgressiveHandle, ProgressiveMount, ReactiveSurface, Show, Text,
};

fn collect_texts(surface: &ReactiveSurface) -> Vec<String> {
    let mut out = Vec::new();
    for id in surface.store().live_nodes() {
        if let Some(t) = surface.store().try_row::<TextContent>(id) {
            out.push(t.text().to_owned());
        }
    }
    out
}

#[test]
fn progressive_mount_spreads_items_across_frames_and_removes_spacer() {
    register_core_tables();
    let handle = ProgressiveHandle::new();
    let h_mount = handle.clone();
    let budget = MountBudget {
        initial_count: 4,
        max_items_per_frame: 3,
        frame_budget_us: 1_000_000,
        eager: false,
    };

    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        Node::new().child(
            ProgressiveMount::new(0usize..10, |n, idx| {
                assert_eq!(n, idx);
                Text(format!("item-{n}"))
            })
            .budget(budget)
            .estimated_item_height(40.0)
            .handle(h_mount),
        )
    });

    // Frame 1: only initial 4 items mounted + 1 tail spacer; demand is NextFrame.
    surface.reconcile(FrameId(1));
    assert_eq!(handle.progress(), (4, 10));
    assert!(!handle.is_complete());
    assert_eq!(collect_texts(&surface).len(), 4);
    assert_eq!(surface.tick_demand(16), TickDemand::NextFrame);
    let nodes_with_spacer = surface.store().live_nodes().count();

    // Frame 2: +3 -> 7 items.
    assert!(surface.tick(16));
    surface.reconcile(FrameId(2));
    assert_eq!(handle.progress(), (7, 10));
    assert_eq!(collect_texts(&surface).len(), 7);
    assert_eq!(surface.tick_demand(32), TickDemand::NextFrame);

    // Frame 3: +3 -> 10 items (complete), spacer removed, demand drops to Idle.
    assert!(surface.tick(32));
    surface.reconcile(FrameId(3));
    assert_eq!(handle.progress(), (10, 10));
    assert!(handle.is_complete());
    assert_eq!(collect_texts(&surface).len(), 10);
    assert_eq!(surface.tick_demand(48), TickDemand::Idle);
    // 6 more items added, 1 spacer removed -> net +5 nodes vs Frame 1.
    assert_eq!(surface.store().live_nodes().count(), nodes_with_spacer + 5);
}

#[test]
fn ensure_index_and_ensure_mounted_jump_synchronously() {
    register_core_tables();
    let handle = ProgressiveHandle::new();
    let h_mount = handle.clone();
    let budget = MountBudget {
        initial_count: 2,
        max_items_per_frame: 2,
        frame_budget_us: 1_000_000,
        eager: false,
    };

    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
        Node::new().child(
            ProgressiveMount::new(0usize..20, |n, _| Text(format!("row-{n}")))
                .budget(budget)
                .ensure_index(Some(7))
                .handle(h_mount),
        )
    });

    // Frame 1 mounts through index 7 (8 items) synchronously.
    surface.reconcile(FrameId(1));
    assert_eq!(handle.progress(), (8, 20));
    assert!(collect_texts(&surface).contains(&String::from("row-7")));

    // Imperative anchor jump to index 15 mounts through 15 on the next reconcile without ticking.
    {
        let _enter = surface.runtime().enter();
        handle.ensure_mounted(15);
    }
    surface.reconcile(FrameId(2));
    assert_eq!(handle.progress(), (16, 20));
    assert!(collect_texts(&surface).contains(&String::from("row-15")));

    // `flush_all` finishes the remaining items in one reconcile.
    {
        let _enter = surface.runtime().enter();
        handle.flush_all();
    }
    surface.reconcile(FrameId(3));
    assert_eq!(handle.progress(), (20, 20));
    assert!(handle.is_complete());
    assert_eq!(surface.tick_demand(16), TickDemand::Idle);
}

#[test]
fn ensure_mounted_before_mount_raises_the_first_frame_floor() {
    register_core_tables();
    let handle = ProgressiveHandle::new();
    // Unmounted: nothing is complete, and a jump is not clamped by an unknown total.
    assert!(!handle.is_complete());
    assert_eq!(handle.progress(), (0, 0));
    handle.ensure_mounted(11);
    let h_mount = handle.clone();
    let budget = MountBudget {
        initial_count: 2,
        max_items_per_frame: 2,
        frame_budget_us: 1_000_000,
        eager: false,
    };
    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(5), move || {
        Node::new().child(
            ProgressiveMount::new(0usize..20, |n, _| Text(format!("row-{n}")))
                .budget(budget)
                .handle(h_mount),
        )
    });
    surface.reconcile(FrameId(1));
    assert_eq!(handle.progress(), (12, 20));
    assert!(collect_texts(&surface).contains(&String::from("row-11")));

    // Once mounted, an out-of-range jump clamps to the item count.
    {
        let _enter = surface.runtime().enter();
        handle.ensure_mounted(usize::MAX - 1);
    }
    surface.reconcile(FrameId(2));
    assert_eq!(handle.progress(), (20, 20));
    assert!(handle.is_complete());
}

#[test]
fn empty_progressive_mount_is_complete_once_mounted() {
    register_core_tables();
    let handle = ProgressiveHandle::new();
    let h_mount = handle.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(6), move || {
        Node::new().child(
            ProgressiveMount::new(Vec::<usize>::new(), |n, _| Text(format!("row-{n}")))
                .handle(h_mount),
        )
    });
    assert!(!handle.is_complete());
    surface.reconcile(FrameId(1));
    assert!(handle.is_complete());
    assert_eq!(handle.progress(), (0, 0));
}

#[test]
fn suspended_or_disposed_scope_stops_ticking_and_resumes_on_reactivate() {
    register_core_tables();
    let scope_slot: Rc<Cell<Option<ScopeId>>> = Rc::new(Cell::new(None));
    let scope_capture = Rc::clone(&scope_slot);
    let show_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let show_capture = Rc::clone(&show_slot);
    let handle = ProgressiveHandle::new();
    let h_mount = handle.clone();

    let budget = MountBudget {
        initial_count: 2,
        max_items_per_frame: 2,
        frame_budget_us: 1_000_000,
        eager: false,
    };

    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(3), move || {
        let visible = Signal::new(true);
        show_capture.set(Some(visible));
        Node::new().child(Show::new(visible, move || {
            scope_capture.set(Some(current_scope_id()));
            ProgressiveMount::new(0usize..10, |n, _| Text(format!("s-{n}")))
                .budget(budget)
                .handle(h_mount.clone())
        }))
    });

    surface.reconcile(FrameId(1));
    assert_eq!(handle.progress(), (2, 10));
    assert_eq!(surface.tick_demand(16), TickDemand::NextFrame);

    let scope = scope_slot.get().unwrap();
    // Suspend scope: demand drops to Idle and ticks do nothing.
    {
        let _enter = surface.runtime().enter();
        set_scope_activity(scope, ScopeActivity::Suspended);
    }
    assert_eq!(surface.tick_demand(32), TickDemand::Idle);
    assert!(!surface.tick(32));
    surface.reconcile(FrameId(2));
    assert_eq!(handle.progress(), (2, 10));

    // Reactivate scope: demand returns to NextFrame and ticking advances again.
    {
        let _enter = surface.runtime().enter();
        set_scope_activity(scope, ScopeActivity::Active);
    }
    assert_eq!(surface.tick_demand(48), TickDemand::NextFrame);
    assert!(surface.tick(48));
    surface.reconcile(FrameId(3));
    assert_eq!(handle.progress(), (4, 10));

    // Disposing the Show branch cleans up the job and drops demand to Idle.
    {
        let _enter = surface.runtime().enter();
        show_slot.get().unwrap().set(false);
    }
    surface.reconcile(FrameId(4));
    assert_eq!(surface.tick_demand(64), TickDemand::Idle);
}

#[test]
fn deferred_swaps_fallback_on_next_frame_and_render_to_store_is_eager() {
    register_core_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(4), || {
        Node::new().child(Deferred::new(|| Text("heavy-ready")).fallback(|| Text("skeleton")))
    });

    surface.reconcile(FrameId(1));
    assert_eq!(collect_texts(&surface), vec!["skeleton"]);
    assert_eq!(surface.tick_demand(16), TickDemand::NextFrame);

    assert!(surface.tick(16));
    surface.reconcile(FrameId(2));
    assert_eq!(collect_texts(&surface), vec!["heavy-ready"]);
    assert_eq!(surface.tick_demand(32), TickDemand::Idle);

    // `render_to_store` installs `MountBudget::EAGER` so both ProgressiveMount & Deferred emit 100%.
    let store = ReactiveSurface::render_to_store(|| {
        Node::new()
            .child(ProgressiveMount::new(0usize..25, |n, _| {
                Text(format!("eager-{n}"))
            }))
            .child(Deferred::new(|| Text("deferred-eager")).fallback(|| Text("never")))
    });
    let mut texts = Vec::new();
    for id in store.live_nodes() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            texts.push(t.text().to_owned());
        }
    }
    assert!(texts.contains(&String::from("eager-0")));
    assert!(texts.contains(&String::from("eager-24")));
    assert!(texts.contains(&String::from("deferred-eager")));
    assert!(!texts.contains(&String::from("never")));
}
