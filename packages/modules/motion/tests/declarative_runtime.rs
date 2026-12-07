//! End-to-end native-host tests for [`DeclarativeMotionTickHook`] running inside
//! [`SurfaceRuntime`] and reading interpolated `Visual`, `Transform`, and `Typography` slabs
//! directly from published [`NvSceneView`] buffers — with `CountingAlloc` 0-alloc proof.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{NvNodeRow, NvSceneView};
use nativeview_engine::Viewport;
use nativeview_motion::{
    write_transitions, DeclarativeMotionTickHook, EasingCurve, Motion, MotionPose,
    MotionPreference, SpringSpec, TransitionProperty, TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Prop, Rgba, ScalarField};
use nativeview_tables::tables::{
    register_core_tables, Layout, TextContent, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::count_allocs;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime, TickDemand, TickPriority};

nativeview_test_support::install_counting_allocator!();

// ---- Direct NvSceneView slab reader helpers (exact mirror of native host SceneReaders) ----

fn scene_rows(v: &NvSceneView) -> &[NvNodeRow] {
    if v.node_capacity == 0 || v.rows.is_null() {
        return &[];
    }
    // SAFETY: `v` is borrowed from a live `SceneReadGuard` locking published slabs.
    unsafe { core::slice::from_raw_parts(v.rows, v.node_capacity as usize) }
}

fn scene_dirty_indices(v: &NvSceneView) -> &[u32] {
    if v.dirty_count == 0 || v.dirty_indices.is_null() {
        return &[];
    }
    // SAFETY: `v` is borrowed from a live `SceneReadGuard` locking published slabs.
    unsafe { core::slice::from_raw_parts(v.dirty_indices, v.dirty_count as usize) }
}

fn find_table<T: NvTable>(v: &NvSceneView) -> Option<&NvTableView> {
    if v.table_count == 0 || v.tables.is_null() {
        return None;
    }
    // SAFETY: `v` is borrowed from a live `SceneReadGuard` locking published slabs.
    let tables = unsafe { core::slice::from_raw_parts(v.tables, v.table_count as usize) };
    let slot = T::slot().0 as u32;
    tables.iter().find(|tv| tv.slot == slot)
}

fn node_has_table<T: NvTable>(v: &NvSceneView, node: NodeId) -> bool {
    let rows = scene_rows(v);
    let Some(row) = rows.get(node.index()) else {
        return false;
    };
    let s = T::slot().0 as usize;
    (row.table_set[s >> 5] & (1u32 << (s & 31))) != 0
}

