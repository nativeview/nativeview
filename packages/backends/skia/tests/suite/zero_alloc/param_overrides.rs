//! Skia + Compositor tests for [`NvParamOverride`] plumbing:
//! - `update_plugin_epoch_nodes` bumps ONLY the param-dirty node's `plugin_epoch`
//! - resting overridden sibling hits `PluginPictureCache` with 0 re-recordings
//! - `PluginCanvas::param_overrides()` delivers live values and restores authored state on settle
//! - warm steady-state param updates allocate 0 times (`CountingAlloc == 0`)

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, NodeId, NvParamOverride, SurfaceId};
use nativeview_backend_skia::{
    CpuSkiaSurface, PluginCanvas, SkiaBackend, SkiaTableSystem,
};
use nativeview_compositor::{CompositorFrameHook, CompositorTableSystem, TargetsOf};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{register_core_tables, Layout};
use nativeview_test_support::count_allocs;

#[derive(NvTable)]
#[nv_table(name = "nv.test.skia.param_probe", storage = "sparse")]
#[allow(dead_code)]
struct ParamProbeTable {
    #[effect(paint)]
    authored: f32,
}

struct ProbeState {
    paints_a: AtomicUsize,
    paints_b: AtomicUsize,
    last_a: Mutex<f32>,
    last_b: Mutex<f32>,
    node_a: NodeId,
    node_b: NodeId,
}

struct ProbePlugin(Arc<ProbeState>);

impl CompositorTableSystem for ProbePlugin {
    fn slot(&self) -> TableSlot {
        ParamProbeTable::slot()
    }
}

impl SkiaTableSystem for ProbePlugin {
    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let authored = store
            .try_row::<ParamProbeTable>(node)
            .map_or(0.0, |r| r.authored());
        let val = target
            .param_overrides()
            .first()
            .map_or(authored, |ov| ov.values[0]);
        if node == self.0.node_a {
            self.0.paints_a.fetch_add(1, Ordering::Relaxed);
            *self.0.last_a.lock().expect("lock last_a") = val;
        } else if node == self.0.node_b {
            self.0.paints_b.fetch_add(1, Ordering::Relaxed);
            *self.0.last_b.lock().expect("lock last_b") = val;
        }
        let paint = skia_safe::Paint::new(
            skia_safe::Color4f::new((val / 10.0).clamp(0.0, 1.0), 0.2, 0.4, 1.0),
            None,
        );
        target
            .canvas()
            .draw_rect(skia_safe::Rect::from_wh(target.width(), target.height()), &paint);
        true
    }
}

struct ScriptedParamHook {
    overrides: Arc<Mutex<Vec<NvParamOverride>>>,
    pending_dirty: Arc<Mutex<Vec<NodeId>>>,
}

impl CompositorFrameHook for ScriptedParamHook {
    fn register_tables(&self) {}
    fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
    fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
    fn advance(&mut self, _: f32) -> bool { false }
    fn advance_collecting(&mut self, _: f32, _: &mut Vec<NodeId>, _: &mut Vec<NodeId>) -> bool {
        !self.pending_dirty.lock().expect("lock pending_dirty").is_empty()
    }
    fn needs_next_frame(&self) -> bool { false }
    fn set_reduce_animations(&mut self, _: bool) -> bool { false }
    fn has_param_overrides(&self) -> bool {
        !self.overrides.lock().expect("lock overrides").is_empty()
    }
    fn collect_all_param_overrides(&self, out: &mut Vec<NvParamOverride>) {
        out.extend_from_slice(&self.overrides.lock().expect("lock overrides"));
    }
    fn take_param_dirty(&mut self, out: &mut Vec<NodeId>) {
        out.append(&mut self.pending_dirty.lock().expect("lock pending_dirty"));
    }
    fn reset(&mut self) {
        self.overrides.lock().expect("lock overrides").clear();
        self.pending_dirty.lock().expect("lock pending_dirty").clear();
    }
}

