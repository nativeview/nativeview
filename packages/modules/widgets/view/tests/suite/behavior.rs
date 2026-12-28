//! End-to-end tests for `nativeview-widgets-view`:
//! 1. 24-entry `ViewWidgetProducer` -> `WidgetScenePublisher` -> Rust `SceneReader::open()`.
//! 2. Direct `WidgetActionCallExt::write_to(&mut tx, node)` and `.into_modifier()`.
//! 3. App-mode `WidgetDomainDispatcher` + `widget_press_action_for_domain` /
//!    `widget_toggle_action_for_domain` dispatch via `ReactiveSurface::dispatch_events`.
//! 4. Deferred mount-time `in_widget_batch_mode()` & `WidgetDomainDispatcher` resolution, oversized
//!    payload listener suppression, reactive `widget_action_effect`, and no-dirty identical inputs.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, NodeId as AbiNodeId, SceneFact, SurfaceId, TimestampUs};
use nativeview_reactive::{provide_context_in_scope, try_use_context, LocalSignal, ScopeId};
use nativeview_store::{FlatResource, NodeStore, NvTable};
use nativeview_tables::tables::Visual;
use nativeview_toggle::Toggle;
use nativeview_view::{Node, ReactiveSurface, Text};
use nativeview_widgets::{
    register_widget_tables, ImageAccentMode, NvWidgetBatch, WidgetAction, WidgetActionCall,
    WidgetActionCodec, WidgetActionPayload, WidgetActionRequest, WidgetActionResult,
    WidgetActionRouter, WidgetActionSpec, WidgetEntryInput, WidgetFamily, WidgetProducer,
    WidgetStyle, WidgetTimelineMeta, WidgetToggleActionCall, MAX_ACTION_PAYLOAD_BYTES,
    WIDGET_ACTION_CODEC_NV_CODEC, WIDGET_ACTION_TAKES_TOGGLE_BOOL, WIDGET_STYLE_ACCENTABLE,
    WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, WIDGET_STYLE_PRIVACY_SENSITIVE,
};
use nativeview_widgets_view::{
    provide_widget_domain, push_widget_toggle_event, use_widget_entry, widget_action_effect,
    widget_press_action_for_domain, widget_press_action_with, widget_rpc_press_action,
    widget_style, widget_toggle_action_for_domain, widget_toggle_action_with, ViewWidgetProducer,
    WidgetActionCallExt,
};

use super::common::{
    complete_task_rpc, find_node_by_test_id, make_todo_producer, quick_complete, set_todo_done,
    RustSceneReader, TodoOp, TodoState,
};

