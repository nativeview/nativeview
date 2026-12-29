//! Multi-frame oracle parity test comparing incremental `PublishOverrideBuffers` +
//! `ScrollContainerIndex` against a fresh full-rebuild `SurfaceRuntime` at every step.

use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, NodeId, NvSceneView, NvScrollContainer, SurfaceId};
use nativeview_engine::{
    NodePublishOverride, OVERRIDE_BACKGROUND, OVERRIDE_TEXT_COLOR, OVERRIDE_TRANSLATE_X,
};
use nativeview_store::{
    ChangeSet, Length, NodeStore, NvTable, Rgba, SemanticColorBindings, SemanticColorSlot,
    TokenPaletteId, Transaction,
};
use nativeview_tables::tables::{
    core_realization_order, DebugId, FlexDirection, Layout, Overflow, Scroll, Transform,
    Typography, Visual,
};
use nativeview_tables::transform::Transform2D;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

use super::{
    palette, read_detached_owners, read_dirty_owners, read_table_set, read_words, step, HookState,
    ScriptedApp, TestHook, VP,
};

#[derive(Clone, Copy)]
struct SceneIds {
    scope_a: NodeId,
    scope_b: NodeId,
    scroll_box: NodeId,
    base_node: NodeId,
    synth_node: NodeId,
    recycle_node: NodeId,
    scoped_pid: TokenPaletteId,
}

fn build_initial_scene(tx: &mut Transaction<'_>) -> SceneIds {
    tx.set_root_token_palette(palette(
        ColorRgba::rgb(20, 30, 40),
        ColorRgba::rgb(230, 235, 240),
        ColorRgba::rgb(60, 70, 80),
    ));
    let scoped_pid = tx.alloc_scoped_token_palette(
        Some(TokenPaletteId::ROOT),
        Some("accent"),
        palette(
            ColorRgba::rgb(100, 20, 140),
            ColorRgba::rgb(255, 245, 200),
            ColorRgba::rgb(180, 120, 220),
        ),
    );
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(VP.width))
        .height(Length::points(VP.height))
        .flex_direction(FlexDirection::Column);

    let scope_a = tx.create();
    let scope_b = tx.create();
    let scroll_box = tx.create();
    let base_node = tx.create();
    let synth_node = tx.create();
    let recycle_node = tx.create();

    for &n in &[scope_a, scope_b, scroll_box, base_node, synth_node, recycle_node] {
        tx.edit::<Layout>(n).width(Length::points(160.0)).height(Length::points(48.0));
    }
    tx.bind_node_token_palette(scope_b, scoped_pid);
    tx.edit::<Scroll>(scroll_box);
    tx.edit::<Visual>(scroll_box).overflow_y(Overflow::Scroll);

    tx.edit::<Visual>(base_node).background(Rgba::rgb(1, 2, 3)).border_radius(4.0);
    tx.edit::<Transform>(base_node).translate_x(2.0);
    tx.edit::<Typography>(base_node).color(Rgba::rgb(4, 5, 6)).font_size(14.0);
    tx.set_semantic_colors(base_node, SemanticColorBindings {
        background: SemanticColorSlot::role(0),
        text_color: SemanticColorSlot::role(1),
        ..SemanticColorBindings::EMPTY
    });

    tx.set_semantic_colors(synth_node, SemanticColorBindings {
        background: SemanticColorSlot::role(0),
        text_color: SemanticColorSlot::role(1),
        ..SemanticColorBindings::EMPTY
    });
    tx.set_semantic_colors(recycle_node, SemanticColorBindings {
        background: SemanticColorSlot::role(0),
        ..SemanticColorBindings::EMPTY
    });

    tx.set_children(scope_a, &[base_node, synth_node]);
    tx.set_children(scope_b, &[recycle_node]);
    tx.set_children(NodeId::ROOT, &[scope_a, scope_b, scroll_box]);
    SceneIds { scope_a, scope_b, scroll_box, base_node, synth_node, recycle_node, scoped_pid }
}

