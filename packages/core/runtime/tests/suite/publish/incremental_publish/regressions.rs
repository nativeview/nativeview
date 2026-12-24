//! Targeted regression tests covering every review finding from Phase 1 Slice 1.1b:
//! - Blocker 1: stale `DenseVisualShadow` cache when removing the last visually-overridden node.
//! - Important 3: `NodeId::ROOT` `Display::None` toggle invalidating `prepare_layout_box_kinds`.
//! - Important 4: `finalize_shadow_rows` `NodeRow::table_set` updates for zero-effect tables.
//! - Important 5: `ScrollContainerIndex` with `StateRules` / `ContainerRules` and hook removal + re-add.
//! - Same-frame remove + create slot reuse, `dirty_owners`/`detached_owners`, scoped theme removal,
//!   nested theme scopes, and `.group` ancestor reparenting.

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, NodeId, NvScrollContainer, RawPointerInput, SurfaceId,
    TimestampUs, NV_BOX_KIND_BOX, NV_BOX_KIND_NONE, NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::{
    NodePublishOverride, OVERRIDE_BACKGROUND, OVERRIDE_TEXT_COLOR, OVERRIDE_TRANSLATE_X,
};
use nativeview_store::{
    ChangeSet, Length, NodeStore, NvTable, Rgba, RowPatch, SemanticColorBindings,
    SemanticColorSlot, TokenPaletteId,
};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    core_realization_order, ContainerType, DebugId, Display, FlexDirection, Interaction,
    InteractionEvent, Layout, Overflow, Responsive, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_tables::StylePatchExt;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

use super::{
    palette, read_detached_owners, read_dirty_owners, read_table_set, read_words, step, HookState,
    ScriptedApp, TestHook, VP,
};

fn push_mouse(buf: &mut EventBatchBuf, ts: u64, x: f32, y: f32) {
    buf.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(ts),
        event: InteractionEvent::PointerMove,
        x,
        y,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
}