#[test]
fn end_to_end_24_entry_view_producer_publishes_valid_scenes_with_actions_and_style() {
    let producer = make_todo_producer();
    let timeline = producer
        .get_timeline("todos", WidgetFamily::SystemMedium, &[])
        .expect("timeline");
    assert_eq!(timeline.entries.len(), 24);

    let opts = producer
        .list_config_options("todos", "inb")
        .expect("config options");
    assert_eq!(opts.len(), 1);
    assert_eq!(opts[0].id, "inbox");

    let mut batch = NvWidgetBatch::begin_with(&producer, "todos", WidgetFamily::SystemMedium, &[])
        .expect("begin batch");

    let mut toggle_action_res_id = 0u32;
    let mut rpc_action_res_id = 0u32;

    for (idx, entry) in timeline.entries.iter().enumerate() {
        let view = *batch
            .render_entry_view(entry.effective_epoch_s, &entry.state_bytes)
            .expect("render entry");
        assert_eq!(view.frame_id, (idx + 1) as u64);

        let reader = RustSceneReader::open(&view).expect("Rust SceneReader::open");
        assert_eq!(reader.facts_count() as usize, SceneFact::ALL.len());

        let expected_title = format!("Hour {:02}:00", idx);
        let texts = reader.all_texts();
        assert!(
            texts.contains(&expected_title.as_str()),
            "entry {idx} missing `{expected_title}` in {texts:?}"
        );

        let style_tbl = reader
            .find_table(WidgetStyle::DESC.key)
            .expect("nv.widget.style published");
        assert_eq!(style_tbl.row_count, 1);
        let mut saw_card_style = false;
        for n in 1..reader.rows.len() {
            if let Some(words) = reader.table_row_words(style_tbl, n) {
                let flags = (words[0] & 0xFF) as u8;
                let mode = ((words[0] >> 8) & 0xFF) as u8;
                assert_eq!(
                    flags,
                    WIDGET_STYLE_ACCENTABLE
                        | WIDGET_STYLE_PRIVACY_SENSITIVE
                        | WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE
                );
                assert_eq!(mode, ImageAccentMode::Accented as u8);
                let visual_tbl = reader.find_table(Visual::DESC.key).expect("Visual table");
                assert!(reader.table_row_words(visual_tbl, n).is_some());
                saw_card_style = true;
            }
        }
        assert!(saw_card_style);

        let toggle_tbl = reader
            .find_table(Toggle::DESC.key)
            .expect("nv.toggle published");
        assert_eq!(toggle_tbl.row_count, 1);

        let action_tbl = reader
            .find_table(WidgetAction::DESC.key)
            .expect("nv.widget.action published");
        assert_eq!(action_tbl.row_count, 2);

        let mut saw_toggle_action = false;
        let mut saw_rpc_action = false;
        for n in 1..reader.rows.len() {
            if let Some(words) = reader.table_row_words(action_tbl, n) {
                let action_id = u64::from(words[0]) | (u64::from(words[1]) << 32);
                let schema_hash = u64::from(words[2]) | (u64::from(words[3]) << 32);
                let flags = (words[4] & 0xFF) as u8;
                let codec = ((words[4] >> 8) & 0xFF) as u8;
                let payload_res_id = words[7];
                if action_id == set_todo_done::ACTION_ID {
                    assert_eq!(schema_hash, set_todo_done::SCHEMA_HASH);
                    assert_eq!(flags, WIDGET_ACTION_TAKES_TOGGLE_BOOL);
                    assert_eq!(codec, WIDGET_ACTION_CODEC_NV_CODEC);
                    toggle_action_res_id = payload_res_id;
                    saw_toggle_action = true;
                } else if action_id == complete_task_rpc::ACTION_ID {
                    assert_eq!(schema_hash, complete_task_rpc::SCHEMA_HASH);
                    assert_eq!(flags, 0);
                    assert_eq!(codec, WIDGET_ACTION_CODEC_NV_CODEC);
                    rpc_action_res_id = payload_res_id;
                    saw_rpc_action = true;
                }
            }
        }
        assert!(saw_toggle_action && saw_rpc_action);
    }

    let (kind, raw_payload) = batch
        .resource_payload(toggle_action_res_id)
        .expect("toggle action resource payload");
    assert_eq!(kind, WidgetActionPayload::KIND.0);
    let canonical = WidgetActionPayload::decode_canonical_bytes(raw_payload)
        .expect("valid canonical WidgetActionPayload");
    let decoded_op = set_todo_done::decode_and_invoke(canonical, Some(true)).expect("decode");
    assert_eq!(decoded_op, TodoOp::SetDone { id: 42, done: true });

    let (rpc_kind, rpc_raw_payload) = batch
        .resource_payload(rpc_action_res_id)
        .expect("rpc action resource payload");
    assert_eq!(rpc_kind, WidgetActionPayload::KIND.0);
    let rpc_canonical = WidgetActionPayload::decode_canonical_bytes(rpc_raw_payload)
        .expect("valid canonical RPC WidgetActionPayload");

    let router = WidgetActionRouter::builder()
        .action::<TodoState>(set_todo_done::descriptor())
        .rpc(complete_task_rpc::descriptor())
        .build()
        .expect("build router");
    let tmp = std::env::temp_dir().join(format!("nv_wv_router_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let rpc_res = router
        .dispatch(
            &tmp,
            &WidgetActionRequest {
                action_id: nativeview_widgets::WidgetActionId(complete_task_rpc::ACTION_ID),
                schema_hash: complete_task_rpc::SCHEMA_HASH,
                payload: rpc_canonical.to_vec(),
                toggle_value: None,
                now_ns: 1_000_000,
            },
        )
        .expect("dispatch rpc action");
    assert!(matches!(rpc_res, WidgetActionResult::PerformHttp { .. }));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn direct_transaction_write_helpers_attach_style_and_action_rows() {
    register_widget_tables();
    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        widget_style().accentable().write_to(&mut tx, n);
        assert!(quick_complete(9).write_to(&mut tx, n));
        let mut changes = nativeview_store::ChangeSet::default();
        tx.commit_into(&mut changes);
        n
    };
    assert!(store.has::<WidgetStyle>(node));
    assert!(store.has::<WidgetAction>(node));
}

#[test]
fn app_mode_domain_actions_dispatch_press_and_toggle_through_surface_events() {
    register_widget_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::new(99, 0), || {
        // Build modifiers BEFORE `provide_widget_domain` runs to prove mount-time resolution!
        let toggle_mod = widget_toggle_action_for_domain::<TodoState>(set_todo_done(7));
        let press_mod = widget_press_action_for_domain::<TodoState>(quick_complete(7));
        assert!(toggle_mod.has_toggle_handler());
        assert!(press_mod.has_press_handler());

        let domain_sig: LocalSignal<TodoState> =
            try_use_context().expect("domain signal provided");
        let _ = provide_widget_domain(domain_sig);

        Node::new()
            .with(widget_style().accentable())
            .child(Text(move || {
                domain_sig.with(|s| format!("done={} clicks={}", s.done, s.completed_clicks))
            }))
            .child(Node::new().test_id("todo-toggle").with(toggle_mod))
            .child(
                Node::new()
                    .test_id("todo-btn")
                    .with(press_mod)
                    .child(Text("Complete")),
            )
            .child(
                Node::new()
                    .test_id("todo-rpc-btn")
                    .with(widget_rpc_press_action(complete_task_rpc(7)))
                    .child(Text("RPC Complete")),
            )
    });

    let domain_sig = surface.in_root_scope(|| {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, TodoState::default());
        provide_context_in_scope(ScopeId::ROOT, sig);
        sig
    });

    let _ = surface.reconcile(nativeview_abi::FrameId(1));

    let store = surface.store();
    let toggle_id = find_node_by_test_id(store, "todo-toggle").expect("toggle node");
    let button_id = find_node_by_test_id(store, "todo-btn").expect("button node");
    let rpc_btn_id = find_node_by_test_id(store, "todo-rpc-btn").expect("rpc button node");

    assert!(store.has::<WidgetAction>(toggle_id));
    assert!(store.has::<WidgetAction>(button_id));
    assert!(store.has::<WidgetAction>(rpc_btn_id));

    // Dispatch toggle(true) through `ReactiveSurface::dispatch_events`.
    let mut ev_toggle = EventBatchBuf::new();
    push_widget_toggle_event(
        &mut ev_toggle,
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(toggle_id.raw()),
        TimestampUs(0),
        true,
    );
    assert!(surface.dispatch_events(ev_toggle.as_validated()));
    let _ = surface.reconcile(nativeview_abi::FrameId(2));
    let state_after_toggle = surface.in_root_scope(|| domain_sig.peek());
    assert!(state_after_toggle.done);
    assert_eq!(state_after_toggle.completed_clicks, 0);

    // Dispatch toggle(false) through `ReactiveSurface::dispatch_events`.
    let mut ev_untoggle = EventBatchBuf::new();
    push_widget_toggle_event(
        &mut ev_untoggle,
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(toggle_id.raw()),
        TimestampUs(1),
        false,
    );
    assert!(surface.dispatch_events(ev_untoggle.as_validated()));
    let _ = surface.reconcile(nativeview_abi::FrameId(3));
    assert!(!surface.in_root_scope(|| domain_sig.peek()).done);

    // Click button -> `TodoOp::Complete { id: 7 }`.
    let mut ev_btn = EventBatchBuf::new();
    ev_btn.push_press(
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(button_id.raw()),
        TimestampUs(2),
        1.0,
        1.0,
    );
    assert!(surface.dispatch_events(ev_btn.as_validated()));
    let _ = surface.reconcile(nativeview_abi::FrameId(4));
    let state_after_btn = surface.in_root_scope(|| domain_sig.peek());
    assert!(state_after_btn.done);
    assert_eq!(state_after_btn.completed_clicks, 1);
}

