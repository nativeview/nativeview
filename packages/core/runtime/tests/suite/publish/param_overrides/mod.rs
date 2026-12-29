//! Runtime publish tests for [`NvParamOverride`]: sorted slab publication, `dirty_indices`
//! marking without `NodeStore` mutation, shadow-buffer bypass on param-only frames, settle
//! cleanup, hook removal cleanup, and `CountingAlloc == 0` steady state.

use std::hint::black_box;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NodeId, NvParamOverride, SurfaceId, NV_PARAM_OVERRIDE_I32};
use nativeview_engine::ext::frame::{FrameTickHook, ScenePublishOverrides, TickDemand};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_test_support::count_allocs;
use nv_runtime::RuntimeBuilder;

type ParamHookState = (Vec<NvParamOverride>, Vec<NodeId>, bool);

struct ScriptedParamHook {
    state: Arc<Mutex<ParamHookState>>,
}

impl FrameTickHook for ScriptedParamHook {
    fn demand(&self) -> TickDemand {
        TickDemand::Idle
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }

    fn has_publish_overrides(&self) -> bool {
        let g = self.state.lock().expect("lock param state");
        !g.0.is_empty() || !g.1.is_empty() || g.2
    }

    fn take_publish_dirty(&mut self) -> bool {
        let mut g = self.state.lock().expect("lock param state");
        std::mem::replace(&mut g.2, false)
    }

    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        let mut g = self.state.lock().expect("lock param state");
        for &ov in &g.0 {
            out.push_param_override(ov);
        }
        out.settled_params.append(&mut g.1);
    }
}

