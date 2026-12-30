//! `use_scroll_around`: how far everything around a node is scrolled, while somebody wants to know.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, ScrollEvent, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_reactive::{ReadSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Overflow, Overlay, OverlayFlags, Scroll, ScrollAxes};
use nativeview_view::prelude::*;
use nativeview_view::{table_effect, use_scroll_around};

/// A page that scrolls, a row in it that scrolls sideways, and a node in that.
struct Page {
    surface: ReactiveSurface,
    signals: Signals,
    frame: u64,
}

#[derive(Clone, Copy)]
struct Signals {
    around: ReadSignal<Option<(f32, f32)>>,
    is_wanted: Signal<bool>,
    is_there: Signal<bool>,
}

fn scroller(id: &'static str) -> Node {
    let style = TypedStyle::new();
    let style = if id == "row" { style.overflow_x(Overflow::Auto) } else { style.overflow_y(Overflow::Auto) };
    Node::new().test_id(id).style(style)
}

impl Page {
    /// `between` is around the node, and in the row.
    fn new(between: fn(AnyView) -> AnyView) -> Self {
        let found = Rc::new(RefCell::new(None));
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, {
            let found = Rc::clone(&found);
            move || {
                let (is_wanted, is_there) = (Signal::new(false), Signal::new(true));
                let part = Show::new(move || is_there.get(), move || {
                    let node = use_node_ref();
                    let around = use_scroll_around(move || node.get().filter(|_| is_wanted.get()));
                    *found.borrow_mut() = Some(Signals { around, is_wanted, is_there });
                    between(Node::new().node_ref(node).into_any_view())
                });
                scroller("page").child(Node::new().child(scroller("row").child(part)))
            }
        });
        surface.reconcile(FrameId(1));
        let signals = found.borrow().expect("a page");
        Self { surface, signals, frame: 1 }
    }

    fn act(&mut self, act: impl FnOnce(Signals)) {
        let signals = self.signals;
        self.surface.runtime().run(|| act(signals));
        self.frame += 1;
        self.surface.reconcile(FrameId(self.frame));
    }

    fn want(&mut self, is_wanted: bool) {
        self.act(|signals| signals.is_wanted.set(is_wanted));
    }

    /// What a host sends when something scrolls, and once to somebody who begins to listen.
    fn scroll(&mut self, id: &str, x: f32, y: f32) {
        let node = self.surface.store().find_by_test_id(id).expect("a scroller");
        let mut batch = EventBatchBuf::new();
        let (surface, timestamp) = (SurfaceId::ROOT, TimestampUs(1_000));
        batch.push_scroll(ScrollEventInput { surface, node, timestamp, x, y, content_width: 0.0, content_height: 0.0 });
        self.surface.dispatch_events(batch.as_validated());
        self.act(|_| {});
    }

    fn around(&self) -> Option<(f32, f32)> {
        self.surface.runtime().run(|| self.signals.around.peek())
    }

    fn is_heard(&self, id: &str) -> bool {
        let store = self.surface.store();
        let node = store.find_by_test_id(id).expect("a scroller");
        store.try_row::<Scroll>(node).is_some_and(|row| row.listeners().contains(ScrollEvent::Scroll))
    }
}

#[test]
fn nobody_listens_to_a_scroller_until_somebody_wants_to_know() {
    let mut page = Page::new(|node| node);
    assert_eq!((page.around(), page.is_heard("page"), page.is_heard("row")), (None, false, false));
    page.want(true);
    assert_eq!((page.around(), page.is_heard("page"), page.is_heard("row")), (None, true, true));
    page.want(false);
    assert_eq!((page.around(), page.is_heard("page"), page.is_heard("row")), (None, false, false));
}

/// The row of each is made by its style alone, and listening must not change what scrolls.
#[test]
fn a_scroller_goes_on_scrolling_in_its_own_direction() {
    let mut page = Page::new(|node| node);
    page.want(true);
    let axes = |id| {
        let store = page.surface.store();
        store.try_row::<Scroll>(store.find_by_test_id(id).expect("a scroller")).map(|row| row.axes())
    };
    assert_eq!((axes("page"), axes("row")), (Some(ScrollAxes::Vertical), Some(ScrollAxes::Horizontal)));
}

#[test]
fn it_is_known_when_all_have_said_where_they_are_and_goes_on_from_there() {
    let mut page = Page::new(|node| node);
    page.want(true);
    page.scroll("page", 0.0, 300.0);
    assert_eq!(page.around(), None, "the row can be anywhere");
    page.scroll("row", 40.0, 0.0);
    assert_eq!(page.around(), Some((40.0, 300.0)));
    page.scroll("page", 0.0, 320.0);
    assert_eq!(page.around(), Some((40.0, 320.0)));
}

