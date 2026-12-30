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
    component, view, AnyView, ChildTarget, ErrorBoundary, For, Match, MountCx, Node,
    ReactiveSurface, ScrollMemory, ScrollPosition, ScrollProps, Show, Text, View,
};

type Kept = Rc<RefCell<Option<Signal<i32>>>>;

/// View that allocates its [`Signal`] at mount time inside whatever child scope mounts it.
struct StatefulLeaf(Kept);

impl View for StatefulLeaf {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let state = Signal::new(0);
        self.0.borrow_mut().replace(state);
        Text(move || state.get().to_string()).mount(cx, target);
    }
}

fn content(kept: &Kept) -> impl View + use<> {
    StatefulLeaf(Rc::clone(kept))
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

#[component]
fn CounterBox(initial: i32, out: Rc<RefCell<Option<Signal<i32>>>>) -> impl View {
    let count = Signal::new(initial);
    out.borrow_mut().replace(count);
    Text(move || count.get().to_string())
}

#[inline(never)]
fn mount_counter_a(out: Rc<RefCell<Option<Signal<i32>>>>) -> CounterBox {
    CounterBox::new(1, out)
}

#[inline(never)]
fn mount_counter_b(out: Rc<RefCell<Option<Signal<i32>>>>) -> CounterBox {
    CounterBox::new(2, out)
}

#[inline(never)]
fn mount_counter_fresh(out: Rc<RefCell<Option<Signal<i32>>>>) -> CounterBox {
    CounterBox::new(99, out)
}

#[test]
fn unkeyed_sibling_components_preserve_state_across_insert_delete_and_reorder() {
    let a1: Kept = Rc::default();
    let b1: Kept = Rc::default();
    let (a1_c, b1_c) = (Rc::clone(&a1), Rc::clone(&b1));
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        Node::new()
            .child(mount_counter_a(Rc::clone(&a1_c)))
            .child(mount_counter_b(Rc::clone(&b1_c)))
    });
    let _ = s1.reconcile(FrameId(1));
    let snap = s1.runtime().run(|| {
        a1.borrow().unwrap().set(10);
        b1.borrow().unwrap().set(20);
        s1.runtime().dump_all_state()
    });

    // 1. Insert a fresh sibling component BEFORE A and B -> A and B preserve state.
    let fresh_s: Kept = Rc::default();
    let a2: Kept = Rc::default();
    let b2: Kept = Rc::default();
    let (fc, ac, bc) = (Rc::clone(&fresh_s), Rc::clone(&a2), Rc::clone(&b2));
    let mut s_insert = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        Node::new()
            .child(mount_counter_fresh(Rc::clone(&fc)))
            .child(mount_counter_a(Rc::clone(&ac)))
            .child(mount_counter_b(Rc::clone(&bc)))
    })
    .expect("snapshot");
    let _ = s_insert.reconcile(FrameId(1));
    s_insert.runtime().run(|| {
        assert_eq!(fresh_s.borrow().unwrap().get(), 99);
        assert_eq!(a2.borrow().unwrap().get(), 10);
        assert_eq!(b2.borrow().unwrap().get(), 20);
    });

    // 2. Delete A -> B preserves state.
    let b3: Kept = Rc::default();
    let bc = Rc::clone(&b3);
    let mut s_delete = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        Node::new().child(mount_counter_b(Rc::clone(&bc)))
    })
    .expect("snapshot");
    let _ = s_delete.reconcile(FrameId(1));
    s_delete.runtime().run(|| {
        assert_eq!(b3.borrow().unwrap().get(), 20);
    });

    // 3. Reorder B before A -> both preserve their own state.
    let a4: Kept = Rc::default();
    let b4: Kept = Rc::default();
    let (ac, bc) = (Rc::clone(&a4), Rc::clone(&b4));
    let mut s_reorder = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        Node::new()
            .child(mount_counter_b(Rc::clone(&bc)))
            .child(mount_counter_a(Rc::clone(&ac)))
    })
    .expect("snapshot");
    let _ = s_reorder.reconcile(FrameId(1));
    s_reorder.runtime().run(|| {
        assert_eq!(a4.borrow().unwrap().get(), 10);
        assert_eq!(b4.borrow().unwrap().get(), 20);
    });
}