#[test]
fn oversized_action_payload_detaches_table_and_does_not_attach_listeners() {
    register_widget_tables();
    let press_fired = Rc::new(Cell::new(false));
    let toggle_fired = Rc::new(Cell::new(false));
    let pf = Rc::clone(&press_fired);
    let tf = Rc::clone(&toggle_fired);

    let bad_spec = WidgetActionSpec {
        name: "test.oversized",
        action_id: nativeview_widgets::WidgetActionId(0xDEAD_BEEF),
        schema_hash: 0x1234,
        reload_kind: "",
        flags: 0,
        codec: WidgetActionCodec::NvCodec,
        route: "",
    };
    let oversized_payload = vec![0xABu8; MAX_ACTION_PAYLOAD_BYTES + 1];

    let mut surface = ReactiveSurface::new(SurfaceId::new(100, 0), move || {
        let bad_press = WidgetActionCall::new(bad_spec, oversized_payload.clone(), |_, _| Ok(()));
        let bad_toggle = WidgetToggleActionCall::new(bad_spec, oversized_payload, |_, _| Ok(()));
        Node::new()
            .child(
                Node::new()
                    .test_id("bad-press")
                    .with(widget_press_action_with(bad_press, move |()| pf.set(true))),
            )
            .child(
                Node::new()
                    .test_id("bad-toggle")
                    .with(widget_toggle_action_with(bad_toggle, move |()| tf.set(true))),
            )
    });

    let _ = surface.reconcile(nativeview_abi::FrameId(1));
    let p_id = find_node_by_test_id(surface.store(), "bad-press").expect("bad-press");
    let t_id = find_node_by_test_id(surface.store(), "bad-toggle").expect("bad-toggle");
    assert!(!surface.store().has::<WidgetAction>(p_id));
    assert!(!surface.store().has::<WidgetAction>(t_id));

    let mut ev = EventBatchBuf::new();
    ev.push_press(
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(p_id.raw()),
        TimestampUs(0),
        1.0,
        1.0,
    );
    push_widget_toggle_event(
        &mut ev,
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(t_id.raw()),
        TimestampUs(1),
        true,
    );
    assert!(!surface.dispatch_events(ev.as_validated()));
    assert!(!press_fired.get());
    assert!(!toggle_fired.get());
}

