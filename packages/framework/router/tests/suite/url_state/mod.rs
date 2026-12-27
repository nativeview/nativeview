//! Exact counts of what recomputes and what is built again when parts of the address change:
//! `use_url_state`, nested outlets, links, leave guards, boundaries, and scroll offsets.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test helpers")]

mod addresses;
mod boundaries;
mod transitions;
mod leave;
mod links;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_reactive::{batch, on_cleanup, throw_ui_error, Signal};
use nativeview_router::prelude::*;
use nativeview_router::use_guard;
use nativeview_store::NodeId;
use nativeview_tables::tables::{Accessibility, AriaCurrent, Scroll, ScrollAxes};
use nativeview_tables::TestIdExt;
use nativeview_test_support::text::live_texts;
use nativeview_view::{AnyView, Match, Node, ReactiveSurface, ScrollProps, Text, View};

define_routes! {
    pub enum App {
        #[route("/", title = "Home")]
        Home,
        #[route("/projects/:id/*page")]
        Project { id: u64, #[nest] page: Page },
        #[route("/*path")]
        NotFound { path: Option<String> },
    }
}

define_routes! {
    pub enum Page {
        #[route("/")]
        Overview,
        #[route("/documents/:name")]
        Document {
            name: Segment,
            #[query] side: Option<String>,
            #[query] selected: Option<u32>,
        },
        #[route("/*rest")]
        NotFound { rest: Option<String> },
    }
}

fn doc(name: &str) -> App {
    App::Project { id: 7, page: Page::Document { name: name.parse().unwrap(), side: None, selected: None } }
}

/// Counts by name.
#[derive(Clone, Default)]
struct Log(Rc<RefCell<BTreeMap<String, u32>>>);

impl Log {
    fn hit(&self, what: impl Into<String>) {
        *self.0.borrow_mut().entry(what.into()).or_default() += 1;
    }
    /// Everything since the last call.
    fn take(&self) -> Vec<(String, u32)> {
        std::mem::take(&mut *self.0.borrow_mut()).into_iter().collect()
    }
    fn assert(&self, expected: &[(&str, u32)]) {
        let expected: Vec<_> = expected.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect();
        assert_eq!(self.take(), expected);
    }
}

type Slot<T> = Rc<RefCell<Option<T>>>;

fn selected(route: &mut Page) -> Option<&mut Option<u32>> {
    match route {
        Page::Document { selected, .. } => Some(selected),
        _ => None,
    }
}

fn side(route: &mut Page) -> Option<&mut Option<String>> {
    match route {
        Page::Document { side, .. } => Some(side),
        _ => None,
    }
}

fn nested(route: &mut App) -> Option<&mut Page> {
    match route {
        App::Project { page, .. } => Some(page),
        _ => None,
    }
}

struct Handles {
    nav: Navigator<App>,
    selected: UrlState<Page, Option<u32>>,
    side: UrlState<Page, Option<String>>,
}

struct Bench {
    surface: ReactiveSurface,
    log: Log,
    handles: Rc<RefCell<Option<Handles>>>,
    frame: u32,
}

const SID: SurfaceId = SurfaceId::new(1, 0);

impl Bench {
    /// A workspace: a frame around the app, a frame per project, a page with two readers.
    fn new(initial: App, retention: RetentionPolicy) -> Self {
        let log = Log::default();
        let handles: Rc<RefCell<Option<Handles>>> = Rc::default();
        let (l, h) = (log.clone(), Rc::clone(&handles));
        let surface = ReactiveSurface::new(SID, move || {
            let (l, h, l_shell) = (l.clone(), Rc::clone(&h), l.clone());
            RouterProvider::new(initial.clone(), move |route: &App| {
                l.hit(format!("screen {}", split_name(route)));
                let gone = l.clone();
                let name = split_name(route);
                on_cleanup(move || gone.hit(format!("end {name}")));
                match route {
                    App::Project { .. } => AnyView::new(project(l.clone(), Rc::clone(&h), retention)),
                    other => AnyView::new(Text(format!("{other:?}"))),
                }
            })
            .retention(retention)
            .child(nativeview_view::LazyChildren::new(move || {
                l_shell.hit("shell");
                Node::new().test_id("shell").child(Outlet::new())
            }))
        });
        let mut bench = Self { surface, log, handles, frame: 0 };
        bench.settle();
        bench
    }

    fn settle(&mut self) {
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame.into()));
    }

    /// Runs `f` as one event handler does: its writes reach the views together.
    fn turn<T>(&mut self, f: impl FnOnce(&Handles) -> T) -> T {
        let handles = Rc::clone(&self.handles);
        let out = self
            .surface
            .runtime()
            .run(|| batch(|| f(handles.borrow().as_ref().expect("page mounted"))));
        self.settle();
        out
    }

    fn uri(&self) -> String {
        let handles = Rc::clone(&self.handles);
        self.surface.runtime().run(|| handles.borrow().as_ref().unwrap().nav.current_route().to_path())
    }

    fn node(&self, id: &str) -> NodeId {
        self.surface.store().find_by_test_id(id).unwrap_or_else(|| panic!("no node {id}"))
    }

    fn scroll(&mut self, id: &str, y: f32) {
        let mut events = EventBatchBuf::new();
        events.push_scroll(ScrollEventInput {
            surface: SID,
            node: self.node(id),
            timestamp: TimestampUs(10),
            x: 0.0,
            y,
            content_width: 100.0,
            content_height: 5000.0,
        });
        self.surface.dispatch_events(events.as_validated());
        self.settle();
    }

    /// `(offset, held)` of the last request of a container.
    fn request(&self, id: &str) -> (Option<f32>, bool) {
        let row = self.surface.store().try_row::<Scroll>(self.node(id)).unwrap();
        let seq = row.requested_scroll_seq();
        ((seq != 0).then(|| row.requested_scroll_y()).flatten(), seq != 0 && row.requested_scroll_held_seq() == seq)
    }
}

