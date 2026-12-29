//! Callsite-derived child scope place tests for `For`, `ForKeyed`, `ForKeyed::range`,
//! `KeepAliveSwitch`, `ScopedTheme`, `Trait*` wrappers, `WhenModifier`, `WhenTableModifier`,
//! `SuspenseBoundary`, and `view!` `for ... key ...` lowering.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{HostToolkit, PlatformOs, TraitOverrides, TraitStore};
use nativeview_reactive::{LocalSignal, Signal, SuspenseContext, try_use_context};
use nativeview_style::ThemeValues;
use nativeview_tables::tables::Interaction;
use nativeview_test_support::count_allocs;
use nativeview_view::{
    AnyView, ChildTarget, ChildrenFn, For, ForKeyed, KeepAliveSwitch, Modifier, MountCx, Node,
    PlatformOnly, ReactiveSurface, ScopedTheme, SuspenseBoundary, Text, TraitProvider, TraitScope,
    TraitSwitch, TraitValueScope, View, view,
};

nativeview_test_support::install_counting_allocator!();

type Kept = Rc<RefCell<Option<Signal<i32>>>>;
type KeptMap = Rc<RefCell<BTreeMap<i32, Signal<i32>>>>;

struct MountFn<F>(F);

impl<F: FnOnce() + 'static> View for MountFn<F> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        (self.0)();
        Text("content").mount(cx, target);
    }
}

struct NoopModifier;

impl Modifier for NoopModifier {
    fn apply(self, _cx: &mut MountCx<'_>, _node: nativeview_store::NodeId) {}
}

fn capture_signal(default: i32, out: &Kept) -> impl View + use<> {
    let sig = Signal::new(default);
    *out.borrow_mut() = Some(sig);
    Text(move || sig.get().to_string())
}

struct CaptureSignalModifier {
    default: i32,
    out: Kept,
}

impl Modifier for CaptureSignalModifier {
    fn apply(self, _cx: &mut MountCx<'_>, _node: nativeview_store::NodeId) {
        let sig = Signal::new(self.default);
        *self.out.borrow_mut() = Some(sig);
    }
}

#[test]
fn sibling_for_lists_isolate_scopes_and_preserve_row_state_across_prepend_and_reorder() {
    #[inline(never)]
    fn list_a(items: Signal<Vec<i32>>, out: KeptMap) -> AnyView {
        AnyView::new(For::from_signal(
            items,
            |v| *v,
            move |row| {
                let id = row.get();
                let sig = Signal::new(id);
                out.borrow_mut().insert(id, sig);
                Text(move || format!("a-{id}:{}", sig.get()))
            },
        ))
    }

    #[inline(never)]
    fn list_b(items: Signal<Vec<i32>>, out: KeptMap) -> AnyView {
        AnyView::new(ForKeyed::from_signal(items, move |id| {
            let sig = Signal::new(id);
            out.borrow_mut().insert(id, sig);
            Text(move || format!("b-{id}:{}", sig.get()))
        }))
    }

    #[inline(never)]
    fn list_extra(items: Vec<i32>) -> AnyView {
        AnyView::new(For::new(items, |v| *v, |row| {
            let s = Signal::new(row.get());
            Text(move || s.get().to_string())
        }))
    }

    #[inline(never)]
    fn make_list_signals() -> (Signal<Vec<i32>>, Signal<Vec<i32>>) {
        (Signal::new(vec![10, 20]), Signal::new(vec![100, 200]))
    }

    let a_map1: KeptMap = Rc::default();
    let b_map1: KeptMap = Rc::default();
    let a_items_slot: Rc<RefCell<Option<Signal<Vec<i32>>>>> = Rc::default();
    let b_items_slot: Rc<RefCell<Option<Signal<Vec<i32>>>>> = Rc::default();

    let (am1, bm1, ais, bis) = (
        Rc::clone(&a_map1),
        Rc::clone(&b_map1),
        Rc::clone(&a_items_slot),
        Rc::clone(&b_items_slot),
    );
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let (a_items, b_items) = make_list_signals();
        *ais.borrow_mut() = Some(a_items);
        *bis.borrow_mut() = Some(b_items);
        Node::new()
            .child(list_a(a_items, Rc::clone(&am1)))
            .child(list_b(b_items, Rc::clone(&bm1)))
    });
    let _ = s1.reconcile(FrameId(1));

    // Mutate initial rows, then PREPEND and REORDER at runtime before taking the Tier-2 snapshot.
    s1.runtime().run(|| {
        a_map1.borrow()[&10].set(1010);
        a_map1.borrow()[&20].set(2020);
        b_map1.borrow()[&100].set(1001);
        b_map1.borrow()[&200].set(2002);
        a_items_slot.borrow().unwrap().set(vec![5, 20, 10]);
        b_items_slot.borrow().unwrap().set(vec![200, 100]);
    });
    let _ = s1.reconcile(FrameId(2));
    let snap = s1.runtime().run(|| {
        a_map1.borrow()[&5].set(505);
        s1.runtime().dump_all_state()
    });

    // Rebuild with a brand-new sibling `For` inserted BEFORE `list_a` and `list_b`, and with
    // `list_a` / `list_b` mounting their reordered/prepended items directly on Frame 0!
    let a_map2: KeptMap = Rc::default();
    let b_map2: KeptMap = Rc::default();
    let (am2, bm2) = (Rc::clone(&a_map2), Rc::clone(&b_map2));
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        let (a_items, b_items) = make_list_signals();
        Node::new()
            .child(list_extra(vec![1, 2, 3, 4]))
            .child(list_a(a_items, Rc::clone(&am2)))
            .child(list_b(b_items, Rc::clone(&bm2)))
    })
    .expect("snapshot");
    let _ = s2.reconcile(FrameId(1));

    s2.runtime().run(|| {
        let a = a_map2.borrow();
        let b = b_map2.borrow();
        assert_eq!(a[&5].get(), 505, "prepended row 5 must restore by key");
        assert_eq!(a[&10].get(), 1010, "reordered row 10 must restore by key");
        assert_eq!(a[&20].get(), 2020, "reordered row 20 must restore by key");
        assert_eq!(b[&100].get(), 1001, "sibling ForKeyed row 100 must survive insert before");
        assert_eq!(b[&200].get(), 2002, "sibling ForKeyed row 200 must survive insert before");
    });
}

