use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_tables::tables::{Scroll, ScrollAxes};
use nativeview_view::{Node, ReactiveSurface, ScrollMemory, ScrollPosition, ScrollProps, Show};

fn find_scroll_node(surface: &ReactiveSurface) -> NodeId {
    let store = surface.store();
    let mut stack = vec![NodeId::ROOT];
    let mut found = None;
    while let Some(id) = stack.pop() {
        if id != NodeId::ROOT && store.has::<Scroll>(id) {
            found = Some(id);
            break;
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    found.expect("no Scroll node found")
}

fn dispatch_scroll(surface: &mut ReactiveSurface, sid: SurfaceId, node: NodeId, x: f32, y: f32) {
    tell(surface, sid, node, (x, y), false);
}

/// Tells where `node` is. If it `is_held`, it still waits for content.
fn tell(surface: &mut ReactiveSurface, sid: SurfaceId, node: NodeId, (x, y): (f32, f32), is_held: bool) {
    let mut batch = EventBatchBuf::new();
    let (timestamp, content_width, content_height) = (TimestampUs(1000), 2000.0, 4000.0);
    batch.push_scroll_held(ScrollEventInput { surface: sid, node, timestamp, x, y, content_width, content_height }, is_held);
    surface.dispatch_events(batch.as_validated());
}

#[test]
fn scroll_props_persists_and_restores_offset_by_default() {
    let sid1 = SurfaceId::from_raw_or_null(1);
    let mut surface = ReactiveSurface::new(sid1, || {
        Node::new().with(ScrollProps::new().axes(ScrollAxes::Both))
    });
    let _ = surface.reconcile(FrameId(1));

    let scroll_node = find_scroll_node(&surface);
    let sc0 = surface.store().try_row::<Scroll>(scroll_node).unwrap();
    assert_eq!(sc0.requested_scroll_seq(), 0);

    dispatch_scroll(&mut surface, sid1, scroll_node, 18.0, 320.0);

    let snap = surface.dump_persisted_state();

    let sid2 = SurfaceId::from_raw_or_null(2);
    let mut restored = ReactiveSurface::with_state_snapshot(sid2, &snap, || {
        Node::new().with(ScrollProps::new().axes(ScrollAxes::Both))
    })
    .expect("valid snapshot");
    let _ = restored.reconcile(FrameId(1));

    let rnode = find_scroll_node(&restored);
    let sc1 = restored.store().try_row::<Scroll>(rnode).unwrap();
    assert_eq!(sc1.requested_scroll_x(), Some(18.0));
    assert_eq!(sc1.requested_scroll_y(), Some(320.0));
    assert_eq!(sc1.requested_scroll_seq(), 1);
}

#[test]
fn scroll_props_restore_scroll_false_opts_out() {
    let sid1 = SurfaceId::from_raw_or_null(1);
    let mut surface = ReactiveSurface::new(sid1, || {
        Node::new().with(
            ScrollProps::new()
                .axes(ScrollAxes::Vertical)
                .restore_scroll(false),
        )
    });
    let _ = surface.reconcile(FrameId(1));

    let scroll_node = find_scroll_node(&surface);
    dispatch_scroll(&mut surface, sid1, scroll_node, 0.0, 500.0);

    let snap = surface.dump_persisted_state();

    let sid2 = SurfaceId::from_raw_or_null(2);
    let mut restored = ReactiveSurface::with_state_snapshot(sid2, &snap, || {
        Node::new().with(
            ScrollProps::new()
                .axes(ScrollAxes::Vertical)
                .restore_scroll(false),
        )
    })
    .expect("valid snapshot");
    let _ = restored.reconcile(FrameId(1));

    let rnode = find_scroll_node(&restored);
    let sc1 = restored.store().try_row::<Scroll>(rnode).unwrap();
    assert_eq!(sc1.requested_scroll_seq(), 0);
}

#[test]
fn scroll_memory_waits_for_containers_and_never_loses_what_was_not_claimed() {
    let memory = ScrollMemory::new();
    let waiting = [
        ScrollPosition { container: 1, x: 0.0, y: 10.0 },
        ScrollPosition { container: 2, x: 5.0, y: 0.0 },
    ];
    memory.restore(&waiting);
    assert_eq!(memory.capture(), waiting, "left before anything mounted");
    memory.restore(&waiting[..1]);
    assert_eq!(memory.capture(), waiting[..1], "a new request replaces the old one");

    let m = memory.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        nativeview_reactive::provide_context(m.clone());
        Node::new().with(ScrollProps::new()).child(Node::new().with(ScrollProps::new().restore_scroll(false)))
    });
    let _ = surface.reconcile(FrameId(1));
    assert_eq!(memory.capture().len(), 2, "one live container, one still waited for");
    drop(surface);
    assert_eq!(memory.capture(), waiting[..1], "gone containers are forgotten");
}

#[test]
fn a_container_that_goes_before_it_is_back_leaves_its_place_to_the_next() {
    let memory = ScrollMemory::new();
    let context = memory.clone();
    let made = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&made);
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        nativeview_reactive::provide_context(context.clone());
        let is_there = LocalSignal::new(true);
        slot.borrow_mut().replace(is_there);
        Show::new(move || is_there.get(), || Node::new().with(ScrollProps::new()))
    });
    let mut frame = 1;
    let _ = surface.reconcile(FrameId(frame));
    let is_there: LocalSignal<bool> = made.borrow().expect("a view");
    let mut show = |shown: bool| {
        surface.in_root_scope(|| is_there.set(shown));
        frame += 1;
        let _ = surface.reconcile(FrameId(frame));
    };
    let container = memory.capture()[0].container;
    show(false);
    assert_eq!(memory.capture(), [], "nobody waits for a start");

    let wanted = [ScrollPosition { container, x: 0.0, y: 40.0 }];
    memory.restore(&wanted);
    for shown in [true, false, true, false] {
        show(shown);
        assert_eq!(memory.capture(), wanted, "{shown}");
    }
    // An entry of the history that people have not been to yet starts at the start.
    show(true);
    memory.restore(&[]);
    show(false);
    assert_eq!(memory.capture(), []);
}