fn split_name(route: &App) -> &'static str {
    match route {
        App::Home => "home",
        App::Project { .. } => "project",
        App::NotFound { .. } => "app-not-found",
    }
}

fn project(log: Log, handles: Slot<Handles>, retention: RetentionPolicy) -> impl View {
    let id = use_params(|r: &App| match r {
        App::Project { id, .. } => Some(*id),
        _ => None,
    });
    log.hit(format!("frame {:?}", id.get().unwrap()));
    Node::new().child(Outlet::nested(nested, move |page: &Page| {
        log.hit(format!("page {}", page.to_path()));
        match page {
            Page::Document { .. } => AnyView::new(document(log.clone(), Rc::clone(&handles))),
            other => AnyView::new(Text(format!("{other:?}"))),
        }
    })
    .retention(retention))
}

fn document(log: Log, handles: Slot<Handles>) -> impl View {
    let nav = use_router::<App>();
    let (selected, side) = (use_url_state(selected), use_url_state(side));
    handles.borrow_mut().replace(Handles { nav, selected, side });
    let (l1, l2, l3) = (log.clone(), log.clone(), log);
    Node::new()
        .child(Text(move || {
            l1.hit("read selected");
            format!("selected={:?}", selected.get())
        }))
        .child(Text(move || {
            l2.hit("read side");
            format!("side={:?}", side.get())
        }))
        .child(Node::new().test_id("list").with(ScrollProps::new().axes(ScrollAxes::Vertical)))
        .child(Match::new(move || side.get(), move |side: &Option<String>| {
            l3.hit("build panel");
            side.is_some().then(|| {
                Node::new().test_id("panel").with(ScrollProps::new().axes(ScrollAxes::Vertical))
            })
        }))
}

const POLICIES: [RetentionPolicy; 2] = [RetentionPolicy::Unmount, RetentionPolicy::KeepStack { max_alive: 8 }];

#[test]
fn a_selection_reaches_only_its_reader_and_builds_nothing() {
    for policy in POLICIES {
        let mut b = Bench::new(doc("a"), policy);
        b.log.take();
        assert!(b.turn(|h| h.selected.set(Some(3))));
        b.log.assert(&[("read selected", 1)]);
        assert_eq!(b.uri(), "/projects/7/documents/a?selected=3");
        assert!(live_texts(b.surface.store()).iter().any(|t| t == "selected=Some(3)"));
        // The same value again is no change at all.
        assert!(b.turn(|h| h.selected.set(Some(3))));
        b.log.assert(&[]);
        assert_eq!(b.surface.runtime().run(|| b.handles.borrow().as_ref().unwrap().nav.depth()), 1);
    }
}

#[test]
fn five_hundred_selections_recompute_one_reader_each_and_make_no_entry() {
    let mut b = Bench::new(doc("a"), RetentionPolicy::Unmount);
    b.log.take();
    for n in 0..500 {
        b.turn(|h| h.selected.set(Some(n)));
    }
    b.log.assert(&[("read selected", 500)]);
    // All in one turn: the reader runs once.
    b.turn(|h| (0..500).for_each(|n| assert!(h.selected.set(Some(1000 + n)))));
    b.log.assert(&[("read selected", 1)]);
    b.turn(|h| assert_eq!(h.nav.depth(), 1));
}

