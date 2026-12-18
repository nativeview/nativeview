//! `CountingAlloc` zero-allocation hot-path guards for retained `For`, `ForKeyed`, and
//! `KeepAliveSwitch`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_test_support::count_allocs;
use nativeview_view::prelude::*;
use nativeview_view::{MemoryPressurePolicy, RetainPolicy};

#[test]
fn for_retain_hide_and_reshow_steady_state_is_zero_alloc() {
    let all: Vec<u32> = (0..64).collect();
    let half: Vec<u32> = (0..64).filter(|i| i % 2 == 0).collect();

    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let ls = Rc::clone(&list_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new((0..64u32).collect::<Vec<_>>());
        *ls.borrow_mut() = Some(items);
        Node::new().child(
            For::from_signal(items, |id| *id, |_sig| Node::new()).retain(
                RetainPolicy::new(64)
                    .max_snapshots(0)
                    .memory_pressure(MemoryPressurePolicy::Ignore),
            ),
        )
    });

    // Warm up initial mount + one full hide/show cycle so scratch & pool buffers reach capacity.
    surface.reconcile(FrameId(1));
    let items = list_sig.borrow().unwrap();
    for (frame, next) in [(2u64, &half), (3, &all), (4, &half), (5, &all)] {
        surface.run_in_runtime(|| {
            items.with_mut(|v| {
                v.clear();
                v.extend_from_slice(next);
            });
        });
        surface.reconcile(FrameId(frame));
    }

    // Steady-state hide (64 -> 32) must perform 0 heap allocations.
    let (_, hide_allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            items.with_mut(|v| {
                v.clear();
                v.extend_from_slice(&half);
            });
        });
        let _ = surface.reconcile(FrameId(6));
    });
    assert_eq!(
        hide_allocs, 0,
        "steady-state For::retain hide must be 0-alloc, got {hide_allocs}"
    );

    // Steady-state re-show (32 -> 64) must perform 0 heap allocations.
    let (_, show_allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            items.with_mut(|v| {
                v.clear();
                v.extend_from_slice(&all);
            });
        });
        let _ = surface.reconcile(FrameId(7));
    });
    assert_eq!(
        show_allocs, 0,
        "steady-state For::retain re-show must be 0-alloc, got {show_allocs}"
    );
}

#[test]
fn for_keyed_retain_hide_and_reshow_steady_state_is_zero_alloc() {
    let all: Vec<u32> = (0..64).collect();
    let filtered: Vec<u32> = (0..64).filter(|i| i % 3 == 0).collect();

    let list_sig = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let ls = Rc::clone(&list_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new((0..64u32).collect::<Vec<_>>());
        *ls.borrow_mut() = Some(items);
        Node::new().child(
            ForKeyed::from_signal(items, |_id| Node::new()).retain(
                RetainPolicy::new(64)
                    .max_snapshots(0)
                    .memory_pressure(MemoryPressurePolicy::Ignore),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let items = list_sig.borrow().unwrap();
    for (frame, next) in [(2u64, &filtered), (3, &all), (4, &filtered), (5, &all)] {
        surface.run_in_runtime(|| {
            items.with_mut(|v| {
                v.clear();
                v.extend_from_slice(next);
            });
        });
        surface.reconcile(FrameId(frame));
    }

    let (_, show_allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            items.with_mut(|v| {
                v.clear();
                v.extend_from_slice(&filtered);
            });
        });
        let _ = surface.reconcile(FrameId(6));
        surface.run_in_runtime(|| {
            items.with_mut(|v| {
                v.clear();
                v.extend_from_slice(&all);
            });
        });
        let _ = surface.reconcile(FrameId(7));
    });
    assert_eq!(
        show_allocs, 0,
        "steady-state ForKeyed::retain hide+reshow must be 0-alloc, got {show_allocs}"
    );
}