fn read_table_row<T: NvTable>(v: &NvSceneView, node: NodeId) -> Option<&[u32]> {
    if !node_has_table::<T>(v, node) {
        return None;
    }
    let tv = find_table::<T>(v)?;
    let w = tv.words as usize;
    if tv.row_count == 0 || tv.rows.is_null() || w == 0 {
        return None;
    }
    // SAFETY: `tv` belongs to a live `SceneReadGuard`; `rows` holds `row_count * words` words.
    let rows = unsafe { core::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    let r = if tv.owners.is_null() {
        let idx = node.index();
        if idx >= tv.row_count as usize {
            return None;
        }
        idx
    } else {
        // SAFETY: `row_index_dir`, `row_index_pages`, and `owners` are valid for the guard lifetime.
        let dir = unsafe { core::slice::from_raw_parts(tv.row_index_dir, tv.row_index_dir_len as usize) };
        let page_len = NV_ROW_INDEX_PAGE_LEN as usize;
        // SAFETY: `row_index_pages` holds `row_index_page_count * page_len` words.
        let pages = unsafe {
            core::slice::from_raw_parts(tv.row_index_pages, tv.row_index_page_count as usize * page_len)
        };
        let dir_slot = node.index() >> NV_ROW_INDEX_PAGE_BITS;
        let page = *dir.get(dir_slot)?;
        if page == NV_ROW_INDEX_NO_PAGE {
            return None;
        }
        let row_plus_one = *pages.get(page as usize * page_len + (node.index() & (page_len - 1)))?;
        let r = row_plus_one.checked_sub(1)? as usize;
        // SAFETY: `owners` holds `row_count` entries for the guard lifetime.
        let owners = unsafe { core::slice::from_raw_parts(tv.owners, tv.row_count as usize) };
        if owners.get(r).copied() != Some(node) {
            return None;
        }
        r
    };
    Some(&rows[r * w..(r + 1) * w])
}

fn read_prop<T: NvTable, V: ScalarField>(v: &NvSceneView, node: NodeId, prop: Prop<T, V>) -> Option<V> {
    let row = read_table_row::<T>(v, node)?;
    Some(prop.get(row))
}

fn table_dirty_owners<T: NvTable>(v: &NvSceneView) -> &[NodeId] {
    let Some(tv) = find_table::<T>(v) else {
        return &[];
    };
    if tv.dirty_count == 0 || tv.dirty_owners.is_null() {
        return &[];
    }
    // SAFETY: `dirty_owners` holds `dirty_count` entries for the guard lifetime.
    unsafe { core::slice::from_raw_parts(tv.dirty_owners, tv.dirty_count as usize) }
}

fn table_detached_owners<T: NvTable>(v: &NvSceneView) -> &[NodeId] {
    let Some(tv) = find_table::<T>(v) else {
        return &[];
    };
    if tv.detached_count == 0 || tv.detached_owners.is_null() {
        return &[];
    }
    // SAFETY: `detached_owners` holds `detached_count` entries for the guard lifetime.
    unsafe { core::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize) }
}

fn submit_delta(
    src: &NodeStore,
    changes: &ChangeSet,
    enc: &mut WireEncoder,
    buf: &mut Vec<u8>,
    rt: &mut SurfaceRuntime,
) {
    buf.clear();
    enc.encode(src, changes, buf);
    rt.submit_nv02(buf).expect("submit_nv02");
}

fn make_runtime() -> SurfaceRuntime {
    register_core_tables();
    let _ = Motion::slot();
    RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 2.0,
        })
        .build()
}

