//! Zero-allocation regression guards proving that `AccessKitTreeBridge::sync_changes` performs
//! **0** heap allocations when inactive AND **0** heap allocations on `Visual::opacity`-only
//! 120 Hz `COMPOSITE` animation frames (with positive `CountingAlloc` probe).

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_accessibility::{A11yGeometryProvider, AccessKitTreeBridge};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, Visual};

use nativeview_test_support::{AllocStats, measure_process_allocs};
nativeview_test_support::install_counting_allocator!();

static SERIAL_TEST: Mutex<()> = Mutex::new(());

struct DummyGeo;
impl A11yGeometryProvider for DummyGeo {
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        Some(LayoutRect {
            x: 0.0,
            y: (id.index() as f32) * 20.0,
            width: 240.0,
            height: 20.0,
        })
    }
}

#[test]
fn counting_alloc_positive_probe() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let ((), AllocStats { allocs, .. }) = measure_process_allocs(|| {
        let v: Vec<u8> = black_box(vec![7u8; 64]);
        black_box(v);
    });
    assert!(allocs >= 1, "CountingAlloc must observe real heap allocations, got {allocs}");
}

#[test]
fn inactive_and_composite_only_frames_allocate_zero_times() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let target = {
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(200);
        for i in 0..200usize {
            let n = tx.create();
            tx.edit::<Accessibility>(n)
                .role(Some(AriaRole::Button))
                .label(&format!("Btn {i}"));
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
        children[10]
    };

    let geo = DummyGeo;
    let mut inactive = AccessKitTreeBridge::new();
    let ((), AllocStats { allocs: inactive_allocs, .. }) = measure_process_allocs(|| {
        for _ in 0..32 {
            assert!(inactive.sync_changes(&store, &changes, &geo, "Demo", false).is_none());
        }
    });
    assert_eq!(inactive_allocs, 0, "inactive bridge must perform 0 heap allocations");

    // Warm up active bridge + Visual row + ChangeSet buffers.
    let mut active = AccessKitTreeBridge::new();
    active.activate();
    let _ = active.build_full_tree_update(&store, &geo, "Demo");
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(target).opacity(0.9);
        tx.commit_into(&mut changes);
    }
    assert!(active.sync_changes(&store, &changes, &geo, "Demo", false).is_none());

    let ((), AllocStats { allocs: composite_allocs, .. }) = measure_process_allocs(|| {
        for step in 1..=32u32 {
            let mut tx = store.tx();
            tx.edit::<Visual>(target).opacity(0.5 + (step as f32) * 0.01);
            tx.commit_into(&mut changes);
            assert!(active.sync_changes(&store, &changes, &geo, "Demo", false).is_none());
        }
    });
    assert_eq!(
        composite_allocs, 0,
        "32x Visual::opacity-only frames must perform 0 heap allocations on active AccessKitTreeBridge"
    );
}