#[test]
fn control_flow_show_match_and_for_keep_branch_state_when_sibling_inserted_before() {
    #[inline(never)]
    fn mount_show_branch(ready: LocalSignal<bool>, kept: Kept) -> AnyView {
        AnyView::new(Show::new(ready, move || content(&kept)).fallback(|| Text("loading")))
    }

    #[inline(never)]
    fn mount_match_branch(ready: LocalSignal<bool>, kept: Kept) -> AnyView {
        AnyView::new(Match::new(ready, move |r: &bool| {
            if *r {
                AnyView::new(content(&kept))
            } else {
                AnyView::new(Text("loading"))
            }
        }))
    }

    #[inline(never)]
    fn mount_for_list(items: LocalSignal<Vec<i32>>, kept: Rc<RefCell<Vec<Signal<i32>>>>) -> AnyView {
        AnyView::new(For::new(
            items,
            |v| *v,
            move |row| {
                let s = Signal::new(row.get());
                kept.borrow_mut().push(s);
                Text(move || s.get().to_string())
            },
        ))
    }

    let show_kept: Kept = Rc::default();
    let match_kept: Kept = Rc::default();
    let for_kept: Rc<RefCell<Vec<Signal<i32>>>> = Rc::default();
    let ready_slot: Rc<RefCell<Option<LocalSignal<bool>>>> = Rc::default();

    let (sk, mk, fk, rs) = (
        Rc::clone(&show_kept),
        Rc::clone(&match_kept),
        Rc::clone(&for_kept),
        Rc::clone(&ready_slot),
    );
    let mut first = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let ready = LocalSignal::new(false);
        rs.borrow_mut().replace(ready);
        let items = LocalSignal::new(vec![10, 20]);
        Node::new()
            .child(mount_show_branch(ready, Rc::clone(&sk)))
            .child(mount_match_branch(ready, Rc::clone(&mk)))
            .child(mount_for_list(items, Rc::clone(&fk)))
    });
    let _ = first.reconcile(FrameId(1));
    first.runtime().run(|| ready_slot.borrow().unwrap().set(true));
    let _ = first.reconcile(FrameId(2));
    let snap = first.runtime().run(|| {
        show_kept.borrow().unwrap().set(101);
        match_kept.borrow().unwrap().set(202);
        let fk = for_kept.borrow();
        assert_eq!(fk.len(), 2);
        fk[0].set(303);
        fk[1].set(404);
        first.runtime().dump_all_state()
    });

    // Rebuild with a brand-new unkeyed sibling component inserted BEFORE Show, Match, and For,
    // and with `ready = true` immediately on frame 1 (testing ChildPlace branch-sharing + sibling
    // insertion invariance together).
    let fresh_slot: Kept = Rc::default();
    let show_kept2: Kept = Rc::default();
    let match_kept2: Kept = Rc::default();
    let for_kept2: Rc<RefCell<Vec<Signal<i32>>>> = Rc::default();
    let (fr, sk2, mk2, fk2) = (
        Rc::clone(&fresh_slot),
        Rc::clone(&show_kept2),
        Rc::clone(&match_kept2),
        Rc::clone(&for_kept2),
    );
    let mut second = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        let ready = LocalSignal::new(true);
        let items = LocalSignal::new(vec![10, 20]);
        Node::new()
            .child(mount_counter_fresh(Rc::clone(&fr)))
            .child(mount_show_branch(ready, Rc::clone(&sk2)))
            .child(mount_match_branch(ready, Rc::clone(&mk2)))
            .child(mount_for_list(items, Rc::clone(&fk2)))
    })
    .expect("snapshot");
    let _ = second.reconcile(FrameId(1));
    second.runtime().run(|| {
        assert_eq!(fresh_slot.borrow().unwrap().get(), 99);
        assert_eq!(show_kept2.borrow().unwrap().get(), 101);
        assert_eq!(match_kept2.borrow().unwrap().get(), 202);
        let fk = for_kept2.borrow();
        assert_eq!(fk.len(), 2);
        assert_eq!(fk[0].get(), 303);
        assert_eq!(fk[1].get(), 404);
    });
}

