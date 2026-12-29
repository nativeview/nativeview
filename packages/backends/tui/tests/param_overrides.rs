//! Integration and `CountingAlloc` tests verifying [`TuiPainter::param_overrides`] exposes live
//! parameter overrides during `commit` and `advance_animations`, updates incrementally, and
//! restores authored state on settle.

use std::hint::black_box;
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, NodeId, NvParamOverride};
use nativeview_backend_tui::{CellAttrs, TuiBackend, TuiPainter, TuiTableSystem};
use nativeview_compositor::{CompositorFrameHook, CompositorTableSystem, TargetsOf};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{register_core_tables, Layout};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[derive(NvTable)]
#[nv_table(name = "nv.test.tui.param_probe", storage = "sparse")]
#[allow(dead_code)]
struct TuiParamProbe {
    #[effect(paint)]
    authored: f32,
}

struct TuiProbePlugin(Arc<Mutex<Vec<f32>>>);

impl CompositorTableSystem for TuiProbePlugin {
    fn slot(&self) -> TableSlot {
        TuiParamProbe::slot()
    }
}

impl TuiTableSystem for TuiProbePlugin {
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let authored = store
            .try_row::<TuiParamProbe>(node)
            .map_or(0.0, |r| r.authored());
        let val = painter
            .param_overrides()
            .first()
            .map_or(authored, |ov| ov.values[0]);
        self.0.lock().expect("lock").push(val);
        let label = if val >= 5.0 { "HI" } else if val >= 2.0 { "MD" } else { "LO" };
        painter.draw_text(0, 0, label, ColorRgba::WHITE, CellAttrs::NONE);
        true
    }
}

struct TuiParamHook {
    overrides: Arc<Mutex<Vec<NvParamOverride>>>,
    dirty: Arc<Mutex<Vec<NodeId>>>,
}

impl CompositorFrameHook for TuiParamHook {
    fn register_tables(&self) {}
    fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
    fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
    fn advance(&mut self, _: f32) -> bool { false }
    fn advance_collecting(&mut self, _: f32, _: &mut Vec<NodeId>, _: &mut Vec<NodeId>) -> bool {
        !self.dirty.lock().expect("lock").is_empty()
    }
    fn needs_next_frame(&self) -> bool { false }
    fn set_reduce_animations(&mut self, _: bool) -> bool { false }
    fn has_param_overrides(&self) -> bool {
        !self.overrides.lock().expect("lock").is_empty()
    }
    fn collect_all_param_overrides(&self, out: &mut Vec<NvParamOverride>) {
        out.extend_from_slice(&self.overrides.lock().expect("lock"));
    }
    fn take_param_dirty(&mut self, out: &mut Vec<NodeId>) {
        out.extend(self.dirty.lock().expect("lock").drain(..));
    }
    fn reset(&mut self) {
        self.overrides.lock().expect("lock").clear();
        self.dirty.lock().expect("lock").clear();
    }
}

#[test]
fn tui_painter_exposes_live_param_overrides_and_clears_on_settle() {
    register_core_tables();
    let _ = TuiParamProbe::slot();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(160.0)).height(Length::points(64.0));
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(80.0)).height(Length::points(32.0));
        tx.edit::<TuiParamProbe>(n).authored(1.0);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let observed = Arc::new(Mutex::new(Vec::with_capacity(16)));
    let overrides = Arc::new(Mutex::new(vec![NvParamOverride::f32(node, 1, 6.0)]));
    let dirty = Arc::new(Mutex::new(vec![node]));

    let mut backend = TuiBackend::new(20, 4);
    backend.register_table_system(TuiProbePlugin(Arc::clone(&observed)));
    backend.register_frame_hook(TuiParamHook {
        overrides: Arc::clone(&overrides),
        dirty: Arc::clone(&dirty),
    });

    backend.commit(&store, &changes).expect("commit");
    assert!(backend.snapshot_text().contains("HI"));
    assert_eq!(observed.lock().unwrap().last().copied(), Some(6.0));

    // Step override to 3.0 ("MD").
    overrides.lock().unwrap()[0] = NvParamOverride::f32(node, 1, 3.0);
    dirty.lock().unwrap().push(node);
    backend.advance_animations(&store, 0.016);
    assert!(backend.snapshot_text().contains("MD"));
    assert_eq!(observed.lock().unwrap().last().copied(), Some(3.0));

    // Positive CountingAlloc control + 0-alloc steady-state param step.
    let (_, probe) = count_allocs(|| black_box(Box::new(0x5555u64)));
    assert!(probe >= 1);
    backend.set_auto_paint(false);
    overrides.lock().unwrap()[0] = NvParamOverride::f32(node, 1, 4.0);
    dirty.lock().unwrap().push(node);
    let (_, allocs) = count_allocs(|| {
        let _ = backend.advance_animations(&store, 0.016);
    });
    assert_eq!(allocs, 0, "warm TUI param-only advance_animations must allocate 0 times");

    // Settle/clear override -> restores authored value 1.0 ("LO").
    backend.set_auto_paint(true);
    overrides.lock().unwrap().clear();
    dirty.lock().unwrap().push(node);
    backend.advance_animations(&store, 0.016);
    assert!(backend.snapshot_text().contains("LO"));
    assert_eq!(observed.lock().unwrap().last().copied(), Some(1.0));
}