#[test]
fn skia_param_override_fast_path_preserves_sibling_cache_and_is_zero_alloc() {
    register_core_tables();
    let _ = ParamProbeTable::slot();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (node_a, node_b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(100.0));
        let a = tx.create();
        let b = tx.create();
        tx.edit::<Layout>(a).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<ParamProbeTable>(a).authored(1.0);
        tx.edit::<Layout>(b).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<ParamProbeTable>(b).authored(2.0);
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };

    let probe = Arc::new(ProbeState {
        paints_a: AtomicUsize::new(0),
        paints_b: AtomicUsize::new(0),
        last_a: Mutex::new(0.0),
        last_b: Mutex::new(0.0),
        node_a,
        node_b,
    });
    let overrides = Arc::new(Mutex::new(vec![
        NvParamOverride::f32(node_a, 1, 5.0),
        NvParamOverride::f32(node_b, 1, 8.0),
    ]));
    let pending_dirty = Arc::new(Mutex::new(vec![node_a, node_b]));

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 });
    backend.register_table_system(ProbePlugin(Arc::clone(&probe)));
    backend.register_frame_hook(ScriptedParamHook {
        overrides: Arc::clone(&overrides),
        pending_dirty: Arc::clone(&pending_dirty),
    });
    backend.commit(&store, &changes).expect("initial commit");

    let mut surface = CpuSkiaSurface::new(200, 100).expect("cpu surface");
    let render = |surface: &mut CpuSkiaSurface, backend: &SkiaBackend| {
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("render");
    };

    // Frame 1: initial render records both nodes with their live param overrides.
    render(&mut surface, &backend);
    assert_eq!(probe.paints_a.load(Ordering::Relaxed), 1);
    assert_eq!(probe.paints_b.load(Ordering::Relaxed), 1);
    assert_eq!(*probe.last_a.lock().unwrap(), 5.0);
    assert_eq!(*probe.last_b.lock().unwrap(), 8.0);

    // Frame 2: update ONLY node_a's param; node_b stays resting -> 0 re-recordings for node_b!
    overrides.lock().unwrap()[0] = NvParamOverride::f32(node_a, 1, 7.5);
    pending_dirty.lock().unwrap().push(node_a);
    let (_, needs_full) = backend.advance_animations_tracking(&store, 0.016, None);
    assert!(!needs_full, "param-only update must stay on incremental epoch fast path");
    render(&mut surface, &backend);
    assert_eq!(probe.paints_a.load(Ordering::Relaxed), 2);
    assert_eq!(
        probe.paints_b.load(Ordering::Relaxed),
        1,
        "resting overridden sibling must hit PluginPictureCache with 0 re-recordings"
    );
    assert_eq!(*probe.last_a.lock().unwrap(), 7.5);
    assert_eq!(*probe.last_b.lock().unwrap(), 8.0);

    // Frame 3: resting frame -> 0 re-recordings on both nodes!
    let (_, needs_full_idle) = backend.advance_animations_tracking(&store, 0.016, None);
    assert!(!needs_full_idle);
    render(&mut surface, &backend);
    assert_eq!(probe.paints_a.load(Ordering::Relaxed), 2);
    assert_eq!(probe.paints_b.load(Ordering::Relaxed), 1);

    // Warm steady-state zero-alloc check on `advance_animations_tracking`.
    let (_, ctrl) = count_allocs(|| black_box(Box::new(0x1234u64)));
    assert!(ctrl >= 1, "CountingAlloc positive control failed");
    for step in 0..4u32 {
        overrides.lock().unwrap()[0] = NvParamOverride::f32(node_a, 1, 6.0 + step as f32);
        pending_dirty.lock().unwrap().push(node_a);
        let (_, allocs) = count_allocs(|| {
            let _ = backend.advance_animations_tracking(&store, 0.016, None);
        });
        assert_eq!(allocs, 0, "warm param-only advance_animations_tracking must allocate 0 times");
    }

    // Frame 4: settle/remove node_a's override -> restores authored value 1.0 while node_b hits cache!
    overrides.lock().unwrap().retain(|ov| ov.node_id != node_a);
    pending_dirty.lock().unwrap().push(node_a);
    let paints_a_before_settle = probe.paints_a.load(Ordering::Relaxed);
    let (_, needs_full_settle) = backend.advance_animations_tracking(&store, 0.016, None);
    assert!(!needs_full_settle);
    render(&mut surface, &backend);
    assert_eq!(probe.paints_a.load(Ordering::Relaxed), paints_a_before_settle + 1);
    assert_eq!(probe.paints_b.load(Ordering::Relaxed), 1);
    assert_eq!(*probe.last_a.lock().unwrap(), 1.0, "settled node must restore authored value");
}