type FrameMutator = Box<dyn Fn(&mut Transaction<'_>, SceneIds) + Send + Sync>;

fn assert_scene_parity(
    step_label: &str,
    live_ids: &[NodeId],
    inc_view: &NvSceneView,
    ora_view: &NvSceneView,
    inc_scroll: &[NvScrollContainer],
    ora_scroll: &[NvScrollContainer],
) {
    assert_eq!(inc_scroll, ora_scroll, "{step_label}: ScrollContainerIndex mismatch");
    for &id in live_ids {
        assert_eq!(
            read_table_set(inc_view, id),
            read_table_set(ora_view, id),
            "{step_label}: NvNodeRow::table_set mismatch for {id:?}"
        );
        assert_eq!(
            read_words::<Visual>(inc_view, id),
            read_words::<Visual>(ora_view, id),
            "{step_label}: Visual mismatch for {id:?}"
        );
        assert_eq!(
            read_words::<Transform>(inc_view, id),
            read_words::<Transform>(ora_view, id),
            "{step_label}: Transform mismatch for {id:?}"
        );
        assert_eq!(
            read_words::<Typography>(inc_view, id),
            read_words::<Typography>(ora_view, id),
            "{step_label}: Typography mismatch for {id:?}"
        );
        assert_eq!(
            read_words::<Layout>(inc_view, id),
            read_words::<Layout>(ora_view, id),
            "{step_label}: Layout mismatch for {id:?}"
        );
        assert_eq!(
            read_words::<Scroll>(inc_view, id),
            read_words::<Scroll>(ora_view, id),
            "{step_label}: Scroll mismatch for {id:?}"
        );
        assert_eq!(
            read_words::<DebugId>(inc_view, id),
            read_words::<DebugId>(ora_view, id),
            "{step_label}: DebugId mismatch for {id:?}"
        );
    }
}

fn build_oracle(
    history: &[FrameMutator],
    active_overrides: &[NodePublishOverride],
) -> (SurfaceRuntime, Arc<Mutex<HookState>>, Vec<NodeId>) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let ids = {
        let mut tx = store.tx();
        let ids = build_initial_scene(&mut tx);
        tx.commit_into(&mut changes);
        ids
    };
    for f in history {
        let mut tx = store.tx();
        f(&mut tx, ids);
        tx.commit_into(&mut changes);
    }
    let live: Vec<NodeId> = store
        .node_rows()
        .iter()
        .enumerate()
        .filter_map(|(idx, row)| {
            row.is_live()
                .then(|| NodeId::try_new(idx as u32, row.generation))
                .flatten()
        })
        .collect();

    let ora_hook = Arc::new(Mutex::new(HookState::default()));
    ora_hook.lock().expect("lock hook").set_overrides(active_overrides.to_vec());
    let (ora_app, _) = ScriptedApp::new(store, changes);
    let mut ora_rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(ora_app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&ora_hook), capture_containers: true }))
        .build();
    assert!(ora_rt.tick(0.0).expect("oracle init"));
    (ora_rt, ora_hook, live)
}