#[test]
fn several_changes_in_one_turn_make_one_entry_and_leave_the_old_one_as_it_was() {
    let mut b = Bench::new(doc("a"), RetentionPolicy::Unmount);
    b.turn(|h| h.selected.set(Some(1)));
    b.log.take();
    b.turn(|h| {
        h.selected.set(Some(2));
        h.side.push(Some("notes".into()));
        h.side.push(Some("search".into()));
        h.selected.set(Some(9));
    });
    b.log.assert(&[("build panel", 1), ("read selected", 1), ("read side", 1)]);
    b.turn(|h| assert_eq!(h.nav.depth(), 2));
    assert_eq!(b.uri(), "/projects/7/documents/a?side=search&selected=9");
    b.turn(|h| h.nav.pop().unwrap());
    assert_eq!(b.uri(), "/projects/7/documents/a?selected=1", "as it was before the turn");
    // The next turn makes its own entry.
    b.turn(|h| h.side.push(Some("x".into())));
    b.turn(|h| h.side.push(Some("y".into())));
    b.turn(|h| assert_eq!(h.nav.depth(), 3));
}

#[test]
fn back_through_views_and_selections_builds_nothing_within_a_view() {
    let mut b = Bench::new(doc("a"), RetentionPolicy::Unmount);
    b.turn(|h| h.side.push(Some("notes".into())));
    b.turn(|h| h.selected.push(Some(5)));
    b.log.take();
    b.turn(|h| h.nav.pop().unwrap());
    b.log.assert(&[("read selected", 1)]);
    b.turn(|h| h.nav.pop().unwrap());
    b.log.assert(&[("build panel", 1), ("read side", 1)]);
}

#[test]
fn the_frame_stays_for_another_page_and_is_new_for_another_project() {
    let mut b = Bench::new(doc("a"), RetentionPolicy::Unmount);
    b.log.assert(&[
        ("build panel", 1),
        ("frame 7", 1),
        ("page /documents/a", 1),
        ("read selected", 1),
        ("read side", 1),
        ("screen project", 1),
        ("shell", 1),
    ]);
    b.turn(|h| h.nav.push(App::Project { id: 7, page: Page::Overview }).unwrap());
    b.log.assert(&[("page /", 1)]);
    b.turn(|h| h.nav.push(App::Project { id: 8, page: Page::Overview }).unwrap());
    b.log.assert(&[("end project", 1), ("frame 8", 1), ("page /", 1), ("screen project", 1)]);
    b.turn(|h| h.nav.push(App::Home).unwrap());
    b.log.assert(&[("end project", 1), ("screen home", 1)]);
}

#[test]
fn an_unknown_address_is_shown_at_its_own_level() {
    let mut b = Bench::new(doc("a"), RetentionPolicy::Unmount);
    b.log.take();
    b.turn(|h| h.nav.open_link("/projects/7/what/ever").unwrap());
    b.log.assert(&[("page /what/ever", 1)]);
    b.turn(|h| h.nav.open_link("/what").unwrap());
    b.log.assert(&[("end project", 1), ("screen app-not-found", 1)]);
}

#[test]
fn a_view_that_is_not_shown_cannot_change_the_address() {
    for policy in POLICIES {
        let mut b = Bench::new(doc("a"), policy);
        let late = b.turn(|h| h.selected);
        b.turn(|h| h.nav.push(App::Home).unwrap());
        if policy != RetentionPolicy::Unmount {
            assert!(!b.turn(|_| late.set(Some(4))));
        }
        assert_eq!(b.uri(), "/");
        // Kept alive or resumed, the page finds its own route again.
        b.turn(|h| h.nav.pop().unwrap());
        assert_eq!(b.uri(), "/projects/7/documents/a");
        assert!(b.turn(|h| h.selected.set(Some(6))));
        assert_eq!(b.uri(), "/projects/7/documents/a?selected=6");
    }
}

#[test]
fn a_kept_page_cannot_write_into_the_address_of_the_page_shown_in_its_frame() {
    let mut b = Bench::new(doc("a"), RetentionPolicy::KeepStack { max_alive: 8 });
    let behind = b.turn(|h| h.selected);
    b.turn(|h| h.nav.push(doc("b")).unwrap());
    assert!(!b.turn(|_| behind.set(Some(4))));
    assert_eq!(b.uri(), "/projects/7/documents/b");
}

#[test]
fn a_page_in_the_background_keeps_its_own_route() {
    let mut b = Bench::new(doc("a"), RetentionPolicy::KeepStack { max_alive: 8 });
    b.turn(|h| h.selected.set(Some(3)));
    let first = b.turn(|h| h.selected);
    b.log.take();
    b.turn(|h| h.nav.push(doc("b")).unwrap());
    let seen = b.surface.runtime().run(|| first.get());
    assert_eq!(seen, Some(3), "the page of document a still reads its own selection");
    b.log.take();
    b.turn(|h| h.nav.pop().unwrap());
    b.log.assert(&[]);
}