#[test]
fn blocker1_removing_last_visual_override_invalidates_shadow_cache() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (old_b_bg, new_b_bg, override_bg) = (
        Rgba::rgb(10, 20, 30),
        Rgba::rgb(210, 120, 40),
        ColorRgba::rgb(250, 10, 180),
    );

    let (node_a, node_b, node_c, dormant_resp) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(VP.width)).height(Length::points(VP.height));
        let (node_a, node_b, node_c, dormant_resp) =
            (tx.create(), tx.create(), tx.create(), tx.create());
        for &n in &[node_a, node_b, node_c, dormant_resp] {
            tx.edit::<Layout>(n).width(Length::points(80.0)).height(Length::points(40.0));
        }
        tx.edit::<Visual>(node_a).background(Rgba::rgb(1, 2, 3));
        tx.edit::<Visual>(node_b).background(old_b_bg).border_radius(2.0);
        tx.edit::<Visual>(node_c).background(Rgba::rgb(4, 5, 6));
        // Dormant responsive rule keeps `PublishOverrideBuffers::apply` on the incremental path
        // even when `visual_active` becomes empty.
        let p = RowPatch::new().bg(ColorRgba::rgb(99, 99, 99));
        tx.edit::<Responsive>(dormant_resp).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::media(MediaQuery::max_width(100)), p),
        ])));
        tx.set_children(NodeId::ROOT, &[node_a, node_b, node_c, dormant_resp]);
        tx.commit_into(&mut changes);
        (node_a, node_b, node_c, dormant_resp)
    };

    let hook_state = Arc::new(Mutex::new(HookState::default()));
    hook_state.lock().unwrap().set_overrides(vec![NodePublishOverride {
        node: node_a,
        mask: OVERRIDE_BACKGROUND,
        background: override_bg,
        ..NodePublishOverride::default()
    }]);
    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state), capture_containers: false }))
        .build();
    assert!(rt.tick(0.0).expect("frame 1"));
    {
        let g = rt.acquire_scene().unwrap();
        assert_eq!(Visual::BACKGROUND.get(&read_words::<Visual>(g.view(), node_a).unwrap()), Rgba::from(override_bg));
        assert_eq!(Visual::BACKGROUND.get(&read_words::<Visual>(g.view(), node_b).unwrap()), old_b_bg);
    }

    // Frame 2: remove the ONLY visually-overridden node (`node_a`) and clear its motion override,
    // while simultaneously mutating `node_b`'s `Visual`.
    hook_state.lock().unwrap().set_overrides(Vec::new());
    step(&mut rt, &pending, move |tx| {
        tx.remove(node_a);
        tx.set_children(NodeId::ROOT, &[node_b, node_c, dormant_resp]);
        tx.edit::<Visual>(node_b).background(new_b_bg).border_radius(16.0);
    });
    // Frame 3: mutate `node_b` again while no Visual override is active.
    let final_b_bg = Rgba::rgb(33, 222, 111);
    step(&mut rt, &pending, move |tx| {
        tx.edit::<Visual>(node_b).background(final_b_bg).border_radius(22.0);
    });

    // Frame 4: re-enable a `Visual` override on `node_c`; `node_b` MUST publish `final_b_bg` / 22.0
    // (never stale `old_b_bg` / 2.0 from Frame 1's cached `DenseVisualShadow`).
    hook_state.lock().unwrap().set_overrides(vec![NodePublishOverride {
        node: node_c,
        mask: OVERRIDE_BACKGROUND,
        background: override_bg,
        ..NodePublishOverride::default()
    }]);
    assert!(rt.tick(0.016).expect("frame 4"));
    {
        let g = rt.acquire_scene().unwrap();
        let v = g.view();
        assert_eq!(Visual::BACKGROUND.get(&read_words::<Visual>(v, node_c).unwrap()), Rgba::from(override_bg));
        let bv = read_words::<Visual>(v, node_b).expect("node_b visual");
        assert_eq!(Visual::BACKGROUND.get(&bv), final_b_bg);
        assert_eq!(Visual::BORDER_RADIUS.get(&bv), 22.0);
    }
}

#[test]
fn zero_effect_table_attach_detach_updates_shadow_node_row_table_set() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (_synth_node, target) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette(
            ColorRgba::rgb(15, 25, 35),
            ColorRgba::rgb(240, 240, 240),
            ColorRgba::rgb(60, 60, 60),
        ));
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(VP.width)).height(Length::points(VP.height));
        let (synth_node, target) = (tx.create(), tx.create());
        tx.edit::<Layout>(synth_node).width(Length::points(60.0)).height(Length::points(30.0));
        // Bind `background` without a base `Visual` row so `PublishOverrideBuffers::rows_active` is true.
        tx.set_semantic_colors(synth_node, SemanticColorBindings {
            background: SemanticColorSlot::role(0),
            ..SemanticColorBindings::EMPTY
        });
        tx.edit::<Layout>(target).width(Length::points(60.0)).height(Length::points(30.0));
        tx.set_children(NodeId::ROOT, &[synth_node, target]);
        tx.commit_into(&mut changes);
        (synth_node, target)
    };

    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::ROOT).viewport(VP).app(Box::new(app)).build();
    assert!(rt.tick(0.0).expect("init"));

    let debug_slot = DebugId::slot().0 as usize;
    let has_debug_bit = |rt: &SurfaceRuntime| {
        let g = rt.acquire_scene().unwrap();
        let ts = read_table_set(g.view(), target).unwrap();
        (ts[debug_slot >> 5] & (1u32 << (debug_slot & 31))) != 0
    };
    assert!(!has_debug_bit(&rt));

    // Default-attach `DebugId` with zero field writes (zero effect mask -> absent from `changes.touched`).
    step(&mut rt, &pending, move |tx| { let _ = tx.edit::<DebugId>(target); });
    assert!(has_debug_bit(&rt), "zero-effect table attach must update shadow NvNodeRow::table_set");

    // Detach `DebugId` -> bit must clear on shadow `NvNodeRow::table_set`.
    step(&mut rt, &pending, move |tx| { tx.detach::<DebugId>(target); });
    assert!(!has_debug_bit(&rt), "zero-effect table detach must clear shadow NvNodeRow::table_set");
}