#[test]
fn view_macro_for_key_siblings_have_distinct_spanned_callsites() {
    fn mount_two_for_loops(extra_first: bool, first_out: KeptMap, second_out: KeptMap) -> AnyView {
        let xs = Signal::new(vec![1i32, 2]);
        let ys = Signal::new(vec![10i32, 20]);
        let extra = if extra_first {
            AnyView::new(view! {
                for z in vec![99i32, 100] key *z {
                    Text(move || z.get().to_string())
                }
            })
        } else {
            AnyView::empty()
        };
        AnyView::new(view! {
            Node {
                {extra}
                for x in xs key *x {
                    {
                        let id = x.get();
                        let s = Signal::new(id);
                        first_out.borrow_mut().insert(id, s);
                        Text(move || s.get().to_string())
                    }
                }
                for y in ys key *y {
                    {
                        let id = y.get();
                        let s = Signal::new(id);
                        second_out.borrow_mut().insert(id, s);
                        Text(move || s.get().to_string())
                    }
                }
            }
        })
    }

    let (f1, g1): (KeptMap, KeptMap) = Default::default();
    let (f1c, g1c) = (Rc::clone(&f1), Rc::clone(&g1));
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        mount_two_for_loops(false, Rc::clone(&f1c), Rc::clone(&g1c))
    });
    let _ = s1.reconcile(FrameId(1));
    let snap = s1.runtime().run(|| {
        f1.borrow()[&1].set(11);
        f1.borrow()[&2].set(22);
        g1.borrow()[&10].set(110);
        g1.borrow()[&20].set(220);
        s1.runtime().dump_all_state()
    });

    let (f2, g2): (KeptMap, KeptMap) = Default::default();
    let (f2c, g2c) = (Rc::clone(&f2), Rc::clone(&g2));
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        mount_two_for_loops(true, Rc::clone(&f2c), Rc::clone(&g2c))
    })
    .expect("snapshot");
    let _ = s2.reconcile(FrameId(1));
    s2.runtime().run(|| {
        assert_eq!(f2.borrow()[&1].get(), 11);
        assert_eq!(f2.borrow()[&2].get(), 22);
        assert_eq!(g2.borrow()[&10].get(), 110);
        assert_eq!(g2.borrow()[&20].get(), 220);
    });
}