#[test]
fn param_only_publish_populates_scene_view_marks_dirty_skips_shadow_and_is_zero_alloc() {
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 })
        .build();

    let state = Arc::new(Mutex::new((Vec::<NvParamOverride>::new(), Vec::<NodeId>::new(), false)));
    let (_hook_id, waker) = rt
        .add_tick_hook(Box::new(ScriptedParamHook { state: Arc::clone(&state) }))
        .expect("add tick hook");

    // Build initial scene with two leaf nodes.
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    let (a, b) = {
        let mut tx = src.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(200.0));
        let a = tx.create();
        let b = tx.create();
        tx.edit::<Layout>(a).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(a).opacity(1.0);
        tx.edit::<Layout>(b).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(b).opacity(1.0);
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        enc.encode(&src, &changes, &mut buf);
        rt.submit_nv02(&buf).expect("initial submit");
        (a, b)
    };

    // Capture raw NodeStore pointers before any param overrides are active.
    let (base_rows_ptr, base_rects_ptr, base_visual_rows_ptr) = {
        let guard = rt.acquire_scene().expect("base acquire");
        let view = guard.view();
        // SAFETY: `tables` is valid for `table_count` entries for the guard lifetime.
        let tables = unsafe { core::slice::from_raw_parts(view.tables, view.table_count as usize) };
        let vis_ptr = tables
            .iter()
            .find(|tv| tv.slot == u32::from(Visual::slot().0))
            .expect("Visual table")
            .rows;
        (view.rows, view.rects, vis_ptr)
    };

    // Frame 1: emit unsorted param overrides for `b` and `a` with a duplicate key on `a`.
    {
        let mut g = state.lock().unwrap();
        g.0 = vec![
            NvParamOverride::f32(b, 20, 0.25),
            NvParamOverride::f32(a, 10, 1.0),
            NvParamOverride::f32(a, 10, 2.5),
            NvParamOverride::i32(a, 5, -42),
        ];
        g.2 = true;
    }
    waker.wake();
    let outcome = rt.tick_ex(0.016, 16).expect("tick 1");
    assert!(outcome.changed, "param override change must publish a frame");
    {
        let guard = rt.acquire_scene().expect("scene view 1");
        let view = guard.view();
        assert_eq!(view.param_override_count, 3);
        assert!(!view.param_overrides.is_null());
        // SAFETY: `param_overrides` is valid for `param_override_count` entries during guard.
        let params = unsafe {
            core::slice::from_raw_parts(view.param_overrides, view.param_override_count as usize)
        };
        assert_eq!(
            (params[0].node_id, params[0].kind, params[0].key, params[0].as_i32(), &params[0].values[1..]),
            (a, NV_PARAM_OVERRIDE_I32, 5, -42, &[0.0, 0.0, 0.0][..])
        );
        assert_eq!(params[1], NvParamOverride::f32(a, 10, 2.5));
        assert_eq!(params[2], NvParamOverride::f32(b, 20, 0.25));
        // SAFETY: `dirty_indices` is valid for `dirty_count`.
        let dirty = unsafe { core::slice::from_raw_parts(view.dirty_indices, view.dirty_count as usize) };
        assert!(dirty.contains(&(a.index() as u32)), "node a must be dirty");
        assert!(dirty.contains(&(b.index() as u32)), "node b must be dirty");
        // Verify Visual/Transform shadow buffers were NOT allocated on param-only frames.
        assert_eq!(view.rows, base_rows_ptr, "param-only publish must keep raw NodeStore rows");
        assert_eq!(view.rects, base_rects_ptr, "param-only publish must keep raw rects");
        // SAFETY: `tables` is valid for `table_count` entries for the guard lifetime.
        let tables = unsafe { core::slice::from_raw_parts(view.tables, view.table_count as usize) };
        let vis_ptr = tables
            .iter()
            .find(|tv| tv.slot == u32::from(Visual::slot().0))
            .expect("Visual table")
            .rows;
        assert_eq!(vis_ptr, base_visual_rows_ptr, "param-only publish must skip Visual shadow buffer");
    }

    // Frame 2: change ONLY `a`'s param; `b` is resting so ONLY `a` is dirty!
    {
        let mut g = state.lock().unwrap();
        g.0 = vec![
            NvParamOverride::i32(a, 5, -42),
            NvParamOverride::f32(a, 10, 3.5),
            NvParamOverride::f32(b, 20, 0.25),
        ];
        g.2 = true;
    }
    waker.wake();
    let _ = rt.tick_ex(0.016, 32).expect("tick 2");
    {
        let guard = rt.acquire_scene().expect("scene view 2");
        let view = guard.view();
        // SAFETY: `dirty_indices` is valid for `dirty_count`.
        let dirty = unsafe { core::slice::from_raw_parts(view.dirty_indices, view.dirty_count as usize) };
        assert_eq!(dirty, &[a.index() as u32], "only changed node a must be dirty");
    }

    // Warm steady-state zero-allocation check with positive CountingAlloc probe!
    let (_, probe) = count_allocs(|| black_box(Box::new(0xBEEFu64)));
    assert!(probe >= 1, "CountingAlloc positive probe must record heap allocs");

    for step in 0..4u64 {
        {
            let mut g = state.lock().unwrap();
            g.0[1] = NvParamOverride::f32(a, 10, 4.0 + step as f32);
            g.2 = true;
        }
        waker.wake();
        let (_, allocs) = count_allocs(|| {
            let _ = rt.tick_ex(0.016, 48 + step * 16).expect("warm tick");
            let guard = rt.acquire_scene().expect("warm acquire");
            assert_eq!(guard.view().param_override_count, 3);
        });
        assert_eq!(allocs, 0, "steady-state param-only publish must allocate 0 times (step {step})");
    }

    // Frame 3: settle/remove all param overrides -> both nodes marked dirty once, slab empty.
    {
        let mut g = state.lock().unwrap();
        g.0.clear();
        g.1.push(a);
        g.2 = true;
    }
    waker.wake();
    let _ = rt.tick_ex(0.016, 128).expect("settle tick");
    {
        let guard = rt.acquire_scene().expect("settled view");
        let view = guard.view();
        assert_eq!(view.param_override_count, 0);
        assert!(view.param_overrides.is_null());
        // SAFETY: `dirty_indices` is valid for `dirty_count`.
        let dirty = unsafe { core::slice::from_raw_parts(view.dirty_indices, view.dirty_count as usize) };
        assert!(dirty.contains(&(a.index() as u32)));
        assert!(dirty.contains(&(b.index() as u32)));
    }
}