#[test]
fn same_frame_remove_and_create_slot_reuse_publishes_clean_fresh_node() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let tok_bg = ColorRgba::rgb(20, 40, 80);
    let fresh_bg = Rgba::rgb(200, 150, 50);

    let (anchor, victim) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette(tok_bg, ColorRgba::WHITE, ColorRgba::BLACK));
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(VP.width)).height(Length::points(VP.height));
        let (anchor, victim) = (tx.create(), tx.create());
        tx.edit::<Layout>(anchor).width(Length::points(80.0)).height(Length::points(40.0));
        tx.set_semantic_colors(anchor, SemanticColorBindings {
            background: SemanticColorSlot::role(0),
            ..SemanticColorBindings::EMPTY
        });
        tx.edit::<Layout>(victim).width(Length::points(80.0)).height(Length::points(40.0));
        tx.set_semantic_colors(victim, SemanticColorBindings {
            background: SemanticColorSlot::role(0),
            ..SemanticColorBindings::EMPTY
        });
        tx.set_children(NodeId::ROOT, &[anchor, victim]);
        tx.commit_into(&mut changes);
        (anchor, victim)
    };

    let hook_state = Arc::new(Mutex::new(HookState::default()));
    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state), capture_containers: false }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    // Within ONE publish tick: app removes `victim` (committing & recycling `victim.index()`),
    // then `TestHook::tick` immediately calls `tx.create()` before `commit_and_publish_for_tick`
    // so `merged_changes` carries both `removed: [victim]` and `created: [fresh]` at the SAME index!
    let fresh_slot = Arc::new(Mutex::new(NodeId::NULL));
    let fresh_out = Arc::clone(&fresh_slot);
    hook_state.lock().unwrap().schedule_tick_tx(move |tx| {
        let fresh = tx.create();
        tx.edit::<Layout>(fresh).width(Length::points(90.0)).height(Length::points(50.0));
        tx.edit::<Visual>(fresh).background(fresh_bg).border_radius(7.0);
        tx.set_children(NodeId::ROOT, &[anchor, fresh]);
        *fresh_out.lock().unwrap() = fresh;
    });
    step(&mut rt, &pending, move |tx| {
        tx.remove(victim);
        tx.set_children(NodeId::ROOT, &[anchor]);
    });

    let fresh = *fresh_slot.lock().unwrap();
    assert_eq!(fresh.index(), victim.index(), "must recycle exact NodeIndex within same publish tick");
    assert_ne!(fresh, victim, "generation must bump");

    let g = rt.acquire_scene().unwrap();
    let v = g.view();
    let vis = read_words::<Visual>(v, fresh).expect("fresh visual");
    assert_eq!(Visual::BACKGROUND.get(&vis), fresh_bg, "fresh node must not inherit dead victim's token override");
    assert_eq!(Visual::BORDER_RADIUS.get(&vis), 7.0);
    assert_eq!(Visual::BACKGROUND.get(&read_words::<Visual>(v, anchor).unwrap()), Rgba::from(tok_bg));
}