#[test]
fn what_was_true_the_last_time_is_forgotten() {
    let mut page = Page::new(|node| node);
    page.want(true);
    page.scroll("page", 0.0, 300.0);
    page.scroll("row", 40.0, 0.0);
    page.want(false);
    // Nobody hears of what happens now.
    page.want(true);
    assert_eq!(page.around(), None);
    page.scroll("page", 0.0, 10.0);
    page.scroll("row", 0.0, 0.0);
    assert_eq!(page.around(), Some((0.0, 10.0)));
}

#[test]
fn a_scroller_that_somebody_else_listens_to_is_known_at_once() {
    let mut page = Page::new(|node| Node::new().test_id("list").on_scroll(|_| {}).child(node).into_any_view());
    page.scroll("list", 0.0, 25.0);
    page.want(true);
    page.scroll("page", 0.0, 0.0);
    page.scroll("row", 0.0, 0.0);
    assert_eq!(page.around(), Some((0.0, 25.0)), "a host does not tell twice");
    page.want(false);
    assert!(page.is_heard("list"), "the other one still listens");
}

/// The host has told whoever listens where a scroller is, unless it has not moved yet.
#[test]
fn a_scroller_that_somebody_listens_to_and_that_never_moved_is_at_its_start() {
    let mut page = Page::new(|node| Node::new().test_id("list").on_scroll(|_| {}).child(node).into_any_view());
    page.want(true);
    page.scroll("page", 0.0, 10.0);
    page.scroll("row", 0.0, 0.0);
    assert_eq!(page.around(), Some((0.0, 10.0)));
    page.scroll("list", 0.0, 25.0);
    assert_eq!(page.around(), Some((0.0, 35.0)));
}

/// A list that may not scroll now never says where it is.
#[test]
fn what_does_not_scroll_is_not_waited_for() {
    let mut page = Page::new(|node| {
        let still = |tx: &mut nativeview_store::Transaction<'_>, node, (): &()| {
            tx.edit::<Scroll>(node).axes(ScrollAxes::None);
        };
        Node::new().test_id("still").with(table_effect(|| (), still)).child(node).into_any_view()
    });
    page.want(true);
    assert!(!page.is_heard("still"));
    page.scroll("page", 0.0, 10.0);
    page.scroll("row", 0.0, 0.0);
    assert_eq!(page.around(), Some((0.0, 10.0)));
}

#[test]
fn nothing_around_it_scrolls() {
    let found = Rc::new(RefCell::new(None));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, {
        let found = Rc::clone(&found);
        move || {
            let node = use_node_ref();
            *found.borrow_mut() = Some(use_scroll_around(move || node.get()));
            Node::new().child(Node::new().node_ref(node))
        }
    });
    surface.reconcile(FrameId(1));
    surface.reconcile(FrameId(2));
    let around = found.borrow().expect("a signal");
    assert_eq!(surface.runtime().run(|| around.peek()), Some((0.0, 0.0)));
}

fn in_overlay(options: OverlayFlags, node: AnyView) -> AnyView {
    let opens = table_effect(move || options, |tx, node, options: &OverlayFlags| {
        tx.edit::<Overlay>(node).options(*options);
    });
    Node::new().with(opens).child(scroller("list").child(node)).into_any_view()
}

/// An open overlay is above the page and does not go with it. A closed one is in it as everything else.
#[test]
fn an_open_overlay_and_what_is_fixed_stay_where_they_are() {
    let mut page = Page::new(|node| in_overlay(OverlayFlags::OPEN, node));
    page.want(true);
    assert_eq!((page.is_heard("list"), page.is_heard("row"), page.is_heard("page")), (true, false, false));
    let mut page = Page::new(|node| in_overlay(OverlayFlags::NONE, node));
    page.want(true);
    assert_eq!((page.is_heard("list"), page.is_heard("row"), page.is_heard("page")), (true, true, true));
    let mut page = Page::new(|node| Node::new().style(TypedStyle::new().position_fixed()).child(node).into_any_view());
    page.want(true);
    assert_eq!((page.around(), page.is_heard("row")), (Some((0.0, 0.0)), false));
}

#[test]
fn nobody_listens_any_more_when_it_goes_away() {
    let mut page = Page::new(|node| node);
    page.want(true);
    page.scroll("page", 0.0, 300.0);
    assert!(page.is_heard("page") && page.is_heard("row"));
    page.act(|signals| signals.is_there.set(false));
    assert!(!page.is_heard("page") && !page.is_heard("row"));
}
