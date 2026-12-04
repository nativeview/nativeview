//! End-to-end tests for `nativeview-widgets-dioxus`:
//! 1. 24-entry `DioxusWidgetProducer` -> `WidgetScenePublisher` -> Rust `SceneReader::open()`.
//! 2. `CountingAlloc` steady-state batch reuse verification.
//! 3. `#[widget_action]` / `#[widget_rpc]` wired onto real `nativeview-ui::Button` & `nativeview-ui::Switch`,
//!    plus zero-wrapper `Card { nv_table: widget_style().accentable().into(), ... }`.

mod common;

use dioxus_core_macro::{component, rsx};
use dioxus_signals::{ReadableExt, Signal};
use nativeview_abi::{EventBatchBuf, FrameId, NodeId as AbiNodeId, SceneFact, SurfaceId, TimestampUs};
use nativeview_dioxus::prelude::*;
use nativeview_store::{FlatResource, NvTable};
use nativeview_tables::tables::Visual;
use nativeview_test_support::measure_allocs;
use nativeview_toggle::Toggle;
use nativeview_ui::{Button, Card, Switch};
use nativeview_widgets::{
    ImageAccentMode, NvWidgetBatch, WidgetAction, WidgetActionPayload, WidgetActionRequest,
    WidgetActionResult, WidgetActionRouter, WidgetEntryInput, WidgetFamily, WidgetProducer,
    WidgetScenePublisher, WidgetStyle, WidgetTimelineMeta, WIDGET_ACTION_CODEC_NV_CODEC,
    WIDGET_ACTION_TAKES_TOGGLE_BOOL, WIDGET_STYLE_ACCENTABLE,
    WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, WIDGET_STYLE_PRIVACY_SENSITIVE,
};
use nativeview_widgets_dioxus::{
    press_action_for_domain, provide_widget_domain, rpc_press_action, toggle_action_for_domain,
    use_widget_entry, widget_style, DioxusWidgetProducer,
};

use common::{
    complete_task_rpc, find_node_by_test_id, make_todo_producer, quick_complete, set_todo_done,
    RustSceneReader, TodoOp, TodoState,
};

nativeview_test_support::install_counting_allocator!();

#[component]
fn LightweightTimelineWidget() -> Element {
    let entry = use_widget_entry();
    let snap = entry.read();
    let label = match snap.effective_epoch_s % 4 {
        0 => "00:00",
        1 => "01:00",
        2 => "02:00",
        _ => "03:00",
    };

    rsx! {
        view {
            nv_table: widget_style().container_relative_shape().accentable(),
            text { "{label}" }
        }
    }
}