#[test]
fn declarative_visual_transform_and_typography_interpolate_through_scene_view_and_idle() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (box_node, child_text) = {
        let mut tx = src.tx();
        let n = tx.create();
        let txt = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.set_children(n, &[txt]);
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(48.0));
        tx.edit::<Visual>(n)
            .opacity(0.2)
            .border_radius(4.0)
            .background(Rgba::rgb(20, 40, 80))
            .border_color(Rgba::rgb(10, 20, 30));
        tx.edit::<Typography>(n).color(Rgba::rgb(0, 0, 0));
        tx.edit::<Transform>(n).translate_x(0.0).scale_x(1.0);
        tx.edit::<TextContent>(txt).text("Hello");
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::all(200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        (n, txt)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Frame 1 (initial seed): idle, published view shows initial values.
    let o0 = rt.tick_ex(1.0 / 60.0, 0).expect("tick 0");
    assert_eq!(o0.demand, TickDemand::Idle);
    assert!(!o0.changed);
    {
        let guard = rt.acquire_scene().expect("acquire");
        let v = guard.view();
        assert!((read_prop(v, box_node, Visual::OPACITY).unwrap() - 0.2).abs() < 1e-4);
        assert_eq!(read_prop(v, box_node, Visual::BACKGROUND).unwrap(), Rgba::rgb(20, 40, 80));
        assert!((read_prop(v, box_node, Transform::TRANSLATE_X).unwrap() - 0.0).abs() < 1e-4);
    }

    // Frame 2: mutate authored targets in source store.
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(box_node)
            .opacity(1.0)
            .border_radius(20.0)
            .background(Rgba::rgb(220, 140, 80))
            .border_color(Rgba::rgb(210, 120, 30));
        tx.edit::<Typography>(box_node).color(Rgba::rgb(200, 100, 50));
        tx.edit::<Transform>(box_node)
            .translate_x(100.0)
            .scale_x(2.0);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Immediately after commit: NO 1-frame flash to target! Published view starts at `from` values.
    {
        let guard = rt.acquire_scene().expect("acquire commit frame");
        let v = guard.view();
        assert!(
            (read_prop(v, box_node, Visual::OPACITY).unwrap() - 0.2).abs() < 1e-4,
            "commit frame must hold initial value (no 1-frame flash)"
        );
        assert!((read_prop(v, box_node, Transform::TRANSLATE_X).unwrap() - 0.0).abs() < 1e-4);
    }

    // Halfway tick (100ms of 200ms linear = exact 50% midpoint!).
    let o_mid = rt.tick_ex(0.1, 100).expect("mid tick");
    assert!(o_mid.changed);
    assert_eq!(o_mid.demand, TickDemand::NextFrame);
    {
        let guard = rt.acquire_scene().expect("acquire mid");
        let v = guard.view();
        let op = read_prop(v, box_node, Visual::OPACITY).unwrap();
        let br = read_prop(v, box_node, Visual::BORDER_RADIUS).unwrap();
        let bg = read_prop(v, box_node, Visual::BACKGROUND).unwrap();
        let bc = read_prop(v, box_node, Visual::BORDER_COLOR).unwrap();
        let tc = read_prop(v, box_node, Typography::COLOR).unwrap();
        let tx = read_prop(v, box_node, Transform::TRANSLATE_X).unwrap();
        let sx = read_prop(v, box_node, Transform::SCALE_X).unwrap();
        assert!((op - 0.6).abs() < 1e-3, "expected opacity 0.6, got {op}");
        assert!((br - 12.0).abs() < 1e-2, "expected radius 12.0, got {br}");
        assert_eq!(bg, Rgba::rgb(120, 90, 80));
        assert_eq!(bc, Rgba::rgb(110, 70, 30));
        assert_eq!(tc, Rgba::rgb(100, 50, 25));
        assert!((tx - 50.0).abs() < 1e-2, "expected translate_x 50.0, got {tx}");
        assert!((sx - 1.5).abs() < 1e-3, "expected scale_x 1.5, got {sx}");
        // Dirty sets must include box_node AND inherited typography descendant child_text!
        let dirty = scene_dirty_indices(v);
        assert!(dirty.contains(&(box_node.index() as u32)));
        assert!(
            dirty.contains(&(child_text.index() as u32)),
            "animated Typography::color must dirty inheriting text descendant"
        );
        assert!(table_dirty_owners::<Visual>(v).contains(&box_node));
        assert!(table_dirty_owners::<Transform>(v).contains(&box_node));
        assert!(table_dirty_owners::<Typography>(v).contains(&box_node));
    }

    // Complete transition (another 100ms): settles to exact authored targets and returns Idle.
    let o_end = rt.tick_ex(0.1, 200).expect("end tick");
    assert!(o_end.changed);
    assert_eq!(o_end.demand, TickDemand::Idle);
    {
        let guard = rt.acquire_scene().expect("acquire end");
        let v = guard.view();
        assert!((read_prop(v, box_node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
        assert!((read_prop(v, box_node, Visual::BORDER_RADIUS).unwrap() - 20.0).abs() < 1e-3);
        assert_eq!(read_prop(v, box_node, Visual::BACKGROUND).unwrap(), Rgba::rgb(220, 140, 80));
        assert_eq!(read_prop(v, box_node, Typography::COLOR).unwrap(), Rgba::rgb(200, 100, 50));
        assert!((read_prop(v, box_node, Transform::TRANSLATE_X).unwrap() - 100.0).abs() < 1e-3);
        assert!((read_prop(v, box_node, Transform::SCALE_X).unwrap() - 2.0).abs() < 1e-4);
    }

    // Subsequent tick is completely idle (changed == false, demand == Idle).
    let o_idle = rt.tick_ex(1.0 / 60.0, 216).expect("idle tick");
    assert!(!o_idle.changed);
    assert_eq!(o_idle.demand, TickDemand::Idle);
}

#[test]
fn spring_interruption_retargets_preserving_velocity_without_snap() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Transform>(n).translate_x(0.0);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::spring(TransitionProperty::Transform, SpringSpec::snappy()),
        ])));
        tx.commit_into(&mut changes);
        n
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Start moving 0 -> 100 on a snappy spring.
    {
        let mut tx = src.tx();
        tx.edit::<Transform>(node).translate_x(100.0);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Advance 3 frames (~50ms) to build strong positive velocity.
    for i in 1u64..=3 {
        let o = rt.tick_ex(1.0 / 60.0, i * 16).expect("step");
        assert_eq!(o.demand, TickDemand::NextFrame);
    }
    let x_at_interrupt = {
        let g = rt.acquire_scene().expect("acquire");
        read_prop(g.view(), node, Transform::TRANSLATE_X).unwrap()
    };
    assert!(
        x_at_interrupt > 10.0 && x_at_interrupt < 95.0,
        "expected mid-flight translate_x, got {x_at_interrupt}"
    );

    // Interrupt mid-flight and retarget back to 0.0!
    {
        let mut tx = src.tx();
        tx.edit::<Transform>(node).translate_x(0.0);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Immediately after retarget: NO snap/teleport!
    let x_after_retarget = {
        let g = rt.acquire_scene().expect("acquire");
        read_prop(g.view(), node, Transform::TRANSLATE_X).unwrap()
    };
    assert!(
        (x_after_retarget - x_at_interrupt).abs() < 1e-3,
        "retarget must not teleport: before={x_at_interrupt}, after={x_after_retarget}"
    );

    // Over a tiny 2ms step, preserved positive velocity carries translate_x briefly FORWARD past
    // x_at_interrupt before the restoring force turns it back toward 0.0!
    let o_mom = rt.tick_ex(0.002, 50).expect("momentum step");
    assert!(o_mom.changed);
    let x_after_momentum = {
        let g = rt.acquire_scene().expect("acquire");
        read_prop(g.view(), node, Transform::TRANSLATE_X).unwrap()
    };
    assert!(
        x_after_momentum > x_at_interrupt,
        "preserved positive velocity must carry briefly past {x_at_interrupt}, got {x_after_momentum}"
    );

    // Eventually settles cleanly at 0.0 with TickDemand::Idle.
    let mut settled = false;
    for i in 1u64..=300 {
        let o = rt.tick_ex(1.0 / 60.0, 50 + i * 16).expect("settle");
        if o.demand == TickDemand::Idle {
            settled = true;
            break;
        }
    }
    assert!(settled, "retargeted spring must settle");
    let x_final = {
        let g = rt.acquire_scene().expect("acquire");
        read_prop(g.view(), node, Transform::TRANSLATE_X).unwrap()
    };
    assert!((x_final - 0.0).abs() < 1e-3, "expected 0.0, got {x_final}");
}

#[test]
fn reduced_motion_snaps_instantly_and_honors_opt_out() {
    let mut rt = make_runtime();
    let wakes = Arc::new(AtomicU32::new(0));
    let w = Arc::clone(&wakes);
    rt.set_wake_callback(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }));
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (snap_node, keep_node) = {
        let mut tx = src.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.edit::<Visual>(a).opacity(0.0);
        tx.edit::<Visual>(b).opacity(0.0);
        tx.edit::<Motion>(a).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
        ])));
        tx.edit::<Motion>(b).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200)
                .easing(EasingCurve::Linear)
                .reduced_motion_instant(false),
        ])));
        tx.commit_into(&mut changes);
        (a, b)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Start both animating 0 -> 1.
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(snap_node).opacity(1.0);
        tx.edit::<Visual>(keep_node).opacity(1.0);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(0.05, 50).expect("step 50ms");

    // Toggle prefers-reduced-motion ON mid-flight!
    let wakes_before = wakes.load(Ordering::Relaxed);
    handle.set_reduced_motion(true);
    assert!(
        wakes.load(Ordering::Relaxed) > wakes_before,
        "toggling reduced motion must wake runtime"
    );

    let o = rt.tick_ex(0.0, 50).expect("snap tick");
    assert!(o.changed);
    assert_eq!(
        o.demand,
        TickDemand::NextFrame,
        "opt-out node must keep running under reduced motion"
    );
    {
        let g = rt.acquire_scene().expect("acquire");
        let v = g.view();
        assert!(
            (read_prop(v, snap_node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4,
            "reduced_motion_instant=true node must snap to 1.0"
        );
        let keep_op = read_prop(v, keep_node, Visual::OPACITY).unwrap();
        assert!(
            (keep_op - 0.25).abs() < 1e-2,
            "reduced_motion_instant=false node must stay at 0.25, got {keep_op}"
        );
    }

    // New mutation on `snap_node` while reduced motion is active snaps immediately (0 frames).
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(snap_node).opacity(0.4);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    {
        let g = rt.acquire_scene().expect("acquire");
        assert!((read_prop(g.view(), snap_node, Visual::OPACITY).unwrap() - 0.4).abs() < 1e-4);
    }
    assert_eq!(handle.preference(), MotionPreference::Reduce);
}

#[test]
fn enter_exit_and_detached_transform_transitions_work_cleanly() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).opacity(1.0);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::all(100).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        n
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // 1. Mount-time enter from opacity 0.0 + translate_y 20.0 (note `node` has NO Transform row in
    //    NodeStore — PublishOverrideBuffers must synthesize Transform + table_set bit, then emit
    //    detached_owners on settle!).
    handle.trigger_enter(
        node,
        MotionPose::new()
            .opacity(0.0)
            .transform(Transform2D::translate(0.0, 20.0)),
    );
    let o0 = rt.tick_ex(0.016, 16).expect("enter birth tick");
    assert!(o0.changed);
    assert_eq!(o0.demand, TickDemand::NextFrame);
    {
        let g = rt.acquire_scene().expect("acquire enter t=0");
        let v = g.view();
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 0.0).abs() < 1e-4);
        assert!(node_has_table::<Transform>(v, node));
        assert!((read_prop(v, node, Transform::TRANSLATE_Y).unwrap() - 20.0).abs() < 1e-3);
    }

    // Midpoint (50ms of 100ms).
    let o_mid = rt.tick_ex(0.05, 66).expect("enter mid");
    assert!(o_mid.changed);
    assert_eq!(o_mid.demand, TickDemand::NextFrame);
    {
        let g = rt.acquire_scene().expect("acquire enter mid");
        let v = g.view();
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
        assert!((read_prop(v, node, Transform::TRANSLATE_Y).unwrap() - 10.0).abs() < 1e-2);
    }

    // Settle (another 50ms): synthetic Transform detaches cleanly via `detached_owners`!
    let o_done = rt.tick_ex(0.05, 116).expect("enter done");
    assert!(o_done.changed);
    assert_eq!(o_done.demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().expect("acquire enter done");
        let v = g.view();
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
        assert!(!node_has_table::<Transform>(v, node));
        assert!(
            table_detached_owners::<Transform>(v).contains(&node),
            "settled synthetic Transform must emit detached_owners so retained hosts clear it"
        );
    }

    // 2. Exit transition toward opacity 0.0 + translate_y -12.0 holds final exited pose cleanly.
    handle.trigger_exit(
        node,
        MotionPose::new()
            .opacity(0.0)
            .transform(Transform2D::translate(0.0, -12.0)),
    );
    let _ = rt.tick_ex(0.016, 132).expect("exit birth");
    let _ = rt.tick_ex(0.05, 182).expect("exit mid");
    {
        let g = rt.acquire_scene().expect("acquire exit mid");
        assert!((read_prop(g.view(), node, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
    }
    let o_exit_done = rt.tick_ex(0.05, 232).expect("exit done");
    assert!(o_exit_done.changed);
    assert_eq!(o_exit_done.demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().expect("acquire exit held");
        let v = g.view();
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 0.0).abs() < 1e-4);
        assert!((read_prop(v, node, Transform::TRANSLATE_Y).unwrap() - -12.0).abs() < 1e-3);
    }

    // 3. Detaching Motion mid-flight immediately cancels animations and restores store target.
    handle.cancel_exit(node);
    let _ = rt.tick_ex(0.016, 248).expect("cancel exit");
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).opacity(0.1);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(0.03, 278).expect("mid flight");
    {
        let mut tx = src.tx();
        write_transitions(&mut tx, node, &[]);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let o_after_detach = rt.tick_ex(0.016, 294).expect("after detach");
    assert_eq!(o_after_detach.demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().expect("acquire after detach");
        assert!((read_prop(g.view(), node, Visual::OPACITY).unwrap() - 0.1).abs() < 1e-4);
    }
}