#[test]
fn keep_alive_switch_steady_state_toggle_is_zero_alloc() {
    let tab_sig = Rc::new(RefCell::new(None::<Signal<u32>>));
    let ts = Rc::clone(&tab_sig);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let tab = Signal::new(0u32);
        *ts.borrow_mut() = Some(tab);
        Node::new().child(
            KeepAliveSwitch::new(tab, |&_k: &u32| Node::new()).retain(
                RetainPolicy::new(4)
                    .max_snapshots(0)
                    .memory_pressure(MemoryPressurePolicy::Ignore),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let tab = tab_sig.borrow().unwrap();
    for (frame, next) in [(2u64, 1u32), (3, 0), (4, 1), (5, 0)] {
        surface.run_in_runtime(|| tab.set(next));
        surface.reconcile(FrameId(frame));
    }

    let (_, toggle_allocs) = count_allocs(|| {
        surface.run_in_runtime(|| tab.set(1));
        let _ = surface.reconcile(FrameId(6));
        surface.run_in_runtime(|| tab.set(0));
        let _ = surface.reconcile(FrameId(7));
    });
    assert_eq!(
        toggle_allocs, 0,
        "steady-state KeepAliveSwitch toggle must be 0-alloc, got {toggle_allocs}"
    );
}

#[test]
fn for_keyed_250_card_filter_toggle_zero_alloc_with_retain_vs_without() {
    use nativeview_abi::ColorRgba;
    use nativeview_style::TypedStyle;

    const TOTAL: u32 = 250;
    let all: Vec<u32> = (0..TOTAL).collect();
    let filtered: Vec<u32> = (0..TOTAL).filter(|i| i % 4 == 0).collect();

    let build_card = |id: u32| {
        Node::new()
            .style(
                TypedStyle::col()
                    .padding(12.0)
                    .gap(4.0)
                    .bg(ColorRgba::rgb(0x1e, 0x29, 0x3b)),
            )
            .child(Text(format!("Project {id}")))
            .child(Text("Catalog description"))
            .child(Node::new().child(Text("tag")))
    };

    // Without retention
    let sig_plain = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let sp = Rc::clone(&sig_plain);
    let mut plain = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new((0..TOTAL).collect::<Vec<_>>());
        *sp.borrow_mut() = Some(items);
        Node::new().child(ForKeyed::from_signal(items, build_card))
    });
    plain.reconcile(FrameId(1));
    let items_plain = sig_plain.borrow().unwrap();
    let (_, plain_allocs) = count_allocs(|| {
        plain.run_in_runtime(|| {
            items_plain.with_mut(|v| {
                v.clear();
                v.extend_from_slice(&filtered);
            });
        });
        let _ = plain.reconcile(FrameId(2));
        plain.run_in_runtime(|| {
            items_plain.with_mut(|v| {
                v.clear();
                v.extend_from_slice(&all);
            });
        });
        let _ = plain.reconcile(FrameId(3));
    });

    // With retention
    let sig_ret = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let sr = Rc::clone(&sig_ret);
    let mut retained = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new((0..TOTAL).collect::<Vec<_>>());
        *sr.borrow_mut() = Some(items);
        Node::new().child(ForKeyed::from_signal(items, build_card).retain(
            RetainPolicy::new(TOTAL as usize)
                .max_snapshots(0)
                .memory_pressure(MemoryPressurePolicy::Ignore),
        ))
    });
    retained.reconcile(FrameId(1));
    let items_ret = sig_ret.borrow().unwrap();
    for (frame, next) in [(2u64, &filtered), (3, &all), (4, &filtered), (5, &all)] {
        retained.run_in_runtime(|| {
            items_ret.with_mut(|v| {
                v.clear();
                v.extend_from_slice(next);
            });
        });
        retained.reconcile(FrameId(frame));
    }
    let (_, ret_allocs) = count_allocs(|| {
        retained.run_in_runtime(|| {
            items_ret.with_mut(|v| {
                v.clear();
                v.extend_from_slice(&filtered);
            });
        });
        let _ = retained.reconcile(FrameId(6));
        retained.run_in_runtime(|| {
            items_ret.with_mut(|v| {
                v.clear();
                v.extend_from_slice(&all);
            });
        });
        let _ = retained.reconcile(FrameId(7));
    });

    eprintln!("250-card filter toggle allocs: without_retain={plain_allocs}, with_retain={ret_allocs}");
    assert!(plain_allocs > 500, "expected unretained toggle to allocate heavily, got {plain_allocs}");
    assert_eq!(ret_allocs, 0, "retained toggle must perform 0 heap allocations");
}
