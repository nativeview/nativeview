//! Integration tests for `KeepAliveSwitch` in `nativeview-view`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{FrameId, MemoryPressureLevel, SurfaceId};
use nativeview_reactive::{create_effect, on_cleanup, Signal};
use nativeview_tables::tables::{Accessibility, Display, Layout, TextContent, Visibility, Visual};
use nativeview_tables::TestIdExt;
use nativeview_view::prelude::*;
use nativeview_view::{KeepAlive, MemoryPressurePolicy, RetainPolicy, SuspendedHideMode};

fn wrapper_of(surface: &ReactiveSurface, test_id: &str) -> nativeview_store::NodeId {
    let inner = surface.store().find_by_test_id(test_id).expect("tab mounted");
    surface.store().parent(inner).expect("tab wrapper")
}

#[test]
fn keep_alive_switch_preserves_state_suspends_effects_and_respects_policies() {
    let tab_sig = Rc::new(RefCell::new(None::<Signal<u32>>));
    let ext_sig = Rc::new(RefCell::new(None::<Signal<u32>>));
    let tab0_runs = Rc::new(Cell::new(0u32));
    let mounts = Rc::new(Cell::new(0u32));
    let disposes = Rc::new(Cell::new(0u32));
    let states: super::RowStateLog = Rc::new(RefCell::new(Vec::new()));

    let ts = Rc::clone(&tab_sig);
    let es = Rc::clone(&ext_sig);
    let r0 = Rc::clone(&tab0_runs);
    let m = Rc::clone(&mounts);
    let d = Rc::clone(&disposes);
    let st = Rc::clone(&states);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let tab = Signal::new(0u32);
        let ext = Signal::new(1u32);
        *ts.borrow_mut() = Some(tab);
        *es.borrow_mut() = Some(ext);
        let r0 = Rc::clone(&r0);
        let m = Rc::clone(&m);
        let d = Rc::clone(&d);
        let st = Rc::clone(&st);
        Node::new().child(
            KeepAliveSwitch::new(tab, move |&k: &u32| {
                m.set(m.get() + 1);
                let local = Signal::new(0i32);
                st.borrow_mut().push((k, local));
                if k == 0 {
                    let r0 = Rc::clone(&r0);
                    create_effect(move || {
                        let _ = ext.get();
                        r0.set(r0.get() + 1);
                    });
                }
                let d2 = Rc::clone(&d);
                on_cleanup(move || d2.set(d2.get() + 1));
                Node::new()
                    .test_id(format!("tab-{k}"))
                    .child(Text(move || format!("T{k}:{}", local.get())))
            })
            .retain(
                RetainPolicy::new(1)
                    .max_snapshots(8)
                    .memory_pressure(MemoryPressurePolicy::EvictAllOnAny),
            )
            .keep_alive_for(|&k| match k {
                0 => KeepAlive::Pin,
                99 => KeepAlive::Unmount,
                _ => KeepAlive::Inherit,
            }),
        )
    });
    surface.reconcile(FrameId(1));
    assert_eq!(mounts.get(), 1);
    assert_eq!(tab0_runs.get(), 1);

    let tab = tab_sig.borrow().unwrap();
    let ext = ext_sig.borrow().unwrap();

    // Mutate tab 0 state and switch to tab 1.
    surface.run_in_runtime(|| {
        states.borrow()[0].1.set(77);
        tab.set(1);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(mounts.get(), 2);
    assert_eq!(disposes.get(), 0);

    // Tab 0 wrapper must be display: none and aria-hidden.
    let w0 = wrapper_of(&surface, "tab-0");
    assert_eq!(
        surface.store().try_row::<Layout>(w0).map(|l| l.display()),
        Some(Display::None)
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(w0).map(|a| a.hidden()),
        Some(true)
    );

    // Mutating ext while tab 0 is hidden must not run tab 0's effect.
    surface.run_in_runtime(|| ext.set(2));
    surface.reconcile(FrameId(3));
    assert_eq!(tab0_runs.get(), 1);

    // Switch to tab 99 (KeepAlive::Unmount), then to tab 2: tab 99 disposes immediately,
    // tab 1 stays hidden (max_hidden=1), tab 0 is pinned so neither tab 0 nor tab 1 evicts.
    surface.run_in_runtime(|| {
        let s1 = states.borrow().iter().find(|(k, _)| *k == 1).unwrap().1;
        s1.set(111);
        tab.set(99);
    });
    surface.reconcile(FrameId(4));
    surface.run_in_runtime(|| tab.set(2));
    surface.reconcile(FrameId(5));
    assert_eq!(disposes.get(), 1, "tab 99 (KeepAlive::Unmount) must dispose immediately");

    // Memory pressure evicts unpinned tab 1 (saving snapshot), leaving pinned tab 0 alive.
    surface.notify_memory_pressure(MemoryPressureLevel::Moderate);
    surface.reconcile(FrameId(6));
    assert_eq!(disposes.get(), 2, "memory pressure evicts unpinned tab 1");
    assert!(surface.store().find_by_test_id("tab-0").is_some(), "pinned tab 0 survives");

    // Switching back to tab 0 resumes without remount and coalesces effect once.
    surface.run_in_runtime(|| tab.set(0));
    surface.reconcile(FrameId(7));
    assert_eq!(tab0_runs.get(), 2);
    let tab0_node = surface.store().find_by_test_id("tab-0").unwrap();
    let txt0 = surface.store().children(tab0_node)[0];
    assert_eq!(surface.store().try_row::<TextContent>(txt0).unwrap().text(), "T0:77");

    // Switching back to evicted tab 1 remounts and restores its StateSlab snapshot (111).
    surface.run_in_runtime(|| tab.set(1));
    surface.reconcile(FrameId(8));
    let tab1_node = surface.store().find_by_test_id("tab-1").unwrap();
    let txt1 = surface.store().children(tab1_node)[0];
    assert_eq!(surface.store().try_row::<TextContent>(txt1).unwrap().text(), "T1:111");
}

#[test]
fn keep_alive_switch_visibility_hidden_mode() {
    let tab_sig = Rc::new(RefCell::new(None::<Signal<u32>>));
    let ts = Rc::clone(&tab_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let tab = Signal::new(0u32);
        *ts.borrow_mut() = Some(tab);
        Node::new().child(
            KeepAliveSwitch::new(tab, |&k: &u32| Node::new().test_id(format!("vtab-{k}")))
                .hide_mode(SuspendedHideMode::VisibilityHidden),
        )
    });
    surface.reconcile(FrameId(1));
    let tab = tab_sig.borrow().unwrap();
    surface.run_in_runtime(|| tab.set(1));
    surface.reconcile(FrameId(2));

    let w0 = wrapper_of(&surface, "vtab-0");
    assert_eq!(
        surface.store().try_row::<Visual>(w0).map(|v| v.visibility()),
        Some(Visibility::Hidden)
    );
    assert_eq!(
        surface.store().try_row::<Accessibility>(w0).map(|a| a.hidden()),
        Some(true)
    );
}