#[test]
fn reactive_widget_action_effect_updates_in_place_and_identical_entry_skips_dirtying() {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    let effect_runs = Arc::new(AtomicU32::new(0));
    let runs_for_view = Arc::clone(&effect_runs);

    let producer = ViewWidgetProducer::single(
        "reactive_actions",
        move || {
            let entry = use_widget_entry();
            let runs = Arc::clone(&runs_for_view);
            Node::new().child(
                Node::new()
                    .test_id("action-btn")
                    .with(widget_action_effect(move || {
                        runs.fetch_add(1, Ordering::Relaxed);
                        let id = entry.with(|s| s.effective_epoch_s as u64);
                        quick_complete(id)
                    })),
            )
        },
        |_, _| Ok(WidgetTimelineMeta::default()),
    );

    let mut session = producer
        .begin_batch("reactive_actions", WidgetFamily::SystemSmall, &[])
        .expect("begin batch");

    let input_a = WidgetEntryInput {
        kind: "reactive_actions",
        family: WidgetFamily::SystemSmall,
        config: &[],
        effective_epoch_s: 10,
        state_bytes: &[1],
    };
    let store0 = session.render_entry(&input_a).expect("entry 0");
    let btn0 = find_node_by_test_id(store0, "action-btn").expect("btn");
    let row0 = store0.try_row::<WidgetAction>(btn0).expect("action row 0");
    let payload0 = store0
        .resource::<WidgetActionPayload>(row0.payload())
        .expect("payload 0");
    assert_eq!(
        quick_complete::decode_and_invoke(payload0, None).expect("decode 0"),
        TodoOp::Complete { id: 10 }
    );
    let runs_after_0 = effect_runs.load(Ordering::Relaxed);

    // Identical input MUST NOT dirty downstream reactive subscribers!
    let _ = session.render_entry(&input_a).expect("identical entry");
    assert_eq!(
        effect_runs.load(Ordering::Relaxed),
        runs_after_0,
        "identical WidgetEntryInput must not re-run downstream subscribers"
    );

    // Changing input updates `nv.widget.action` in-place on the SAME NodeId without remounting!
    let input_b = WidgetEntryInput {
        effective_epoch_s: 25,
        ..input_a
    };
    let store1 = session.render_entry(&input_b).expect("entry 1");
    let btn1 = find_node_by_test_id(store1, "action-btn").expect("btn");
    assert_eq!(btn0, btn1, "action must update without remounting node");
    let row1 = store1.try_row::<WidgetAction>(btn1).expect("action row 1");
    let payload1 = store1
        .resource::<WidgetActionPayload>(row1.payload())
        .expect("payload 1");
    assert_eq!(
        quick_complete::decode_and_invoke(payload1, None).expect("decode 1"),
        TodoOp::Complete { id: 25 }
    );
    assert_eq!(effect_runs.load(Ordering::Relaxed), runs_after_0 + 1);
}