#[test]
fn for_keyed_range_and_keep_alive_switch_preserve_keyed_state_across_sibling_insert() {
    #[inline(never)]
    fn mount_range(range: Signal<(u32, u32)>, out: KeptMap) -> AnyView {
        AnyView::new(ForKeyed::range(
            move || {
                let (s, e) = range.get();
                (s as usize)..(e as usize)
            },
            move |idx| {
                let sig = Signal::new(idx as i32);
                out.borrow_mut().insert(idx as i32, sig);
                Text(move || sig.get().to_string())
            },
        ))
    }

    #[inline(never)]
    fn mount_switch(tab: Signal<u32>, out: KeptMap) -> AnyView {
        AnyView::new(KeepAliveSwitch::new(tab, move |&k: &u32| {
            let sig = Signal::new(k as i32);
            out.borrow_mut().insert(k as i32, sig);
            Text(move || sig.get().to_string())
        }))
    }

    let r1: KeptMap = Rc::default();
    let sw1: KeptMap = Rc::default();
    type RangeSlot = Rc<RefCell<Option<Signal<(u32, u32)>>>>;
    let range_sig_slot: RangeSlot = Rc::default();
    let tab_sig_slot: Rc<RefCell<Option<Signal<u32>>>> = Rc::default();

    #[inline(never)]
    fn make_range_and_tab() -> (Signal<(u32, u32)>, Signal<u32>) {
        (Signal::new((2u32, 4u32)), Signal::new(0u32))
    }

    let (r1c, sw1c, rss, tss) = (
        Rc::clone(&r1),
        Rc::clone(&sw1),
        Rc::clone(&range_sig_slot),
        Rc::clone(&tab_sig_slot),
    );
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let (range, tab) = make_range_and_tab();
        *rss.borrow_mut() = Some(range);
        *tss.borrow_mut() = Some(tab);
        Node::new()
            .child(mount_range(range, Rc::clone(&r1c)))
            .child(mount_switch(tab, Rc::clone(&sw1c)))
    });
    let _ = s1.reconcile(FrameId(1));

    // Slide range backward to prepend index 1, and visit tab 2 -> tab 1 (out of numeric order).
    s1.runtime().run(|| {
        r1.borrow()[&2].set(200);
        r1.borrow()[&3].set(300);
        range_sig_slot.borrow().unwrap().set((1, 4));
        tab_sig_slot.borrow().unwrap().set(2);
    });
    let _ = s1.reconcile(FrameId(2));
    s1.runtime().run(|| {
        r1.borrow()[&1].set(100);
        sw1.borrow()[&2].set(222);
        tab_sig_slot.borrow().unwrap().set(1);
    });
    let _ = s1.reconcile(FrameId(3));
    let snap = s1.runtime().run(|| {
        sw1.borrow()[&1].set(111);
        s1.runtime().dump_all_state()
    });

    // Rebuild with extra ForKeyed::range + KeepAliveSwitch inserted BEFORE the surviving ones!
    let r2: KeptMap = Rc::default();
    let sw2: KeptMap = Rc::default();
    let (r2c, sw2c) = (Rc::clone(&r2), Rc::clone(&sw2));
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        let (range, tab) = make_range_and_tab();
        Node::new()
            .child(ForKeyed::range(0usize..2, |i| Text(i.to_string())))
            .child(KeepAliveSwitch::new(LocalSignal::new(9u32), |&k: &u32| {
                Text(k.to_string())
            }))
            .child(mount_range(range, Rc::clone(&r2c)))
            .child(mount_switch(tab, Rc::clone(&sw2c)))
    })
    .expect("snapshot");
    let _ = s2.reconcile(FrameId(1));

    s2.runtime().run(|| {
        assert_eq!(r2.borrow()[&1].get(), 100);
        assert_eq!(r2.borrow()[&2].get(), 200);
        assert_eq!(r2.borrow()[&3].get(), 300);
        assert_eq!(
            sw2.borrow()[&1].get(),
            111,
            "KeepAliveSwitch active tab 1 must restore by key even when mounted first after reload"
        );
    });
}