#[test]
fn dirty_owners_and_detached_owners_track_incremental_overrides_and_settles() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (with_base, synthetic) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(VP.width)).height(Length::points(VP.height));
        let (with_base, synthetic) = (tx.create(), tx.create());
        tx.edit::<Layout>(with_base).width(Length::points(80.0)).height(Length::points(40.0));
        tx.edit::<Visual>(with_base).background(Rgba::rgb(10, 10, 10));
        tx.edit::<Transform>(with_base).translate_x(1.0);
        tx.edit::<Typography>(with_base).color(Rgba::rgb(20, 20, 20));
        tx.edit::<Layout>(synthetic).width(Length::points(80.0)).height(Length::points(40.0));
        tx.set_children(NodeId::ROOT, &[with_base, synthetic]);
        tx.commit_into(&mut changes);
        (with_base, synthetic)
    };

    let hook_state = Arc::new(Mutex::new(HookState::default()));
    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state), capture_containers: false }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    // 1. Activate overrides on both nodes -> both appear in `dirty_owners`, none in `detached_owners`.
    let ov1 = vec![
        NodePublishOverride {
            node: with_base,
            mask: OVERRIDE_BACKGROUND | OVERRIDE_TRANSLATE_X | OVERRIDE_TEXT_COLOR,
            background: ColorRgba::rgb(100, 0, 0),
            transform: Transform2D::translate(10.0, 0.0),
            text_color: ColorRgba::rgb(200, 200, 0),
            ..NodePublishOverride::default()
        },
        NodePublishOverride {
            node: synthetic,
            mask: OVERRIDE_BACKGROUND | OVERRIDE_TRANSLATE_X | OVERRIDE_TEXT_COLOR,
            background: ColorRgba::rgb(0, 100, 0),
            transform: Transform2D::translate(20.0, 0.0),
            text_color: ColorRgba::rgb(0, 200, 200),
            ..NodePublishOverride::default()
        },
    ];
    hook_state.lock().unwrap().set_overrides(ov1.clone());
    assert!(rt.tick(0.016).expect("ov1"));
    {
        let g = rt.acquire_scene().unwrap();
        let v = g.view();
        for slot in [Visual::slot(), Transform::slot(), Typography::slot()] {
            let mut dirty = read_dirty_owners(v, slot);
            dirty.sort_by_key(|n| n.raw());
            assert_eq!(dirty, vec![with_base, synthetic], "slot {slot:?} dirty_owners");
            assert!(read_detached_owners(v, slot).is_empty(), "slot {slot:?} detached_owners");
        }
    }

    // 2. Identical override values on next frame -> empty `dirty_owners` & `detached_owners`.
    hook_state.lock().unwrap().set_overrides(ov1);
    assert!(rt.tick(0.032).expect("noop"));
    {
        let g = rt.acquire_scene().unwrap();
        let v = g.view();
        for slot in [Visual::slot(), Transform::slot(), Typography::slot()] {
            assert!(read_dirty_owners(v, slot).is_empty(), "unchanged slot {slot:?} dirty");
            assert!(read_detached_owners(v, slot).is_empty(), "unchanged slot {slot:?} detached");
        }
    }

    // 3. Mutate ONLY `with_base` visual & transform -> only `with_base` is dirty on those slots.
    hook_state.lock().unwrap().set_overrides(vec![
        NodePublishOverride {
            node: with_base,
            mask: OVERRIDE_BACKGROUND | OVERRIDE_TRANSLATE_X | OVERRIDE_TEXT_COLOR,
            background: ColorRgba::rgb(150, 0, 0),
            transform: Transform2D::translate(30.0, 0.0),
            text_color: ColorRgba::rgb(200, 200, 0),
            ..NodePublishOverride::default()
        },
        NodePublishOverride {
            node: synthetic,
            mask: OVERRIDE_BACKGROUND | OVERRIDE_TRANSLATE_X | OVERRIDE_TEXT_COLOR,
            background: ColorRgba::rgb(0, 100, 0),
            transform: Transform2D::translate(20.0, 0.0),
            text_color: ColorRgba::rgb(0, 200, 200),
            ..NodePublishOverride::default()
        },
    ]);
    assert!(rt.tick(0.048).expect("update"));
    {
        let g = rt.acquire_scene().unwrap();
        let v = g.view();
        assert_eq!(read_dirty_owners(v, Visual::slot()), vec![with_base]);
        assert_eq!(read_dirty_owners(v, Transform::slot()), vec![with_base]);
        assert!(read_dirty_owners(v, Typography::slot()).is_empty());
    }

    // 4. Settle both nodes (including explicit duplicate settled_* entries to exercise dedup):
    //    `with_base` restores its base row -> `dirty_owners`;
    //    `synthetic` had no base row -> `detached_owners`.
    hook_state.lock().unwrap().set_overrides_and_settled(
        Vec::new(),
        vec![with_base, synthetic, synthetic],
        vec![with_base, synthetic, with_base],
        vec![with_base, synthetic, synthetic],
    );
    assert!(rt.tick(0.064).expect("settle"));
    {
        let g = rt.acquire_scene().unwrap();
        let v = g.view();
        for slot in [Visual::slot(), Transform::slot(), Typography::slot()] {
            assert_eq!(read_dirty_owners(v, slot), vec![with_base], "settle dirty {slot:?}");
            assert_eq!(read_detached_owners(v, slot), vec![synthetic], "settle detached {slot:?}");
        }
    }
    let _ = pending;
}