#[test]
fn view_macro_if_and_match_siblings_have_distinct_spanned_callsites() {
    // One `view!` macro containing multiple `if` and `match` blocks: when `include_extra` is
    // flipped from `false` to `true` across a rebuild (inserting an extra `Show` + `MatchSwitch`
    // BEFORE the surviving `if` and `match` inside the SAME `view!` block), surviving blocks
    // MUST keep their exact `path_hash` and state (fails if `lower_if`/`lower_match` uses
    // `Span::call_site()`).
    fn mount_shared_view(include_extra: bool, if_out: Kept, match_out: Kept) -> AnyView {
        let on = LocalSignal::new(true);
        let mode = LocalSignal::new(1u8);
        let extra_if = if include_extra {
            AnyView::new(view! {
                if on.get() {
                    Text("extra-if")
                }
            })
        } else {
            AnyView::empty()
        };
        let extra_match = if include_extra {
            AnyView::new(view! {
                match mode.get() {
                    1 => Text("extra-match"),
                    _ => Text("other"),
                }
            })
        } else {
            AnyView::empty()
        };
        AnyView::new(view! {
            Node {
                {extra_if}
                {extra_match}
                if on.get() {
                    {content(&if_out)}
                }
                match mode.get() {
                    1 => { {content(&match_out)} }
                    _ => Text("other")
                }
            }
        })
    }

    let if_kept1: Kept = Rc::default();
    let match_kept1: Kept = Rc::default();
    let (ik1, mk1) = (Rc::clone(&if_kept1), Rc::clone(&match_kept1));
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        mount_shared_view(false, Rc::clone(&ik1), Rc::clone(&mk1))
    });
    let _ = s1.reconcile(FrameId(1));
    let snap = s1.runtime().run(|| {
        if_kept1.borrow().unwrap().set(71);
        match_kept1.borrow().unwrap().set(82);
        s1.runtime().dump_all_state()
    });

    // Rebuild with BOTH an extra `if` and an extra `match` mounted BEFORE the surviving blocks.
    let if_kept2: Kept = Rc::default();
    let match_kept2: Kept = Rc::default();
    let (ik2, mk2) = (Rc::clone(&if_kept2), Rc::clone(&match_kept2));
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        mount_shared_view(true, Rc::clone(&ik2), Rc::clone(&mk2))
    })
    .expect("snapshot");
    let _ = s2.reconcile(FrameId(1));
    s2.runtime().run(|| {
        assert_eq!(
            if_kept2.borrow().unwrap().get(),
            71,
            "view! `if` must keep state when another `if` is inserted before it"
        );
        assert_eq!(
            match_kept2.borrow().unwrap().get(),
            82,
            "view! `match` must keep state when another `match` is inserted before it"
        );
    });

    // Also verify TWO `if` blocks and TWO `match` blocks directly inside the SAME single `view!`
    // invocation carry their own individual `quote_spanned!` callsites (not `view!`'s call_site):
    // 1. All four siblings inside one `view!` maintain independent state across snapshot restore.
    // 2. Inserting a new `if` line directly above the surviving `if` and `match` inside the SAME
    //    `view!` (mapped with a `PlaceRemap` hunk shifting only lines >= the surviving `if`)
    //    preserves both surviving states — which fails if `lower_if` / `lower_match` emit
    //    `Span::call_site()` (since the `view!` line itself falls inside the inserted range).
    fn mount_four_in_one_view(ia: Kept, ib: Kept, ma: Kept, mb: Kept) -> AnyView {
        let on = LocalSignal::new(true);
        let mode = LocalSignal::new(1u8);
        AnyView::new(view! {
            Node {
                if on.get() { {content(&ia)} } else { Text("a-off") }
                if on.get() { {content(&ib)} } else { Text("b-off") }
                match mode.get() {
                    1 => { {content(&ma)} }
                    _ => Text("ma-off")
                }
                match mode.get() {
                    1 => { {content(&mb)} }
                    _ => Text("mb-off")
                }
            }
        })
    }

    let (ia1, ib1, ma1, mb1): (Kept, Kept, Kept, Kept) = Default::default();
    let (ia1c, ib1c, ma1c, mb1c) = (Rc::clone(&ia1), Rc::clone(&ib1), Rc::clone(&ma1), Rc::clone(&mb1));
    let mut g1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        mount_four_in_one_view(Rc::clone(&ia1c), Rc::clone(&ib1c), Rc::clone(&ma1c), Rc::clone(&mb1c))
    });
    let _ = g1.reconcile(FrameId(1));
    let snap2 = g1.runtime().run(|| {
        ia1.borrow().unwrap().set(111);
        ib1.borrow().unwrap().set(222);
        ma1.borrow().unwrap().set(333);
        mb1.borrow().unwrap().set(444);
        g1.runtime().dump_all_state()
    });

    let (ia2, ib2, ma2, mb2): (Kept, Kept, Kept, Kept) = Default::default();
    let (ia2c, ib2c, ma2c, mb2c) = (Rc::clone(&ia2), Rc::clone(&ib2), Rc::clone(&ma2), Rc::clone(&mb2));
    let mut g2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap2, move || {
        mount_four_in_one_view(Rc::clone(&ia2c), Rc::clone(&ib2c), Rc::clone(&ma2c), Rc::clone(&mb2c))
    })
    .expect("snapshot");
    let _ = g2.reconcile(FrameId(1));
    g2.runtime().run(|| {
        assert_eq!(ia2.borrow().unwrap().get(), 111);
        assert_eq!(ib2.borrow().unwrap().get(), 222);
        assert_eq!(ma2.borrow().unwrap().get(), 333);
        assert_eq!(mb2.borrow().unwrap().get(), 444);
    });

    // Single-`view!` insert-above remap: both `if` blocks live inside the SAME `view!` in `r2`,
    // the inserted lead `if` is stateful (same `content` helper, asserting it starts fresh at 0),
    // and only lines >= `new_if_line` shift back to `old_if_line` (columns identical).
    use nativeview_abi::codec::NvEncode;
    use nativeview_reactive::{attach_place_remap, FilePlaceRemap, PlaceHunk, PlaceRemap};

    let (ib_old, mb_old): (Kept, Kept) = Default::default();
    let (ib_old_c, mb_old_c) = (Rc::clone(&ib_old), Rc::clone(&mb_old));
    let old_if_line = line!() + 6;
    let mut r1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let on = LocalSignal::new(true);
        let mode = LocalSignal::new(1u8);
        AnyView::new(view! {
            Node {
                if on.get() { {content(&ib_old_c)} } else { Text("b-off") }
                match mode.get() {
                    1 => { {content(&mb_old_c)} }
                    _ => Text("mb-off")
                }
            }
        })
    });
    let _ = r1.reconcile(FrameId(1));
    let remap_snap = r1.runtime().run(|| {
        ib_old.borrow().unwrap().set(555);
        mb_old.borrow().unwrap().set(666);
        r1.runtime().dump_all_state()
    });

    let (lead_new, ib_new, mb_new): (Kept, Kept, Kept) = Default::default();
    let (lead_new_c, ib_new_c, mb_new_c) = (Rc::clone(&lead_new), Rc::clone(&ib_new), Rc::clone(&mb_new));
    let new_if_line = line!() + 25;
    let remap = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: file!().to_owned(),
            hunks: vec![PlaceHunk {
                new_start_line: old_if_line,
                new_start_col: 1,
                new_end_line: new_if_line,
                new_end_col: 1,
                old_start_line: old_if_line,
                old_start_col: 1,
                old_end_line: old_if_line,
                old_end_col: 1,
            }],
            moves: Vec::new(),
            ambiguous: false,
        }],
    };
    let remapped = attach_place_remap(&remap_snap, &remap.encode_to_vec().unwrap()).expect("remap");
    let mut r2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &remapped, move || {
        let on = LocalSignal::new(true);
        let mode = LocalSignal::new(1u8);
        AnyView::new(view! {
            Node {
                if on.get() { {content(&lead_new_c)} } else { Text("lead-off") }
                if on.get() { {content(&ib_new_c)} } else { Text("b-off") }
                match mode.get() {
                    1 => { {content(&mb_new_c)} }
                    _ => Text("mb-off")
                }
            }
        })
    })
    .expect("remapped snapshot");
    let _ = r2.reconcile(FrameId(1));
    r2.runtime().run(|| {
        assert_eq!(
            lead_new.borrow().unwrap().get(),
            0,
            "newly inserted stateful `if` inside same `view!` must start fresh"
        );
        assert_eq!(
            ib_new.borrow().unwrap().get(),
            555,
            "surviving `if` inside same `view!` must carry its own line span across insert-above remap"
        );
        assert_eq!(
            mb_new.borrow().unwrap().get(),
            666,
            "surviving `match` inside same `view!` must carry its own line span across insert-above remap"
        );
    });
}
