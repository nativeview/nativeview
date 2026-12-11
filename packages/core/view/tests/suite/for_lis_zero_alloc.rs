//! `CountingAlloc` zero-allocation, zero-`Vec`-clone, and LIS minimal-move reconciliation tests
//! for [`For`] and [`ForKeyed`].

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::LocalSignal;
use nativeview_store::Length;
use nativeview_tables::tables::Layout;
use nativeview_test_support::count_allocs;
use nativeview_view::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct RowItem {
    id: u32,
    width: u32,
}

#[test]
fn for_1000_item_single_field_update_is_zero_alloc() {
    let items_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<RowItem>>>));
    let list_h = Rc::new(RefCell::new(None::<NodeRef>));
    let ih = Rc::clone(&items_h);
    let lh = Rc::clone(&list_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let initial: Vec<RowItem> = (0..1_000)
            .map(|i| RowItem {
                id: i,
                width: 40 + (i % 10),
            })
            .collect();
        let items = LocalSignal::new(initial);
        let list_ref = use_node_ref();
        *ih.borrow_mut() = Some(items);
        *lh.borrow_mut() = Some(list_ref);

        Node::new().node_ref(list_ref).child(For::from_signal(
            items.read_only(),
            |it| it.id,
            |row_sig| Node::new().width(move || Length::points(row_sig.get().width as f32)),
        ))
    });

    // Initial mount + 1 warmup update so `ChangeSet`, `FxHashMap`, and scratch buffers are warm.
    surface.reconcile(FrameId(1));
    let items_sig = items_h.borrow().expect("items signal");
    surface.run_in_runtime(|| {
        items_sig.with_mut(|v| v[500].width = 120);
    });
    surface.reconcile(FrameId(2));

    // Steady-state 1,000-item single-field mutation: strictly 0 heap allocations!
    let (_, probe_allocs) = count_allocs(|| std::hint::black_box(Box::new(0u8)));
    assert!(
        probe_allocs >= 1,
        "CountingAlloc positive control must observe heap allocation"
    );
    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            items_sig.with_mut(|v| v[500].width = 250);
        });
        surface.reconcile(FrameId(3));
    });
    assert_eq!(
        allocs, 0,
        "1,000-item For single-item update must allocate 0 bytes (0 Vec clone, 0 FxHashMap growth)"
    );

    let list_node = surface
        .run_in_runtime(|| list_h.borrow().expect("ref").get())
        .expect("mounted");
    let children = surface.store().children(list_node);
    assert_eq!(children.len(), 1_000);
    assert_eq!(
        surface.store().row::<Layout>(children[500]).width(),
        Length::points(250.0)
    );
}

#[test]
fn for_10k_item_signal_single_edit_does_zero_vec_clone() {
    static ITEM_CLONES: AtomicUsize = AtomicUsize::new(0);

    #[derive(PartialEq, Eq)]
    struct TrackedItem {
        id: u32,
        width: u32,
    }

    impl Clone for TrackedItem {
        fn clone(&self) -> Self {
            ITEM_CLONES.fetch_add(1, Ordering::Relaxed);
            Self {
                id: self.id,
                width: self.width,
            }
        }
    }

    let items_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<TrackedItem>>>));
    let ih = Rc::clone(&items_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let initial: Vec<TrackedItem> = (0..10_000)
            .map(|i| TrackedItem { id: i, width: 32 })
            .collect();
        let items = LocalSignal::new(initial);
        *ih.borrow_mut() = Some(items);

        Node::new().child(For::new(
            items,
            |it| it.id,
            |row_sig| Node::new().width(move || Length::points(row_sig.with(|r| r.width) as f32)),
        ))
    });

    surface.reconcile(FrameId(1));
    let items_sig = items_h.borrow().expect("items signal");

    // Mutate 1 of 10,000 items in place and verify ONLY that 1 item is cloned (zero Vec clone!).
    ITEM_CLONES.store(0, Ordering::Relaxed);
    surface.run_in_runtime(|| {
        items_sig.with_mut(|v| v[7_777].width = 400);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        ITEM_CLONES.load(Ordering::Relaxed),
        1,
        "reconciling 10k-item Signal<Vec<T>> with 1 changed item must clone ONLY the 1 changed item"
    );
}