#[test]
fn scroll_containers_state_rules_container_rules_and_hook_remove_readd() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (hover_box, cq_parent, cq_child, plain_box) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height))
            .flex_direction(FlexDirection::Column);

        let hover_box = tx.create();
        tx.edit::<Layout>(hover_box).width(Length::points(120.0)).height(Length::points(60.0));
        let mut hp = RowPatch::new();
        hp.set(Visual::OVERFLOW_Y, Overflow::Scroll);
        tx.edit::<Interaction>(hover_box).listen(InteractionEvent::PointerMove);
        tx.set_resource(
            hover_box,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                hp,
            )])),
        );

        let cq_parent = tx.create();
        tx.edit::<Layout>(cq_parent)
            .width(Length::points(400.0))
            .height(Length::points(80.0))
            .container_type(ContainerType::InlineSize);
        let cq_child = tx.create();
        tx.edit::<Layout>(cq_child).width(Length::points(100.0)).height(Length::points(60.0));
        let mut cp = RowPatch::new();
        cp.set(Visual::OVERFLOW_Y, Overflow::Scroll);
        tx.edit::<Responsive>(cq_child).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::max_width(250)), cp),
        ])));
        tx.set_children(cq_parent, &[cq_child]);

        let plain_box = tx.create();
        tx.edit::<Layout>(plain_box).width(Length::points(100.0)).height(Length::points(60.0));

        tx.set_children(NodeId::ROOT, &[hover_box, cq_parent, plain_box]);
        tx.commit_into(&mut changes);
        (hover_box, cq_parent, cq_child, plain_box)
    };

    let hook_state = Arc::new(Mutex::new(HookState::default()));
    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::ROOT).viewport(VP).app(Box::new(app)).build();
    let (hook_id, _) = rt
        .add_tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state), capture_containers: true }))
        .expect("add hook");
    assert!(rt.tick(0.0).expect("init"));

    let ids = |st: &Arc<Mutex<HookState>>| -> Vec<NodeId> {
        st.lock().unwrap().containers.iter().map(|c: &NvScrollContainer| c.node_id).collect()
    };
    assert!(ids(&hook_state).is_empty());

    // 1. Hover `hover_box` (at x=30, y=30) -> enters `ScrollContainerIndex`.
    let mut evs = EventBatchBuf::new();
    push_mouse(&mut evs, 10, 30.0, 30.0);
    assert!(rt.dispatch_events_with_outcome(evs.as_validated()).unwrap().scene_dirty);
    assert!(rt.tick(0.016).expect("hover tick"));
    assert_eq!(ids(&hook_state), vec![hover_box]);

    // 2. Shrink `cq_parent` below 250px -> `cq_child` enters `ScrollContainerIndex`.
    step(&mut rt, &pending, move |tx| { tx.edit::<Layout>(cq_parent).width(Length::points(200.0)); });
    let mut expected = vec![hover_box, cq_child];
    expected.sort_by_key(|n| n.raw());
    assert_eq!(ids(&hook_state), expected);

    // 3. Remove ALL tick hooks, mutate overflow & rules while 0 hooks are registered, then re-add
    //    a tick hook: it MUST see the exact updated `ScrollContainerIndex` immediately on seed!
    assert!(rt.remove_tick_hook(hook_id).expect("remove hook"));
    step(&mut rt, &pending, move |tx| {
        tx.edit::<Visual>(plain_box).overflow_y(Overflow::Scroll);
        tx.edit::<Layout>(cq_parent).width(Length::points(400.0));
    });
    let hook_state2 = Arc::new(Mutex::new(HookState::default()));
    let _ = rt
        .add_tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state2), capture_containers: true }))
        .expect("re-add hook");
    let mut expected2 = vec![hover_box, plain_box];
    expected2.sort_by_key(|n| n.raw());
    assert_eq!(ids(&hook_state2), expected2, "re-added hook must receive fresh ScrollContainerIndex");
}

