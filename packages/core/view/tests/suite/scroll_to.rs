//! `scroll_to`: an app scrolls a container itself. Hosts do not tell of that, so what remembers a place has to follow.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_reactive::{LocalSignal, ReadSignal, ScopeActivity, ScopeId, Signal, current_scope_id, provide_context, set_scope_activity};
use nativeview_store::NodeId;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Scroll, ScrollAxes};
use nativeview_view::prelude::*;
use nativeview_view::{ScrollMemory, ScrollPosition, ScrollProps, scroll_to, table_effect, use_scroll_around};

type Offset = (Option<f32>, Option<f32>);

/// A container that an app scrolls, with a node in it that wants to know how far that is.
struct Page {
    surface: ReactiveSurface,
    memory: ScrollMemory,
    node: NodeId,
    asked: LocalSignal<(Offset, u32)>,
    around: ReadSignal<Option<(f32, f32)>>,
    scope: ScopeId,
    heard: Rc<Cell<u32>>,
    frame: u64,
}

impl Page {
    fn new() -> Self {
        Self::from(None)
    }

    /// `state` is what an earlier page has left.
    fn from(state: Option<&[u8]>) -> Self {
        let (memory, made, heard) = (ScrollMemory::new(), Rc::new(RefCell::new(None)), Rc::new(Cell::new(0)));
        let (context, slot, count) = (memory.clone(), Rc::clone(&made), Rc::clone(&heard));
        let view = move || {
            provide_context(context);
            let asked = LocalSignal::new(((None, None), 0));
            let node = use_node_ref();
            let around = use_scroll_around(move || node.get());
            slot.replace(Some((asked, around, current_scope_id())));
            let count = Rc::clone(&count);
            Node::new()
                .test_id("page")
                .with(ScrollProps::new().axes(ScrollAxes::Both))
                .with(table_effect(move || asked.get(), |tx, node, &((x, y), times): &(Offset, u32)| {
                    if times != 0 {
                        scroll_to(tx, node, x, y);
                    }
                }))
                .on_scroll(move |_| count.set(count.get() + 1))
                .child(Node::new().node_ref(node))
        };
        let mut surface = match state {
            Some(state) => ReactiveSurface::with_state_snapshot(SurfaceId::ROOT, state, view).expect("the state"),
            None => ReactiveSurface::new(SurfaceId::ROOT, view),
        };
        let _ = surface.reconcile(FrameId(1));
        let node = surface.store().find_by_test_id("page").expect("a page");
        let (asked, around, scope) = made.take().expect("a page");
        Self { surface, memory, node, asked, around, scope, heard, frame: 1 }
    }

    fn act(&mut self, act: impl FnOnce()) {
        self.surface.runtime().run(act);
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
    }

    /// The app scrolls it.
    fn ask(&mut self, x: Option<f32>, y: Option<f32>) {
        let asked = self.asked;
        self.act(|| asked.with_mut(|(offset, times)| (*offset, *times) = ((x, y), *times + 1)));
    }

    /// People scroll it. If that `is_held`, it still waits for content.
    fn tell(&mut self, x: f32, y: f32, is_held: bool) {
        let mut batch = EventBatchBuf::new();
        let (surface, node, timestamp) = (SurfaceId::ROOT, self.node, TimestampUs(1_000));
        let input = ScrollEventInput { surface, node, timestamp, x, y, content_width: 2_000.0, content_height: 4_000.0 };
        batch.push_scroll_held(input, is_held);
        self.surface.dispatch_events(batch.as_validated());
        self.act(|| {});
    }

    /// What the page asks of the host: the offset, how often it asked, and whether it waits for content.
    fn row(&self) -> (Offset, u32, bool) {
        let row = self.surface.store().try_row::<Scroll>(self.node).expect("it scrolls");
        let times = row.requested_scroll_seq();
        ((row.requested_scroll_x(), row.requested_scroll_y()), times, times != 0 && row.requested_scroll_held_seq() == times)
    }

    fn around(&self) -> Option<(f32, f32)> {
        self.surface.runtime().run(|| self.around.peek())
    }

    /// Where the memory thinks that it is.
    fn place(&self) -> (f32, f32) {
        let [ScrollPosition { x, y, .. }] = self.memory.capture()[..] else { unreachable!("there is one container") };
        (x, y)
    }

    /// The same page, built again with the state of this one.
    fn again(&self) -> Self {
        Self::from(Some(&self.surface.dump_persisted_state()))
    }
}

/// Every one that knows where a container is follows, and nobody hears of a scroll that nobody made.
#[test]
fn what_remembers_a_place_follows_the_app() {
    let mut page = Page::new();
    page.tell(0.0, 500.0, false);
    assert_eq!((page.place(), page.around(), page.heard.get()), ((0.0, 500.0), Some((0.0, 500.0)), 1));
    page.ask(None, Some(0.0));
    assert_eq!((page.place(), page.around(), page.heard.get()), ((0.0, 0.0), Some((0.0, 0.0)), 1));
    assert_eq!(page.row(), ((None, Some(0.0)), 1, false));
    assert!(!page.surface.has_dirty_work(), "and nothing is left to do");
}