/// The view that goes makes room for the one that comes. If both existed at once, a large page
/// would need twice its memory on every change.
#[test]
fn what_is_not_kept_is_gone_before_the_next_view_is_built() {
    for (max_hidden, alive_while_built) in [(0, [1, 1, 1, 1]), (1, [1, 2, 2, 2])] {
        let tab_sig = Rc::new(Cell::new(None::<Signal<u32>>));
        let alive = Rc::new(Cell::new(0u32));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (ts, al, sn) = (Rc::clone(&tab_sig), Rc::clone(&alive), Rc::clone(&seen));
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let tab = Signal::new(0u32);
            ts.set(Some(tab));
            let (al, sn) = (Rc::clone(&al), Rc::clone(&sn));
            Node::new().child(
                KeepAliveSwitch::new(tab, move |&k: &u32| {
                    al.set(al.get() + 1);
                    sn.borrow_mut().push(al.get());
                    let al = Rc::clone(&al);
                    on_cleanup(move || al.set(al.get() - 1));
                    Node::new().test_id(format!("tab-{k}"))
                })
                .retain(RetainPolicy::new(max_hidden)),
            )
        });
        surface.reconcile(FrameId(1));
        let tab = tab_sig.get().unwrap();
        for next in 1..4u32 {
            surface.run_in_runtime(|| tab.set(next));
            surface.reconcile(FrameId(u64::from(next) + 1));
            assert!(surface.store().find_by_test_id(&format!("tab-{next}")).is_some());
        }
        assert_eq!(*seen.borrow(), alive_while_built, "{max_hidden} kept");
    }
}

/// A view that comes back is not one of the kept ones any more, so it is not evicted to make room
/// for the view that goes.
#[test]
fn a_view_that_returns_is_not_evicted_by_the_one_that_goes() {
    let tab_sig = Rc::new(Cell::new(None::<Signal<u32>>));
    let mounts = Rc::new(Cell::new(0u32));
    let (ts, m) = (Rc::clone(&tab_sig), Rc::clone(&mounts));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let tab = Signal::new(0u32);
        ts.set(Some(tab));
        let m = Rc::clone(&m);
        Node::new().child(
            KeepAliveSwitch::new(tab, move |&k: &u32| {
                m.set(m.get() + 1);
                Node::new().test_id(format!("tab-{k}"))
            })
            .retain(RetainPolicy::new(1)),
        )
    });
    surface.reconcile(FrameId(1));
    let tab = tab_sig.get().unwrap();
    for (frame, next) in [1u32, 0, 1, 0].into_iter().enumerate() {
        surface.run_in_runtime(|| tab.set(next));
        surface.reconcile(FrameId(frame as u64 + 2));
    }
    assert_eq!(mounts.get(), 2, "each view is built once");
}