#[test]
fn oracle_parity_across_multi_frame_mutations() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let ids = {
        let mut tx = store.tx();
        let ids = build_initial_scene(&mut tx);
        tx.commit_into(&mut changes);
        ids
    };

    let inc_hook = Arc::new(Mutex::new(HookState::default()));
    let (inc_app, pending) = ScriptedApp::new(store, changes);
    let mut inc_rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(inc_app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&inc_hook), capture_containers: true }))
        .build();
    assert!(inc_rt.tick(0.0).expect("frame 0"));

    let mut history: Vec<FrameMutator> = Vec::new();
    let check_oracle = |label: &str,
                        inc_rt: &SurfaceRuntime,
                        inc_hook: &Arc<Mutex<HookState>>,
                        history: &[FrameMutator],
                        active_overrides: &[NodePublishOverride]| {
        let (ora_rt, ora_hook, live) = build_oracle(history, active_overrides);
        let ig = inc_rt.acquire_scene().unwrap();
        let og = ora_rt.acquire_scene().unwrap();
        let isc = inc_hook.lock().unwrap().containers.clone();
        let osc = ora_hook.lock().unwrap().containers.clone();
        assert_scene_parity(label, &live, ig.view(), og.view(), &isc, &osc);
    };

    check_oracle("frame 0 initial", &inc_rt, &inc_hook, &history, &[]);

    // Frame 1: visual + transform + typography motion overrides on both base and synthetic nodes.
    let ov_f1 = vec![
        NodePublishOverride {
            node: ids.base_node,
            mask: OVERRIDE_BACKGROUND | OVERRIDE_TRANSLATE_X | OVERRIDE_TEXT_COLOR,
            background: ColorRgba::rgb(255, 40, 40),
            transform: Transform2D::translate(12.0, 0.0),
            text_color: ColorRgba::rgb(10, 255, 10),
            ..NodePublishOverride::default()
        },
        NodePublishOverride {
            node: ids.synth_node,
            mask: OVERRIDE_TRANSLATE_X,
            transform: Transform2D::translate(24.0, 0.0),
            ..NodePublishOverride::default()
        },
    ];
    inc_hook.lock().unwrap().set_overrides(ov_f1.clone());
    assert!(inc_rt.tick(0.016).expect("frame 1"));
    {
        let g = inc_rt.acquire_scene().unwrap();
        assert_eq!(read_dirty_owners(g.view(), Visual::slot()), vec![ids.base_node]);
        let mut tf_dirty = read_dirty_owners(g.view(), Transform::slot());
        tf_dirty.sort_by_key(|n| n.raw());
        assert_eq!(tf_dirty, vec![ids.base_node, ids.synth_node]);
    }
    check_oracle("frame 1 overrides", &inc_rt, &inc_hook, &history, &ov_f1);

    // Frame 2: paint edit + zero-effect DebugId attach + toggle overflow on `scope_a`.
    let f2: FrameMutator = Box::new(|tx, ids| {
        tx.edit::<Visual>(ids.base_node).border_radius(11.0);
        let _ = tx.edit::<DebugId>(ids.scope_a);
        tx.edit::<Visual>(ids.scope_a).overflow_y(Overflow::Scroll);
    });
    step(&mut inc_rt, &pending, move |tx| {
        tx.edit::<Visual>(ids.base_node).border_radius(11.0);
        let _ = tx.edit::<DebugId>(ids.scope_a);
        tx.edit::<Visual>(ids.scope_a).overflow_y(Overflow::Scroll);
    });
    history.push(f2);
    check_oracle("frame 2 paint+debug+scroll", &inc_rt, &inc_hook, &history, &ov_f1);

    // Frame 3: settle `synth_node` transform override (synthetic -> detached_owners) while keeping `base_node`.
    let ov_f3 = vec![ov_f1[0]];
    inc_hook.lock().unwrap().set_overrides(ov_f3.clone());
    assert!(inc_rt.tick(0.032).expect("frame 3 settle"));
    {
        let g = inc_rt.acquire_scene().unwrap();
        assert_eq!(read_detached_owners(g.view(), Transform::slot()), vec![ids.synth_node]);
    }
    check_oracle("frame 3 settle", &inc_rt, &inc_hook, &history, &ov_f3);

    // Frame 4: root palette switch.
    let f4: FrameMutator = Box::new(|tx, _| {
        tx.set_root_token_palette(palette(
            ColorRgba::rgb(12, 14, 18),
            ColorRgba::rgb(250, 250, 250),
            ColorRgba::rgb(90, 95, 100),
        ));
    });
    step(&mut inc_rt, &pending, move |tx| {
        tx.set_root_token_palette(palette(
            ColorRgba::rgb(12, 14, 18),
            ColorRgba::rgb(250, 250, 250),
            ColorRgba::rgb(90, 95, 100),
        ));
    });
    history.push(f4);
    check_oracle("frame 4 palette switch", &inc_rt, &inc_hook, &history, &ov_f3);

    // Frame 5: reparent `synth_node` into scoped theme `scope_b` & detach `DebugId`.
    let f5: FrameMutator = Box::new(|tx, ids| {
        tx.set_children(ids.scope_a, &[ids.base_node]);
        tx.set_children(ids.scope_b, &[ids.recycle_node, ids.synth_node]);
        tx.detach::<DebugId>(ids.scope_a);
    });
    step(&mut inc_rt, &pending, move |tx| {
        tx.set_children(ids.scope_a, &[ids.base_node]);
        tx.set_children(ids.scope_b, &[ids.recycle_node, ids.synth_node]);
        tx.detach::<DebugId>(ids.scope_a);
    });
    history.push(f5);
    check_oracle("frame 5 scoped reparent", &inc_rt, &inc_hook, &history, &ov_f3);

    // Frame 6: detach `Visual` and `Typography` on `base_node` (still overridden by motion + tokens).
    let f6: FrameMutator = Box::new(|tx, ids| {
        tx.detach::<Visual>(ids.base_node);
        tx.detach::<Typography>(ids.base_node);
    });
    step(&mut inc_rt, &pending, move |tx| {
        tx.detach::<Visual>(ids.base_node);
        tx.detach::<Typography>(ids.base_node);
    });
    history.push(f6);
    check_oracle("frame 6 detach base tables", &inc_rt, &inc_hook, &history, &ov_f3);

    // Frame 7: remove `recycle_node` and settle remaining overrides; Frame 8: recycle slot + reattach `Visual`.
    inc_hook.lock().unwrap().set_overrides(Vec::new());
    let f7: FrameMutator = Box::new(|tx, ids| {
        tx.remove(ids.recycle_node);
        tx.set_children(ids.scope_b, &[ids.synth_node]);
    });
    step(&mut inc_rt, &pending, move |tx| {
        tx.remove(ids.recycle_node);
        tx.set_children(ids.scope_b, &[ids.synth_node]);
    });
    history.push(f7);
    check_oracle("frame 7 remove + settle all", &inc_rt, &inc_hook, &history, &[]);

    let f8: FrameMutator = Box::new(|tx, ids| {
        let fresh = tx.create();
        tx.edit::<Layout>(fresh).width(Length::points(80.0)).height(Length::points(30.0));
        tx.edit::<Visual>(fresh).background(Rgba::rgb(77, 88, 99)).overflow_y(Overflow::Scroll);
        tx.edit::<Visual>(ids.base_node).background(Rgba::rgb(9, 8, 7)).border_radius(3.0);
        tx.set_children(ids.scope_b, &[ids.synth_node, fresh]);
    });
    step(&mut inc_rt, &pending, move |tx| {
        let fresh = tx.create();
        tx.edit::<Layout>(fresh).width(Length::points(80.0)).height(Length::points(30.0));
        tx.edit::<Visual>(fresh).background(Rgba::rgb(77, 88, 99)).overflow_y(Overflow::Scroll);
        tx.edit::<Visual>(ids.base_node).background(Rgba::rgb(9, 8, 7)).border_radius(3.0);
        tx.set_children(ids.scope_b, &[ids.synth_node, fresh]);
    });
    history.push(f8);
    check_oracle("frame 8 slot reuse + reattach", &inc_rt, &inc_hook, &history, &[]);

    // Frame 9: remove scoped theme anchor `scope_b` after moving `synth_node` out to `scope_a`.
    let f9: FrameMutator = Box::new(|tx, ids| {
        let _ = ids.scoped_pid;
        tx.set_children(ids.scope_b, &[]);
        tx.set_children(ids.scope_a, &[ids.base_node, ids.synth_node]);
        tx.remove(ids.scope_b);
        tx.set_children(NodeId::ROOT, &[ids.scope_a, ids.scroll_box]);
    });
    step(&mut inc_rt, &pending, move |tx| {
        tx.set_children(ids.scope_b, &[]);
        tx.set_children(ids.scope_a, &[ids.base_node, ids.synth_node]);
        tx.remove(ids.scope_b);
        tx.set_children(NodeId::ROOT, &[ids.scope_a, ids.scroll_box]);
    });
    history.push(f9);
    check_oracle("frame 9 remove scoped theme", &inc_rt, &inc_hook, &history, &[]);
}