#[test]
fn back_restores_the_offsets_of_the_entry_also_for_panels_that_come_back() {
    for policy in POLICIES {
        let mut b = Bench::new(doc("a"), policy);
        b.turn(|h| h.side.push(Some("notes".into())));
        b.scroll("list", 300.0);
        b.scroll("panel", 80.0);
        b.turn(|h| h.side.push(None));
        b.scroll("list", 900.0);

        b.turn(|h| h.nav.pop().unwrap());
        assert_eq!(b.request("list"), (Some(300.0), true));
        assert_eq!(b.request("panel"), (Some(80.0), true), "the panel was built again");
        b.turn(|h| h.nav.pop().unwrap());
        assert_eq!(b.request("list"), (Some(0.0), true), "the start is an offset too");
        b.turn(|h| h.nav.go(0).unwrap());

        // Another page and back.
        b.scroll("list", 450.0);
        b.turn(|h| h.nav.push(App::Home).unwrap());
        b.turn(|h| h.nav.pop().unwrap());
        assert_eq!(b.request("list"), (Some(450.0), true), "{policy:?}");
    }
}

#[test]
fn a_selection_never_moves_a_container() {
    let mut b = Bench::new(doc("a"), RetentionPolicy::Unmount);
    b.scroll("list", 300.0);
    let before = b.request("list");
    b.turn(|h| h.selected.set(Some(1)));
    b.turn(|h| h.selected.push(Some(2)));
    assert_eq!(b.request("list"), before);
}

#[test]
fn a_list_whose_data_arrives_after_back_gets_its_offset_when_it_mounts() {
    let loaded: Slot<Signal<bool>> = Rc::default();
    let nav: Slot<Navigator<App>> = Rc::default();
    let (l, n) = (Rc::clone(&loaded), Rc::clone(&nav));
    let mut surface = ReactiveSurface::new(SID, move || {
        let (l, n) = (Rc::clone(&l), Rc::clone(&n));
        RouterProvider::new(App::Home, move |route: &App| {
            n.borrow_mut().replace(use_router::<App>());
            if *route != App::Home {
                return AnyView::new(Text("other"));
            }
            let data = nativeview_reactive::LocalSignal::new(false);
            let ready = Signal::new(false).persist("not-part-of-the-test");
            let _ = data;
            ready.set(false);
            l.borrow_mut().replace(ready);
            AnyView::new(Match::new(ready, |ready: &bool| {
                if *ready {
                    AnyView::new(Node::new().test_id("list").with(ScrollProps::new().axes(ScrollAxes::Vertical)))
                } else {
                    AnyView::new(Text("loading"))
                }
            }))
        })
        .retention(RetentionPolicy::Unmount)
    });
    let mut frame = 0;
    let mut settle = |s: &mut ReactiveSurface| {
        frame += 1;
        let _ = s.reconcile(FrameId(frame));
    };
    settle(&mut surface);
    let set_loaded = |s: &ReactiveSurface| s.runtime().run(|| loaded.borrow().unwrap().set(true));
    let go = |s: &ReactiveSurface, f: &dyn Fn(Navigator<App>)| s.runtime().run(|| f(nav.borrow().unwrap()));
    set_loaded(&surface);
    settle(&mut surface);
    let list = surface.store().find_by_test_id("list").unwrap();
    let mut events = EventBatchBuf::new();
    events.push_scroll(ScrollEventInput {
        surface: SID, node: list, timestamp: TimestampUs(1), x: 0.0, y: 700.0,
        content_width: 10.0, content_height: 9000.0,
    });
    surface.dispatch_events(events.as_validated());

    let other = App::Project { id: 1, page: Page::Overview };
    go(&surface, &|n| drop(n.push(other.clone()).unwrap()));
    settle(&mut surface);
    // Back, and away again before the data arrived: the offset must not get lost.
    for _ in 0..2 {
        go(&surface, &|n| drop(n.pop().unwrap()));
        settle(&mut surface);
        assert!(surface.store().find_by_test_id("list").is_none());
        go(&surface, &|n| drop(n.push(other.clone()).unwrap()));
        settle(&mut surface);
    }
    go(&surface, &|n| drop(n.pop().unwrap()));
    settle(&mut surface);
    set_loaded(&surface);
    settle(&mut surface);
    let list = surface.store().find_by_test_id("list").expect("loaded");
    let row = surface.store().try_row::<Scroll>(list).unwrap();
    assert_eq!(row.requested_scroll_y(), Some(700.0));
}
