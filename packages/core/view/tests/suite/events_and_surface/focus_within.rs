//! What a part of the tree learns about the focus in it.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::is_focusable_self;
use nativeview_reactive::{Callback, Signal};
use nativeview_store::NodeId;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{DebugId, Interaction};
use nativeview_view::{FocusWithin, Node, ReactiveSurface, Show, table_fn};

type Log = Rc<RefCell<Vec<(&'static str, Option<NodeId>)>>>;

fn control(name: &'static str) -> Node {
    Node::new().test_id(name).with(table_fn(|tx, id| {
        tx.edit::<Interaction>(id).focusable(true);
    }))
}

fn part(name: &'static str, log: &Log) -> Node {
    let log = Rc::clone(log);
    Node::new()
        .test_id(name)
        .with(FocusWithin(Callback::new(move |at| log.borrow_mut().push((name, at)))))
}

/// `outer` has `beside` and `inner` in it, and `inner` has `a` and `b`. Nobody hears of `outside`.
fn nested(has_inner: impl Fn(Signal<bool>) + 'static) -> (ReactiveSurface, Log) {
    let log = Log::default();
    let out = Rc::clone(&log);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (shown, out) = (Signal::new(true), Rc::clone(&out));
        has_inner(shown);
        let outer = part("outer", &out);
        let inner = move || part("inner", &out).child(control("a")).child(control("b"));
        let outer = outer.child(control("beside")).child(Show::new(shown, inner));
        Node::new().child(outer).child(control("outside"))
    });
    surface.reconcile(FrameId(1));
    (surface, log)
}

fn node(surface: &ReactiveSurface, name: &str) -> NodeId {
    surface.store().find_by_test_id(name).expect("a node")
}

/// The focus leaves `from` and comes to `to`, as hosts tell it. Returns whether something is to draw.
fn go(surface: &mut ReactiveSurface, from: Option<&str>, to: Option<&str>) -> bool {
    let mut events = EventBatchBuf::new();
    for (name, is_focus) in [(from, false), (to, true)] {
        let Some(name) = name else { continue };
        let node = node(surface, name);
        if is_focus {
            events.push_focus(SurfaceId::ROOT, node, TimestampUs(1));
        } else {
            events.push_blur(SurfaceId::ROOT, node, TimestampUs(1));
        }
    }
    surface.dispatch_events(events.as_validated())
}

fn heard(surface: &ReactiveSurface, log: &Log) -> Vec<(&'static str, String)> {
    let name = |at: NodeId| surface.store().try_row::<DebugId>(at).map_or(String::new(), |d| d.test_id().to_owned());
    log.take().into_iter().map(|(part, at)| (part, at.map_or("nothing".to_owned(), name))).collect()
}

fn told<const N: usize>(what: [(&'static str, &str); N]) -> Vec<(&'static str, String)> {
    what.map(|(part, at)| (part, at.to_owned())).to_vec()
}

#[test]
fn every_part_around_the_focus_hears_who_has_it() {
    let (mut s, log) = nested(|_| {});
    assert!(go(&mut s, None, Some("a")));
    assert_eq!(heard(&s, &log), told([("outer", "a"), ("inner", "a")]));
    go(&mut s, Some("a"), Some("b"));
    let moves = [("outer", "nothing"), ("inner", "nothing"), ("outer", "b"), ("inner", "b")];
    assert_eq!(heard(&s, &log), told(moves));
    // A host may tell only where the focus is now.
    go(&mut s, None, Some("beside"));
    assert_eq!(heard(&s, &log), told([("outer", "beside"), ("inner", "nothing")]));
    go(&mut s, None, Some("outside"));
    assert_eq!(heard(&s, &log), told([("outer", "nothing")]));
    assert!(!go(&mut s, Some("outside"), None), "nobody asked for this");
    assert_eq!(heard(&s, &log), told([]));
}

#[test]
fn a_part_counts_as_in_itself_and_asks_for_no_focus() {
    let (mut s, log) = nested(|_| {});
    for name in ["outer", "inner"] {
        assert!(!is_focusable_self(s.store(), node(&s, name)), "{name} only listens");
    }
    go(&mut s, None, Some("inner"));
    assert_eq!(heard(&s, &log), told([("outer", "inner"), ("inner", "inner")]));
}

#[test]
fn the_same_news_twice_is_no_news() {
    let (mut s, log) = nested(|_| {});
    go(&mut s, None, Some("a"));
    log.take();
    assert!(!go(&mut s, None, Some("a")));
    assert!(!go(&mut s, Some("b"), None), "somebody else lost it before");
    assert_eq!(heard(&s, &log), told([]));
}

#[test]
fn a_part_that_has_gone_hears_nothing_and_the_others_still_do() {
    let handle = Rc::new(RefCell::new(None));
    let out = Rc::clone(&handle);
    let (mut s, log) = nested(move |shown| {
        out.replace(Some(shown));
    });
    let shown = handle.take().expect("mounted");
    go(&mut s, None, Some("a"));
    log.take();
    for frame in 1..=2 {
        s.run_in_runtime(|| shown.set(false));
        s.reconcile(FrameId(frame * 2));
        go(&mut s, None, Some("beside"));
        assert_eq!(heard(&s, &log), told([("outer", "beside")]));
        s.run_in_runtime(|| shown.set(true));
        s.reconcile(FrameId(frame * 2 + 1));
        go(&mut s, None, Some("b"));
        assert_eq!(heard(&s, &log), told([("outer", "b"), ("inner", "b")]), "round {frame}");
    }
}

#[test]
fn what_people_cannot_use_has_no_focus() {
    let log = Log::default();
    let out = Rc::clone(&log);
    let mut s = ReactiveSurface::new(SurfaceId::ROOT, move || {
        part("part", &out).child(Node::new().inert(true).child(control("covered"))).child(control("free"))
    });
    s.reconcile(FrameId(1));
    go(&mut s, None, Some("covered"));
    assert_eq!(heard(&s, &log), told([]));
    go(&mut s, None, Some("free"));
    assert_eq!(heard(&s, &log), told([("part", "free")]));
}