#[test]
fn scoped_theme_and_trait_wrappers_preserve_state_when_siblings_are_inserted_or_reordered() {
    #[inline(never)]
    fn themed_a(out: Kept) -> AnyView {
        AnyView::new(view! {
            ScopedTheme(theme: ThemeValues::default()) {
                {capture_signal(1, &out)}
            }
        })
    }

    struct LazyCapture(i32, Kept);
    impl View for LazyCapture {
        fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
            capture_signal(self.0, &self.1).mount(cx, target);
        }
    }

    #[inline(never)]
    fn themed_b(out: Kept) -> AnyView {
        AnyView::new(ScopedTheme::new(ThemeValues::default()).child(LazyCapture(2, out)))
    }

    #[inline(never)]
    fn trait_scoped(out: Kept) -> AnyView {
        AnyView::new(TraitValueScope::<PlatformOs, _>::new(
            PlatformOs::MacOs,
            LazyCapture(3, out),
        ))
    }

    #[inline(never)]
    fn trait_switched(out: Kept) -> AnyView {
        let o = Rc::clone(&out);
        AnyView::new(TraitSwitch::<PlatformOs>::new(
            vec![(
                PlatformOs::MacOs,
                ChildrenFn::new(move || AnyView::new(capture_signal(4, &o))),
            )],
            None,
        ))
    }

    #[inline(never)]
    fn platform_guarded(out: Kept) -> AnyView {
        let o = Rc::clone(&out);
        AnyView::new(PlatformOnly::new(
            Some(PlatformOs::MacOs),
            Some(HostToolkit::Skia),
            ChildrenFn::new(move || AnyView::new(capture_signal(5, &o))),
            None,
        ))
    }

    #[inline(never)]
    fn mount_provider<V: View>(children: V) -> TraitProvider<V> {
        let store = ReactiveTraitStore::new(TraitStore::new());
        store.set::<PlatformOs>(PlatformOs::MacOs);
        store.set::<HostToolkit>(HostToolkit::Skia);
        TraitProvider::new(store, children)
    }

    let (ta1, tb1, ts1, tw1, pg1): (Kept, Kept, Kept, Kept, Kept) = Default::default();
    let (ta1c, tb1c, ts1c, tw1c, pg1c) = (
        Rc::clone(&ta1),
        Rc::clone(&tb1),
        Rc::clone(&ts1),
        Rc::clone(&tw1),
        Rc::clone(&pg1),
    );
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        mount_provider(
            Node::new()
                .child(themed_a(Rc::clone(&ta1c)))
                .child(themed_b(Rc::clone(&tb1c)))
                .child(trait_scoped(Rc::clone(&ts1c)))
                .child(trait_switched(Rc::clone(&tw1c)))
                .child(platform_guarded(Rc::clone(&pg1c))),
        )
    });
    let _ = s1.reconcile(FrameId(1));
    let snap = s1.runtime().run(|| {
        ta1.borrow().unwrap().set(11);
        tb1.borrow().unwrap().set(22);
        ts1.borrow().unwrap().set(33);
        tw1.borrow().unwrap().set(44);
        pg1.borrow().unwrap().set(55);
        s1.runtime().dump_all_state()
    });

    // Rebuild with extra ScopedTheme + TraitScope inserted BEFORE and surviving siblings reordered.
    let (ta2, tb2, ts2, tw2, pg2): (Kept, Kept, Kept, Kept, Kept) = Default::default();
    let (ta2c, tb2c, ts2c, tw2c, pg2c) = (
        Rc::clone(&ta2),
        Rc::clone(&tb2),
        Rc::clone(&ts2),
        Rc::clone(&tw2),
        Rc::clone(&pg2),
    );
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        mount_provider(
            Node::new()
                .child(ScopedTheme::new(ThemeValues::default()).child(Text("inserted-theme")))
                .child(TraitScope::new(TraitOverrides::new(), Text("inserted-trait")))
                .child(platform_guarded(Rc::clone(&pg2c)))
                .child(trait_switched(Rc::clone(&tw2c)))
                .child(trait_scoped(Rc::clone(&ts2c)))
                .child(themed_b(Rc::clone(&tb2c)))
                .child(themed_a(Rc::clone(&ta2c))),
        )
    })
    .expect("snapshot");
    let _ = s2.reconcile(FrameId(1));

    s2.runtime().run(|| {
        assert_eq!(ta2.borrow().unwrap().get(), 11);
        assert_eq!(tb2.borrow().unwrap().get(), 22);
        assert_eq!(ts2.borrow().unwrap().get(), 33);
        assert_eq!(tw2.borrow().unwrap().get(), 44);
        assert_eq!(pg2.borrow().unwrap().get(), 55);
    });
}