#[test]
fn action_built_outside_batch_mode_suppresses_listeners_when_mounted_inside_batch_session() {
    let press_fired = Rc::new(Cell::new(false));
    let pf = Rc::clone(&press_fired);
    // Construct the modifier strictly OUTSIDE any widget batch session / ReactiveRuntime!
    let prebuilt = std::cell::RefCell::new(Some(widget_press_action_with(
        quick_complete(77),
        move |_op| pf.set(true),
    )));
    assert!(prebuilt.borrow().as_ref().unwrap().has_press_handler());

    let mut session = nativeview_widgets_view::ViewWidgetBatchSession::new(
        move || {
            let m = prebuilt.borrow_mut().take().expect("prebuilt modifier");
            Node::new().test_id("batch-btn").with(m)
        },
        "batch_test",
        WidgetFamily::SystemSmall,
        &[],
        None,
    );

    let input = WidgetEntryInput {
        kind: "batch_test",
        family: WidgetFamily::SystemSmall,
        config: &[],
        effective_epoch_s: 1,
        state_bytes: &[],
    };
    let btn_id = {
        use nativeview_widgets::WidgetBatchSession as _;
        let store = session.render_entry(&input).expect("render batch entry");
        let id = find_node_by_test_id(store, "batch-btn").expect("batch-btn");
        assert!(store.has::<WidgetAction>(id));
        id
    };

    let mut ev = EventBatchBuf::new();
    ev.push_press(
        session.surface().surface_id(),
        AbiNodeId::from_raw_or_null(btn_id.raw()),
        TimestampUs(0),
        1.0,
        1.0,
    );
    assert!(
        !session.surface_mut().dispatch_events(ev.as_validated()),
        "modifier mounted inside ViewWidgetBatchSession must stay table-only with no app listener"
    );
    assert!(!press_fired.get());
}

#[test]
fn widget_style_builder_key_u64_and_key_str_write_stable_node_key() {
    register_widget_tables();
    let expected_hash = nativeview_widgets::hash::xxh64(b"moon-orb", 0);
    assert_ne!(expected_hash, 0);
    let mut surface = ReactiveSurface::new(SurfaceId::new(101, 0), move || {
        Node::new()
            .child(
                Node::new()
                    .test_id("keyed-str")
                    .with(widget_style().accentable().key_str("moon-orb")),
            )
            .child(
                Node::new()
                    .test_id("keyed-u64")
                    .with(widget_style().key_u64(0x1234_5678_9ABC_DEF0)),
            )
    });
    let _ = surface.reconcile(nativeview_abi::FrameId(1));
    let store = surface.store();

    let str_node = find_node_by_test_id(store, "keyed-str").expect("keyed-str");
    let str_row = store.try_row::<WidgetStyle>(str_node).expect("WidgetStyle row");
    assert_eq!(str_row.node_key(), expected_hash);
    assert_eq!(str_row.style_flags().0, WIDGET_STYLE_ACCENTABLE);

    let u64_node = find_node_by_test_id(store, "keyed-u64").expect("keyed-u64");
    let u64_row = store.try_row::<WidgetStyle>(u64_node).expect("WidgetStyle row");
    assert_eq!(u64_row.node_key(), 0x1234_5678_9ABC_DEF0);
}

#[test]
fn widget_style_builder_writes_transitions_monospaced_and_clamped_animation() {
    register_widget_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::new(102, 0), || {
        Node::new().test_id("animated-counter").with(
            widget_style()
                .monospaced_digit()
                .content_transition(nativeview_widgets_view::WidgetContentTransition::NumericText)
                .presence_transition(
                    nativeview_widgets_view::WidgetPresenceTransition::PushLeading,
                )
                .anim_duration_ms(3_500)
                .anim_curve(nativeview_widgets_view::WidgetAnimCurve::SpringBouncy)
                .key_str("countdown"),
        )
    });
    let _ = surface.reconcile(nativeview_abi::FrameId(1));
    let store = surface.store();

    let node = find_node_by_test_id(store, "animated-counter").expect("animated-counter");
    let row = store.try_row::<WidgetStyle>(node).expect("WidgetStyle row");
    assert_eq!(
        row.style_flags().0,
        nativeview_widgets::WIDGET_STYLE_MONOSPACED_DIGIT
    );
    assert_eq!(
        row.content_transition(),
        nativeview_widgets::WidgetContentTransition::NumericText
    );
    assert_eq!(
        row.presence_transition(),
        nativeview_widgets::WidgetPresenceTransition::PushLeading
    );
    assert_eq!(
        row.anim_duration_ms().0,
        nativeview_widgets::MAX_WIDGET_ANIM_DURATION_MS
    );
    assert_eq!(
        row.anim_curve(),
        nativeview_widgets::WidgetAnimCurve::SpringBouncy
    );
}