#[test]
fn declarative_motion_runtime_tick_is_zero_alloc_in_steady_state() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let mut nodes = Vec::new();
    {
        let mut tx = src.tx();
        for i in 0..16u32 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(80.0))
                .height(Length::points(32.0));
            tx.edit::<Visual>(n)
                .opacity(0.1)
                .border_radius(2.0)
                .background(Rgba::rgb(20, 40, 80));
            tx.edit::<Transform>(n).translate_x(0.0).scale_x(1.0);
            tx.edit::<Typography>(n).color(Rgba::rgb(10, 10, 10));
            let spec = if i % 2 == 0 {
                TransitionSpec::spring(TransitionProperty::All, SpringSpec::gentle())
            } else {
                TransitionSpec::all(800).easing(EasingCurve::CubicBezier(0.22, 1.0, 0.36, 1.0))
            };
            tx.edit::<Motion>(n)
                .transitions(Some(&Transitions::new([spec])));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Trigger animations on all 16 nodes.
    {
        let mut tx = src.tx();
        for &n in &nodes {
            tx.edit::<Visual>(n)
                .opacity(0.95)
                .border_radius(14.0)
                .background(Rgba::rgb(200, 100, 50));
            tx.edit::<Transform>(n).translate_x(64.0).scale_x(1.25);
            tx.edit::<Typography>(n).color(Rgba::rgb(240, 240, 240));
        }
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Warm 2 frames so SurfaceState shadow buffers & delta scratch reach steady capacity.
    let _ = rt.tick_ex(1.0 / 120.0, 10).expect("warm 1");
    let _ = rt.tick_ex(1.0 / 120.0, 18).expect("warm 2");

    // Measure 30 active 120Hz frames + scene reads -> MUST perform 0 heap allocations!
    let (frames_published, active_allocs) = count_allocs(|| {
        let mut published = 0usize;
        for step in 0u64..30 {
            let o = rt
                .tick_ex(1.0 / 120.0, 26 + step * 8)
                .expect("steady active tick");
            if o.changed {
                published += 1;
            }
            let guard = rt.acquire_scene().expect("acquire");
            std::hint::black_box(read_prop(guard.view(), nodes[0], Visual::OPACITY));
            std::hint::black_box(read_prop(guard.view(), nodes[0], Transform::TRANSLATE_X));
        }
        published
    });
    assert_eq!(frames_published, 30);
    assert_eq!(
        active_allocs, 0,
        "steady-state 120Hz DeclarativeMotionTickHook + SurfaceRuntime publish must allocate 0 bytes"
    );

    // Advance until completely settled, then verify 30 idle ticks allocate 0 bytes too.
    for step in 0u64..300 {
        let o = rt.tick_ex(1.0 / 60.0, 1000 + step * 16).expect("settle");
        if o.demand == TickDemand::Idle {
            break;
        }
    }
    let (_, idle_allocs) = count_allocs(|| {
        for step in 0u64..30 {
            let o = rt.tick_ex(1.0 / 60.0, 10_000 + step * 16).expect("idle");
            assert_eq!(o.demand, TickDemand::Idle);
            assert!(!o.changed);
        }
    });
    assert_eq!(idle_allocs, 0, "idle DeclarativeMotionTickHook ticks must allocate 0 bytes");
}