#[test]
fn end_to_end_24_entry_dioxus_producer_publishes_valid_scenes_with_actions_and_style() {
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

        // Verify `nv.widget.style` was attached directly onto `Card` (zero wrapper views).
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

        // Verify `nv.toggle` on `Switch`.
        let toggle_tbl = reader
            .find_table(Toggle::DESC.key)
            .expect("nv.toggle published");
        assert_eq!(toggle_tbl.row_count, 1);

        // Verify both `nv.widget.action` rows (Switch local action + Button RPC action).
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

    // Verify canonical `WidgetActionPayload` resource round-trip through `NvWidgetBatch` and
    // `WidgetActionRouter`.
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
    let tmp = std::env::temp_dir().join(format!("nv_wd_router_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let rpc_res = router
        .dispatch(
            &tmp,
            &WidgetActionRequest {
                action_id: complete_task_rpc::ACTION_ID,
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
fn dioxus_batch_session_reuses_slabs_with_bounded_steady_state_allocs() {
    let producer = DioxusWidgetProducer::single("clock", LightweightTimelineWidget, |_, _| {
        Ok(WidgetTimelineMeta::default())
    });

    let mut session = producer
        .begin_batch("clock", WidgetFamily::SystemSmall, &[])
        .expect("begin batch");
    let mut publisher = WidgetScenePublisher::new();

    let mut input = WidgetEntryInput {
        kind: "clock",
        family: WidgetFamily::SystemSmall,
        config: &[],
        effective_epoch_s: 0,
        state_bytes: &[],
    };

    // Warm up entries 0..4 (entry 0 builds VDOM + NodeStore; 1..4 warm slab capacities).
    let mut stable_cap = 0usize;
    for i in 0..4i64 {
        input.effective_epoch_s = i;
        let store = session.render_entry(&input).expect("warm render");
        stable_cap = store.node_rows().len();
        let view = publisher.publish(store).expect("warm publish");
        let _ = RustSceneReader::open(view).expect("warm open");
    }

    // Measure 20 steady-state entries reusing ONE `DioxusSurface` + `NodeStore` + publisher.
    let ((), reused_stats) = measure_allocs(|| {
        for i in 4..24i64 {
            input.effective_epoch_s = i;
            let store = session.render_entry(&input).expect("steady render");
            assert_eq!(
                store.node_rows().len(),
                stable_cap,
                "NodeStore capacity must stay flat across reused entries"
            );
            let view = publisher.publish(store).expect("steady publish");
            assert!(view.frame_id >= 5);
        }
    });

    // Compare against allocating a fresh `DioxusSurface` per entry (the naive 24x thrash path).
    let ((), fresh_stats) = measure_allocs(|| {
        for i in 4..24i64 {
            let mut one = producer
                .begin_batch("clock", WidgetFamily::SystemSmall, &[])
                .expect("fresh begin");
            input.effective_epoch_s = i;
            let store = one.render_entry(&input).expect("fresh render");
            let _ = publisher.publish(store).expect("fresh publish");
        }
    });

    assert!(
        reused_stats.allocs * 5 < fresh_stats.allocs && reused_stats.allocs <= 20 * 30,
        "reused 20-entry batch must allocate <20% of fresh rebuilds (and <=30 allocs/entry): \
         reused={} fresh={}",
        reused_stats.allocs,
        fresh_stats.allocs
    );

    // Pure `WidgetScenePublisher::publish` on the reused store must remain strictly 0 allocs.
    let store = session.current_store().expect("current store");
    let ((), pub_stats) = measure_allocs(|| {
        for _ in 0..24 {
            let _ = publisher.publish(store).expect("zero-alloc publish");
        }
    });
    assert_eq!(
        pub_stats.allocs, 0,
        "WidgetScenePublisher::publish must allocate 0 in steady state, got {pub_stats:?}"
    );
}

#[component]
fn AppModeTodoScreen() -> Element {
    let domain_sig: Signal<TodoState> = dioxus_core::consume_context();
    let _ = provide_widget_domain(domain_sig);
    let snap = domain_sig.read();
    let summary = format!("done={} clicks={}", snap.done, snap.completed_clicks);

    rsx! {
        Card {
            nv_table: widget_style().accentable().to_table_attr(),
            text { "{summary}" }
            Switch {
                test_id: Some("todo-switch".to_owned()),
                checked: snap.done,
                label: Some("Done".to_owned()),
                action: Some(toggle_action_for_domain::<TodoState>(set_todo_done(7))),
            }
            Button {
                test_id: Some("todo-btn".to_owned()),
                action: Some(press_action_for_domain::<TodoState>(quick_complete(7))),
                "Complete"
            }
            Button {
                test_id: Some("todo-rpc-btn".to_owned()),
                action: Some(rpc_press_action(complete_task_rpc(7))),
                "RPC Complete"
            }
        }
    }
}

#[test]
fn app_mode_domain_actions_dispatch_through_real_button_and_switch() {
    let mut surface = DioxusSurface::new(SurfaceId::new(99, 0), AppModeTodoScreen);
    let domain_sig = surface.in_root_scope(|| {
        let sig = Signal::new_in_scope(TodoState::default(), dioxus_core::ScopeId::ROOT);
        dioxus_core::provide_context(sig);
        sig
    });

    let _ = surface.reconcile(FrameId(1));

    let store = surface.store();
    let switch_id = find_node_by_test_id(store, "todo-switch").expect("switch node");
    let button_id = find_node_by_test_id(store, "todo-btn").expect("button node");
    let rpc_btn_id = find_node_by_test_id(store, "todo-rpc-btn").expect("rpc button node");

    assert!(store.has::<WidgetAction>(switch_id));
    assert!(store.has::<WidgetAction>(button_id));
    assert!(store.has::<WidgetAction>(rpc_btn_id));

    // Click Switch -> `TodoOp::SetDone { done: true }`.
    let sid = surface.surface_id();
    let mut ev_switch = EventBatchBuf::new();
    ev_switch.push_press(
        sid,
        AbiNodeId::from_raw_or_null(switch_id.raw()),
        TimestampUs(0),
        1.0,
        1.0,
    );
    surface.dispatch_events(ev_switch.as_validated());
    let _ = surface.reconcile(FrameId(2));
    let state_after_switch = surface.in_root_scope(|| domain_sig.read().clone());
    assert!(state_after_switch.done);
    assert_eq!(state_after_switch.completed_clicks, 0);

    // Click Button -> `TodoOp::Complete { id: 7 }`.
    let mut ev_btn = EventBatchBuf::new();
    ev_btn.push_press(
        sid,
        AbiNodeId::from_raw_or_null(button_id.raw()),
        TimestampUs(0),
        1.0,
        1.0,
    );
    surface.dispatch_events(ev_btn.as_validated());
    let _ = surface.reconcile(FrameId(3));
    let state_after_btn = surface.in_root_scope(|| domain_sig.read().clone());
    assert!(state_after_btn.done);
    assert_eq!(state_after_btn.completed_clicks, 1);
}