#[test]
fn scoped_theme_anchor_removal_nested_scopes_and_group_ancestor_reparenting() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (root_bg, outer_bg, inner_bg, group_hover_bg) = (
        ColorRgba::rgb(10, 10, 10),
        ColorRgba::rgb(40, 80, 160),
        ColorRgba::rgb(180, 40, 120),
        ColorRgba::rgb(20, 220, 80),
    );

    let (outer, inner, leaf, grp_a, grp_b, grp_child) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette(root_bg, ColorRgba::WHITE, ColorRgba::BLACK));
        let outer_pid = tx.alloc_scoped_token_palette(
            Some(TokenPaletteId::ROOT),
            Some("outer"),
            palette(outer_bg, ColorRgba::WHITE, ColorRgba::BLACK),
        );
        let inner_pid = tx.alloc_scoped_token_palette(
            Some(outer_pid),
            Some("inner"),
            palette(inner_bg, ColorRgba::WHITE, ColorRgba::BLACK),
        );
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height))
            .flex_direction(FlexDirection::Column);

        let (outer, inner, leaf) = (tx.create(), tx.create(), tx.create());
        for &n in &[outer, inner, leaf] {
            tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(40.0));
        }
        tx.bind_node_token_palette(outer, outer_pid);
        tx.bind_node_token_palette(inner, inner_pid);
        tx.set_semantic_colors(leaf, SemanticColorBindings {
            background: SemanticColorSlot::role(0),
            ..SemanticColorBindings::EMPTY
        });
        tx.set_children(inner, &[leaf]);
        tx.set_children(outer, &[inner]);

        let (grp_a, grp_b, grp_child) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(grp_a).width(Length::points(120.0)).height(Length::points(60.0));
        tx.edit::<Interaction>(grp_a).is_group(true).listen(InteractionEvent::PointerMove);
        tx.edit::<Layout>(grp_b).width(Length::points(120.0)).height(Length::points(60.0));
        tx.edit::<Interaction>(grp_b).is_group(true).listen(InteractionEvent::PointerMove);
        tx.edit::<Layout>(grp_child).width(Length::points(80.0)).height(Length::points(30.0));
        tx.edit::<Visual>(grp_child).background(Rgba::rgb(5, 5, 5));
        let gp = RowPatch::new().bg(group_hover_bg);
        tx.set_resource(
            grp_child,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::GROUP_HOVER),
                gp,
            )])),
        );
        tx.set_children(grp_a, &[grp_child]);

        tx.set_children(NodeId::ROOT, &[outer, grp_a, grp_b]);
        tx.commit_into(&mut changes);
        (outer, inner, leaf, grp_a, grp_b, grp_child)
    };

    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::ROOT).viewport(VP).app(Box::new(app)).build();
    assert!(rt.tick(0.0).expect("init"));

    let bg_of = |rt: &SurfaceRuntime, id: NodeId| {
        Visual::BACKGROUND.get(&read_words::<Visual>(rt.acquire_scene().unwrap().view(), id).unwrap())
    };
    assert_eq!(bg_of(&rt, leaf), Rgba::from(inner_bg));

    // Reparent `leaf` from `inner` up to `outer` and remove scoped anchor `inner` -> falls back to `outer_bg`.
    step(&mut rt, &pending, move |tx| {
        tx.set_children(inner, &[]);
        tx.set_children(outer, &[leaf]);
        tx.remove(inner);
    });
    assert_eq!(bg_of(&rt, leaf), Rgba::from(outer_bg));

    // Reparent `leaf` to `ROOT` and remove `outer` -> falls back to `root_bg`.
    step(&mut rt, &pending, move |tx| {
        tx.set_children(outer, &[]);
        tx.set_children(NodeId::ROOT, &[leaf, grp_a, grp_b]);
        tx.remove(outer);
    });
    assert_eq!(bg_of(&rt, leaf), Rgba::from(root_bg));

    // Hover `grp_b` (y in 100..160 since leaf=40, grp_a=60, grp_b=60); `grp_child` is under `grp_a` so not hovered.
    let mut evs = EventBatchBuf::new();
    push_mouse(&mut evs, 10, 40.0, 120.0);
    assert!(rt.dispatch_events_with_outcome(evs.as_validated()).unwrap().scene_dirty);
    assert!(rt.tick(0.016).expect("hover grp_b"));
    assert_eq!(bg_of(&rt, grp_child), Rgba::rgb(5, 5, 5));

    // Reparent `grp_child` under hovered `.group` ancestor `grp_b` -> picks up `GROUP_HOVER` immediately!
    step(&mut rt, &pending, move |tx| {
        tx.set_children(grp_a, &[]);
        tx.set_children(grp_b, &[grp_child]);
    });
    assert_eq!(bg_of(&rt, grp_child), Rgba::from(group_hover_bg));
}