#[test]
fn when_modifier_and_suspense_fallback_reuse_child_place_across_toggles_and_sibling_inserts() {
    #[inline(never)]
    fn attach_when(node: Node, on: LocalSignal<bool>, out: Kept) -> Node {
        node.when(on, move || CaptureSignalModifier {
            default: 7,
            out: Rc::clone(&out),
        })
    }

    #[inline(never)]
    fn attach_when_table(node: Node, on: LocalSignal<bool>, out: Kept) -> Node {
        node.when_table::<Interaction, _, _>(on, move || CaptureSignalModifier {
            default: 8,
            out: Rc::clone(&out),
        })
    }

    #[inline(never)]
    fn mount_suspense<V: View + 'static>(content: V, fb: Kept) -> AnyView {
        AnyView::new(SuspenseBoundary::new(content, move || capture_signal(9, &fb)))
    }

    let w1: Kept = Rc::default();
    let wt1: Kept = Rc::default();
    let fb1: Kept = Rc::default();
    let on_slot: Rc<RefCell<Option<LocalSignal<bool>>>> = Rc::default();
    let susp_slot: Rc<RefCell<Option<SuspenseContext>>> = Rc::default();

    let (w1c, wt1c, fb1c, os, ss) = (
        Rc::clone(&w1),
        Rc::clone(&wt1),
        Rc::clone(&fb1),
        Rc::clone(&on_slot),
        Rc::clone(&susp_slot),
    );
    let mut s1 = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let on = LocalSignal::new(false);
        *os.borrow_mut() = Some(on);
        let node = attach_when(Node::new(), on, Rc::clone(&w1c));
        let node = attach_when_table(node, on, Rc::clone(&wt1c));
        let ss_inner = Rc::clone(&ss);
        node.child(mount_suspense(
            MountFn(move || {
                *ss_inner.borrow_mut() = try_use_context::<SuspenseContext>();
            }),
            Rc::clone(&fb1c),
        ))
    });
    let _ = s1.reconcile(FrameId(1));

    // Toggle when/when_table off -> on -> off -> on, and suspend -> resolve -> suspend again!
    // ChildPlace must keep the exact same place on the 2nd activation as on Frame 0!
    let guard1 = s1.runtime().run(|| {
        on_slot.borrow().unwrap().set(true);
        susp_slot.borrow().as_ref().unwrap().suspend()
    });
    let _ = s1.reconcile(FrameId(2));
    s1.runtime().run(|| {
        on_slot.borrow().unwrap().set(false);
        drop(guard1);
    });
    let _ = s1.reconcile(FrameId(3));
    let _guard2 = s1.runtime().run(|| {
        on_slot.borrow().unwrap().set(true);
        susp_slot.borrow().as_ref().unwrap().suspend()
    });
    let _ = s1.reconcile(FrameId(4));
    let snap = s1.runtime().run(|| {
        w1.borrow().unwrap().set(707);
        wt1.borrow().unwrap().set(808);
        fb1.borrow().unwrap().set(909);
        s1.runtime().dump_all_state()
    });

    // Rebuild with an extra `.when(...)` inserted BEFORE and all 3 active immediately on Frame 0!
    let w2: Kept = Rc::default();
    let wt2: Kept = Rc::default();
    let fb2: Kept = Rc::default();
    let (w2c, wt2c, fb2c) = (Rc::clone(&w2), Rc::clone(&wt2), Rc::clone(&fb2));
    let mut s2 = ReactiveSurface::with_state_snapshot(SurfaceId::new(1, 0), &snap, move || {
        let on = LocalSignal::new(true);
        let node = Node::new().when(on, || CaptureSignalModifier {
            default: 99,
            out: Rc::default(),
        });
        let node = attach_when(node, on, Rc::clone(&w2c));
        let node = attach_when_table(node, on, Rc::clone(&wt2c));
        node.child(mount_suspense(
            MountFn(|| {
                if let Some(ctx) = try_use_context::<SuspenseContext>() {
                    let g = ctx.suspend();
                    nativeview_reactive::on_cleanup(move || drop(g));
                }
            }),
            Rc::clone(&fb2c),
        ))
    })
    .expect("snapshot");
    let _ = s2.reconcile(FrameId(1));

    s2.runtime().run(|| {
        assert_eq!(w2.borrow().unwrap().get(), 707);
        assert_eq!(wt2.borrow().unwrap().get(), 808);
        assert_eq!(fb2.borrow().unwrap().get(), 909);
    });
}

