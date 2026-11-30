//! `SceneDelta::record` allocates nothing once capacities warm, on every `box_kinds` path:
//! relayouts that keep every kind, responsive-epoch frames that flip every leaf (the `Responsive`
//! row-owner pass), and commits touching rows. Layout runs outside the measured window (Taffy's
//! flexbox pass allocates its per-container item vectors upstream).

use std::hint::black_box;

use nve_abi::{NVE_BOX_KIND_BOX, NVE_BOX_KIND_NONE};
use nve_layout::{DynLayoutEngine, LaidOutScene, TaffyStoreLayout};
use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_tables::tables::{register_core_tables, Display, Layout};
use nve_test_support::count_allocs;

use super::SceneDelta;

#[allow(dead_code)]
#[path = "../tests/box_kinds_tree/fill.rs"]
mod fill;
use fill::{fill, viewport, Gate, NARROW, WIDE};

nve_test_support::install_counting_allocator!();

struct Fixture {
    store: NodeStore,
    scene: LaidOutScene<DynLayoutEngine>,
    delta: SceneDelta,
    /// The last commit's changes.
    changes: ChangeSet,
    /// A frame without a commit (resizes).
    no_changes: ChangeSet,
    leaf: NodeId,
}

impl Fixture {
    fn new(gate: Gate) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let leaf = {
            let mut tx = store.tx();
            let leaf = fill(&mut tx, 20, 50, gate);
            tx.commit_into(&mut changes);
            leaf
        };
        let mut scene = LaidOutScene::new(Box::new(TaffyStoreLayout::new()) as DynLayoutEngine);
        scene.set_viewport(viewport(NARROW));
        let _ = scene.commit_frame(&store, &changes);
        let mut delta = SceneDelta::default();
        delta.record(&store, &changes, &scene, true);
        Self { store, scene, delta, changes, no_changes: ChangeSet::default(), leaf }
    }

    /// Lays out at `width` (unmeasured), then returns the allocations of recording the frame.
    fn resize_allocs(&mut self, width: f32) -> usize {
        self.scene.set_viewport(viewport(width));
        assert!(self.scene.recompute_layout(&self.store), "the resize relayouts");
        let (store, scene, changes) = (&self.store, &self.scene, &self.no_changes);
        count_allocs(|| self.delta.record(store, changes, scene, true)).1
    }

    /// Commits a `display` toggle of the first leaf (unmeasured), then returns the allocations
    /// of recording the frame.
    fn touch_allocs(&mut self, display: Display) -> usize {
        {
            let mut tx = self.store.tx();
            tx.edit::<Layout>(self.leaf).display(display);
            tx.commit_into(&mut self.changes);
        }
        let laid_out = self.scene.commit_frame(&self.store, &self.changes).layout_ran;
        let (store, scene, changes) = (&self.store, &self.scene, &self.changes);
        count_allocs(|| self.delta.record(store, changes, scene, laid_out)).1
    }

    fn kind(&self) -> u8 {
        self.delta.box_kinds[self.leaf.index()]
    }
}

#[test]
fn record_is_allocation_free_on_every_box_kind_path() {
    let (_, probe) = count_allocs(|| black_box(Vec::<u64>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations on this thread");

    for gate in [Gate::None, Gate::Stable, Gate::Flip] {
        let mut f = Fixture::new(gate);
        for _ in 0..3 {
            f.resize_allocs(WIDE);
            f.resize_allocs(NARROW);
            f.touch_allocs(Display::None);
            f.touch_allocs(Display::Flex);
        }
        let mut allocs = 0;
        for _ in 0..4 {
            allocs += f.resize_allocs(WIDE);
            let wide = if gate == Gate::Flip { NVE_BOX_KIND_NONE } else { NVE_BOX_KIND_BOX };
            assert_eq!(f.kind(), wide, "{gate:?}");
            if gate == Gate::Flip {
                assert!(f.delta.dirty.len() >= 1000, "{gate:?}: every leaf flipped: {}", f.delta.dirty.len());
            }
            allocs += f.resize_allocs(NARROW);
            assert_eq!(f.kind(), NVE_BOX_KIND_BOX, "{gate:?}");
            allocs += f.touch_allocs(Display::None);
            assert_eq!(f.kind(), NVE_BOX_KIND_NONE, "{gate:?}");
            allocs += f.touch_allocs(Display::Flex);
            assert_eq!(f.kind(), NVE_BOX_KIND_BOX, "{gate:?}");
        }
        assert_eq!(allocs, 0, "{gate:?}: SceneDelta::record allocated");
    }
}