#[test]
fn for_lis_append_reorder_remove_and_zero_alloc_steady_state() {
    let items_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<(u32, u32)>>>));
    let list_h = Rc::new(RefCell::new(None::<NodeRef>));
    let mounts = Rc::new(RefCell::new(0usize));
    let ih = Rc::clone(&items_h);
    let lh = Rc::clone(&list_h);
    let mh = Rc::clone(&mounts);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(vec![(1u32, 10u32), (2, 20), (3, 30), (4, 40)]);
        let list_ref = use_node_ref();
        *ih.borrow_mut() = Some(items);
        *lh.borrow_mut() = Some(list_ref);
        let mh = Rc::clone(&mh);

        Node::new().node_ref(list_ref).child(For::from_signal(
            items.read_only(),
            |&(id, _)| id,
            move |row_sig| {
                *mh.borrow_mut() += 1;
                Node::new().width(move || Length::points(row_sig.get().1 as f32))
            },
        ))
    });

    surface.reconcile(FrameId(1));
    assert_eq!(*mounts.borrow(), 4);
    let items_sig = items_h.borrow().expect("items signal");
    let list_node = surface
        .run_in_runtime(|| list_h.borrow().expect("ref").get())
        .expect("mounted");

    let widths = |s: &ReactiveSurface| -> Vec<f32> {
        s.store()
            .children(list_node)
            .iter()
            .map(|&cid| s.store().row::<Layout>(cid).width().value())
            .collect()
    };
    assert_eq!(widths(&surface), vec![10.0, 20.0, 30.0, 40.0]);

    // 1. Pure append fast path: existing 4 rows not remounted, 2 new rows mounted.
    surface.run_in_runtime(|| {
        items_sig.with_mut(|v| {
            v.push((5, 50));
            v.push((6, 60));
        });
    });
    surface.reconcile(FrameId(2));
    assert_eq!(*mounts.borrow(), 6);
    assert_eq!(widths(&surface), vec![10.0, 20.0, 30.0, 40.0, 50.0, 60.0]);

    // 2. Single-move reorder (move last to front) + warm up LIS scratch.
    surface.run_in_runtime(|| {
        items_sig.with_mut(|v| {
            let last = v.pop().expect("non-empty");
            v.insert(0, last);
        });
    });
    surface.reconcile(FrameId(3));
    assert_eq!(*mounts.borrow(), 6, "reorder must mount 0 new rows");
    assert_eq!(widths(&surface), vec![60.0, 10.0, 20.0, 30.0, 40.0, 50.0]);

    // 3. Steady-state reorder (reverse) must be strictly 0 heap allocations!
    let (_, probe_allocs) = count_allocs(|| std::hint::black_box(Box::new(0u8)));
    assert!(
        probe_allocs >= 1,
        "CountingAlloc positive control must observe heap allocation"
    );
    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            items_sig.with_mut(|v| v.reverse());
        });
        surface.reconcile(FrameId(4));
    });
    assert_eq!(allocs, 0, "steady-state LIS reorder must allocate 0 bytes");
    assert_eq!(*mounts.borrow(), 6);
    assert_eq!(widths(&surface), vec![50.0, 40.0, 30.0, 20.0, 10.0, 60.0]);

    // 4. Removal of middle item preserves remaining rows without remount.
    surface.run_in_runtime(|| {
        items_sig.with_mut(|v| {
            v.remove(2); // removes id=3 (width 30)
        });
    });
    surface.reconcile(FrameId(5));
    assert_eq!(*mounts.borrow(), 6);
    assert_eq!(widths(&surface), vec![50.0, 40.0, 20.0, 10.0, 60.0]);
}
