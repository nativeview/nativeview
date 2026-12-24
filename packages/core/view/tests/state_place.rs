//! State of a conditional view is found again when the view around it was rebuilt, whatever was
//! shown before it: the branch has a place of its own (`ChildPlace`), not a number in a sequence.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{
    create_child_scope, create_keyed_child_scope, current_scope_id, dump_scope_subtree, in_scope,
    with_scope_snapshot, LocalSignal, ScopeId, Signal,
};
use nativeview_view::{
    AnyView, ChildTarget, ErrorBoundary, Match, MountCx, Node, ReactiveSurface, ScrollMemory, ScrollPosition,
    ScrollProps, Show, Text, View,
};

type Kept = Rc<RefCell<Option<Signal<i32>>>>;

fn content(kept: &Kept) -> impl View + use<> {
    let state = Signal::new(0);
    kept.borrow_mut().replace(state);
    Text(move || state.get().to_string())
}

/// Mounts what `build` returns inside of a scope of its own, resuming `snapshot`.
struct Page<F> {
    scope: Rc<RefCell<Option<ScopeId>>>,
    snapshot: Option<Vec<u8>>,
    build: F,
}

impl<F: FnOnce() -> AnyView> View for Page<F> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let scope = create_child_scope(current_scope_id()).expect("a live scope");
        self.scope.borrow_mut().replace(scope);
        let build = self.build;
        let mount = || build().mount(cx, target);
        match self.snapshot {
            Some(bytes) => with_scope_snapshot(scope, &bytes, mount).expect("a snapshot this test took"),
            None => in_scope(scope, mount),
        }
    }
}

/// Shows a spinner, then content; changes its state; rebuilds the view with the content there at
/// once; returns the state found.
fn state_after_rebuild(build: impl Fn(LocalSignal<bool>, Kept) -> AnyView + Clone + 'static) -> i32 {
    let kept: Kept = Rc::default();
    let snapshot: Rc<RefCell<Vec<u8>>> = Rc::default();
    let loaded: Rc<RefCell<Option<LocalSignal<bool>>>> = Rc::default();
    let page: Rc<RefCell<Option<ScopeId>>> = Rc::default();

    let (b, k, l, p) = (build.clone(), Rc::clone(&kept), Rc::clone(&loaded), Rc::clone(&page));
    let mut first = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let (b, k, l) = (b.clone(), Rc::clone(&k), Rc::clone(&l));
        Page {
            scope: Rc::clone(&p),
            snapshot: None,
            build: move || {
                let ready = LocalSignal::new(false);
                l.borrow_mut().replace(ready);
                b(ready, k)
            },
        }
    });
    let _ = first.reconcile(FrameId(1));
    first.runtime().run(|| loaded.borrow().unwrap().set(true));
    let _ = first.reconcile(FrameId(2));
    first.runtime().run(|| {
        kept.borrow().unwrap().set(42);
        *snapshot.borrow_mut() = dump_scope_subtree(page.borrow().unwrap());
    });

    let (k, s) = (Rc::clone(&kept), Rc::clone(&snapshot));
    let mut second = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let (b, k) = (build.clone(), Rc::clone(&k));
        Page {
            scope: Rc::default(),
            snapshot: Some(s.borrow().clone()),
            build: move || b(LocalSignal::new(true), k),
        }
    });
    let _ = second.reconcile(FrameId(1));
    second.runtime().run(|| kept.borrow().unwrap().get())
}

#[test]
fn show_match_and_error_boundary_keep_the_state_of_their_branch() {
    let show = |ready: LocalSignal<bool>, kept: Kept| {
        AnyView::new(Show::new(ready, move || content(&kept)).fallback(|| Text("loading")))
    };
    assert_eq!(state_after_rebuild(show), 42, "Show");
    let matched = |ready: LocalSignal<bool>, kept: Kept| {
        AnyView::new(Match::new(ready, move |ready: &bool| {
            if *ready { AnyView::new(content(&kept)) } else { AnyView::new(Text("loading")) }
        }))
    };
    assert_eq!(state_after_rebuild(matched), 42, "Match");
    let inside = move |ready: LocalSignal<bool>, kept: Kept| {
        AnyView::new(ErrorBoundary::new(move || show(ready, Rc::clone(&kept)), |_, _| Text("failed")))
    };
    assert_eq!(state_after_rebuild(inside), 42, "ErrorBoundary");
}

#[test]
fn siblings_with_the_same_code_keep_their_own_state() {
    let kept: Rc<RefCell<Vec<Signal<i32>>>> = Rc::default();
    let k = Rc::clone(&kept);
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let on = LocalSignal::new(true);
        let one = |k: Rc<RefCell<Vec<Signal<i32>>>>| {
            Show::new(on, move || {
                let s = Signal::new(0);
                k.borrow_mut().push(s);
                Text(move || s.get().to_string())
            })
        };
        Node::new().child(one(Rc::clone(&k))).child(one(Rc::clone(&k)))
    });
    let _ = surface.reconcile(FrameId(1));
    surface.runtime().run(|| {
        let kept = kept.borrow();
        assert_eq!(kept.len(), 2);
        assert_ne!(kept[0].persistent_key(), kept[1].persistent_key());
    });
}

#[test]
fn a_keyed_scope_has_the_same_place_whatever_was_created_before() {
    let keys: Rc<RefCell<Vec<Option<u64>>>> = Rc::default();
    let k = Rc::clone(&keys);
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let parent = current_scope_id();
        let key_in = |key| {
            let scope = create_keyed_child_scope(parent, key).unwrap();
            let found = in_scope(scope, || {
                #[allow(clippy::redundant_closure_call)]
                (|| Signal::new(0).persistent_key())()
            });
            nativeview_reactive::dispose_scope(scope);
            found
        };
        for key in [7, 9, 7] {
            k.borrow_mut().push(key_in(key));
        }
        Text("x")
    });
    let _ = surface.reconcile(FrameId(1));
    let keys = keys.borrow();
    assert!(keys[0].is_some());
    assert_eq!(keys[0], keys[2]);
    assert_ne!(keys[0], keys[1]);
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