/// The content of a page loads. Until it is there, the page is as far as it can go, and not where people left it.
#[test]
fn a_page_that_waits_for_its_content_is_not_where_people_were() {
    let (sid, memory) = (SurfaceId::new(1, 0), ScrollMemory::new());
    let context = memory.clone();
    let mut surface = ReactiveSurface::new(sid, move || {
        nativeview_reactive::provide_context(context);
        Node::new().with(ScrollProps::new().axes(ScrollAxes::Vertical))
    });
    let _ = surface.reconcile(FrameId(1));
    let (node, container) = (find_scroll_node(&surface), memory.capture()[0].container);
    let left = [ScrollPosition { container, x: 0.0, y: 800.0 }];
    surface.in_root_scope(|| memory.restore(&left));
    let _ = surface.reconcile(FrameId(2));
    for y in [0.0, 60.0, 0.0] {
        tell(&mut surface, sid, node, (0.0, y), true);
        assert_eq!(memory.capture(), left, "{y}");
    }
    // Also the state that the page is built again with.
    let snap = surface.dump_persisted_state();
    let mut again = ReactiveSurface::with_state_snapshot(sid, &snap, || Node::new().with(ScrollProps::new().axes(ScrollAxes::Vertical)))
        .expect("valid snapshot");
    let _ = again.reconcile(FrameId(1));
    assert_eq!(again.store().try_row::<Scroll>(find_scroll_node(&again)).unwrap().requested_scroll_y(), Some(800.0));

    tell(&mut surface, sid, node, (0.0, 30.0), false);
    assert_eq!(memory.capture(), [ScrollPosition { container, x: 0.0, y: 30.0 }], "people scrolled it");
}

/// A page waits for its content, and people go on to an entry of the history that they have not been to.
#[test]
fn a_page_stops_waiting_for_a_place_of_another_entry() {
    let (sid, memory) = (SurfaceId::new(1, 0), ScrollMemory::new());
    let context = memory.clone();
    let mut surface = ReactiveSurface::new(sid, move || {
        nativeview_reactive::provide_context(context);
        Node::new().with(ScrollProps::new().axes(ScrollAxes::Vertical))
    });
    let _ = surface.reconcile(FrameId(1));
    let (node, container) = (find_scroll_node(&surface), memory.capture()[0].container);
    let held = |surface: &ReactiveSurface| {
        let row = surface.store().try_row::<Scroll>(node).unwrap();
        (row.requested_scroll_seq(), row.requested_scroll_held_seq())
    };
    surface.in_root_scope(|| memory.restore(&[]));
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(held(&surface), (0, 0), "it did not wait");
    surface.in_root_scope(|| memory.restore(&[ScrollPosition { container, x: 0.0, y: 800.0 }]));
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(held(&surface), (1, 1));
    tell(&mut surface, sid, node, (0.0, 120.0), true);
    surface.in_root_scope(|| memory.restore(&[]));
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(held(&surface), (1, 0), "and it does not go anywhere either");
    // This entry is where the page has got to, also if it is built again, and not where the other one was.
    let here = [ScrollPosition { container, x: 0.0, y: 120.0 }];
    assert_eq!(memory.capture(), here);
    let snap = surface.dump_persisted_state();
    let mut again = ReactiveSurface::with_state_snapshot(sid, &snap, || Node::new().with(ScrollProps::new().axes(ScrollAxes::Vertical)))
        .expect("valid snapshot");
    let _ = again.reconcile(FrameId(1));
    assert_eq!(again.store().try_row::<Scroll>(find_scroll_node(&again)).unwrap().requested_scroll_y(), Some(120.0));
    // And back again: the page goes on to where the other one was.
    surface.in_root_scope(|| memory.restore(&[ScrollPosition { container, x: 0.0, y: 800.0 }]));
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(held(&surface), (2, 2));
    tell(&mut surface, sid, node, (0.0, 800.0), false);
    surface.in_root_scope(|| memory.restore(&here));
    let _ = surface.reconcile(FrameId(6));
    assert_eq!(held(&surface), (3, 3));
}

/// From right to left, a container starts at 0 and goes down from there.
#[test]
fn a_container_from_right_to_left_is_where_people_left_it() {
    let sid = SurfaceId::new(1, 0);
    let page = || Node::new().with(ScrollProps::new().axes(ScrollAxes::Horizontal));
    let mut surface = ReactiveSurface::new(sid, page);
    let _ = surface.reconcile(FrameId(1));
    let node = find_scroll_node(&surface);
    dispatch_scroll(&mut surface, sid, node, -400.0, 0.0);
    let snap = surface.dump_persisted_state();
    let mut again = ReactiveSurface::with_state_snapshot(sid, &snap, page).expect("valid snapshot");
    let _ = again.reconcile(FrameId(1));
    let row = again.store().try_row::<Scroll>(find_scroll_node(&again)).unwrap();
    assert_eq!((row.requested_scroll_x(), row.requested_scroll_seq()), (Some(-400.0), 1));
}