/// People scroll a list, tap its tab again, which takes it to its start, and go to another tab and back.
#[test]
fn a_page_that_comes_back_is_where_the_app_scrolled_it() {
    for y in [0.0, 90.0] {
        let mut page = Page::new();
        page.tell(0.0, 500.0, false);
        page.ask(None, Some(y));
        let scope = page.scope;
        page.act(|| set_scope_activity(scope, ScopeActivity::Suspended));
        page.act(|| set_scope_activity(scope, ScopeActivity::Active));
        let (offset, times, is_held) = page.row();
        if y == 0.0 {
            assert_eq!((offset.1, times), (Some(0.0), 1), "it is at its start, where a view that is shown begins");
        } else {
            assert_eq!((offset, times, is_held), ((Some(0.0), Some(y)), 2, true));
        }
    }
}

#[test]
fn a_page_that_is_built_again_is_where_the_app_scrolled_it() {
    let mut page = Page::new();
    page.tell(18.0, 500.0, false);
    page.ask(None, Some(90.0));
    assert_eq!(page.again().row(), ((Some(18.0), Some(90.0)), 1, true));
    page.ask(None, Some(0.0));
    page.ask(Some(0.0), None);
    assert_eq!(page.again().row(), ((None, None), 0, false), "it begins there anyway");
}

/// The first request of a page that came back has another number than the one that brought it there.
#[test]
fn every_request_counts() {
    let mut page = Page::new();
    page.tell(18.0, 500.0, false);
    let mut page = page.again();
    assert_eq!(page.row(), ((Some(18.0), Some(500.0)), 1, true));
    page.ask(None, Some(40.0));
    assert_eq!(page.row(), ((None, Some(40.0)), 2, false), "and it goes down only");
    assert_eq!(page.place(), (18.0, 40.0));
    page.ask(None, Some(40.0));
    assert_eq!(page.row().1, 3, "people can have scrolled it meanwhile");
}

/// It waits for the content of the place that it goes back to. Then the app asks for another place.
#[test]
fn a_request_takes_the_place_of_what_a_page_waits_for() {
    let mut page = Page::new();
    page.tell(0.0, 800.0, false);
    let mut page = page.again();
    page.tell(0.0, 60.0, true);
    assert_eq!((page.place(), page.around()), ((0.0, 800.0), Some((0.0, 60.0))), "it is on its way");
    page.ask(None, Some(20.0));
    assert_eq!((page.place(), page.around(), page.row().2), ((0.0, 20.0), Some((0.0, 20.0)), false));
    // The history brings it to a place, which is no request of the app.
    let container = page.memory.capture()[0].container;
    let memory = page.memory.clone();
    page.act(move || memory.restore(&[ScrollPosition { container, x: 0.0, y: 700.0 }]));
    assert_eq!((page.place(), page.around(), page.row().2), ((0.0, 700.0), Some((0.0, 20.0)), true));
    page.tell(0.0, 700.0, false);
    assert_eq!((page.place(), page.around()), ((0.0, 700.0), Some((0.0, 700.0))));
}

/// What is no place changes nothing, and nothing lies before the start.
#[test]
fn only_a_place_is_remembered() {
    let mut page = Page::new();
    page.tell(30.0, 500.0, false);
    for (x, y) in [(None, None), (Some(f32::NAN), None), (None, Some(f32::INFINITY)), (Some(f32::NEG_INFINITY), Some(f32::NAN))] {
        page.ask(x, y);
        assert_eq!((page.place(), page.around()), ((30.0, 500.0), Some((30.0, 500.0))), "{x:?} {y:?}");
    }
    page.ask(None, Some(-40.0));
    assert_eq!(page.place(), (30.0, 0.0));
    page.ask(Some(-250.0), None);
    assert_eq!(page.place(), (-250.0, 0.0), "from right to left, a container goes down from 0");
}

/// Other parts of the row change as well. That is no request.
#[test]
fn a_change_of_something_else_moves_nothing() {
    let is_across = Rc::new(Cell::new(None));
    let (slot, memory) = (Rc::clone(&is_across), ScrollMemory::new());
    let context = memory.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(context);
        let is_across = Signal::new(false);
        slot.set(Some(is_across));
        let axes = move || if is_across.get() { ScrollAxes::Both } else { ScrollAxes::Vertical };
        Node::new()
            .test_id("page")
            .with(ScrollProps::new().axes(axes))
            .with(table_effect(|| (), |tx, node, &()| scroll_to(tx, node, None, Some(90.0))))
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().find_by_test_id("page").expect("a page");
    let mut batch = EventBatchBuf::new();
    let (id, timestamp) = (SurfaceId::ROOT, TimestampUs(1_000));
    batch.push_scroll(ScrollEventInput { surface: id, node, timestamp, x: 0.0, y: 300.0, content_width: 0.0, content_height: 0.0 });
    surface.dispatch_events(batch.as_validated());
    surface.in_root_scope(|| is_across.get().expect("a page").set(true));
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(memory.capture()[0].y, 300.0);
}