#[test]
fn when_modifier_and_keyed_range_steady_state_toggle_is_zero_alloc() {
    let on_slot: Rc<RefCell<Option<LocalSignal<bool>>>> = Rc::default();
    let range_slot: Rc<RefCell<Option<LocalSignal<std::ops::Range<usize>>>>> = Rc::default();
    let (os, rs) = (Rc::clone(&on_slot), Rc::clone(&range_slot));
    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let on = LocalSignal::new(false);
        let range = LocalSignal::new(0usize..2);
        *os.borrow_mut() = Some(on);
        *rs.borrow_mut() = Some(range);
        Node::new()
            .when(on, || NoopModifier)
            .child(ForKeyed::range(range, |_idx| Node::new()))
    });
    let _ = surface.reconcile(FrameId(1));

    // Warm up scope free_list, ChildPlace, and range row region capacity.
    let on = on_slot.borrow().unwrap();
    let range = range_slot.borrow().unwrap();
    for frame in 2..=6 {
        surface.runtime().run(|| on.set(frame % 2 == 0));
        let _ = surface.reconcile(FrameId(frame));
    }
    surface.runtime().run(|| range.set(0..3));
    let _ = surface.reconcile(FrameId(7));
    surface.runtime().run(|| range.set(0..2));
    let _ = surface.reconcile(FrameId(8));

    let (_res, allocs) = count_allocs(|| {
        for frame in 9..=20 {
            surface.runtime().run(|| on.set(frame % 2 == 1));
            let _ = surface.reconcile(FrameId(frame));
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state WhenModifier ChildPlace toggling must be 0-alloc, got {allocs}"
    );
}