#[test]
fn root_display_none_toggle_invalidates_prepare_layout_box_kinds() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let child = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(VP.width)).height(Length::points(VP.height));
        let child = tx.create();
        tx.edit::<Layout>(child).width(Length::points(120.0)).height(Length::points(80.0));
        tx.set_children(NodeId::ROOT, &[child]);
        tx.commit_into(&mut changes);
        child
    };

    let hook_state = Arc::new(Mutex::new(HookState::default()));
    let (app, pending) = ScriptedApp::new(store, changes);
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(VP)
        .app(Box::new(app))
        .tick_hook(Box::new(TestHook { state: Arc::clone(&hook_state), capture_containers: false }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    let kind_of = |id: NodeId| {
        hook_state.lock().unwrap().layout_box_kinds.get(id.index()).copied().unwrap_or(NV_BOX_KIND_NONE)
    };
    assert_eq!(kind_of(NodeId::ROOT), NV_BOX_KIND_BOX);
    assert_eq!(kind_of(child), NV_BOX_KIND_BOX);

    // Toggle `NodeId::ROOT` to `Display::None` -> `prepare_layout_box_kinds` must invalidate and mark both NONE.
    step(&mut rt, &pending, |tx| { tx.edit::<Layout>(NodeId::ROOT).display(Display::None); });
    assert_eq!(kind_of(NodeId::ROOT), NV_BOX_KIND_NONE);
    assert_eq!(kind_of(child), NV_BOX_KIND_NONE);

    // Toggle `NodeId::ROOT` back to `Display::Flex` -> both return to BOX.
    step(&mut rt, &pending, |tx| { tx.edit::<Layout>(NodeId::ROOT).display(Display::Flex); });
    assert_eq!(kind_of(NodeId::ROOT), NV_BOX_KIND_BOX);
    assert_eq!(kind_of(child), NV_BOX_KIND_BOX);
}
