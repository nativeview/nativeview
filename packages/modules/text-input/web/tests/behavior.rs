//! Integration tests for `nativeview-text-input-web` (`TextInputWebSystem`):
//! - SSR `<input>` / `<textarea>` tags, attributes, escaping, and `maxlength` edge cases.
//! - `InputSyncTracker` echo suppression, composition gating, and hydration deferral.
//! - `ImeCompositionGuard` & `web_composition_*` lifecycle (including blur cancellation & keyCode 229).
//! - 3-way SSR hydration reconciliation with shifted `NodeId`s, echo baseline sync, and Submit replay.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::{
    CapturedPreHydrationEvent, SsrDocumentOptions, WebBackend,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, TextContent};
use nativeview_text_input::{
    effective_multiline, text_input_event, AutofillHint, InputKind, InputMode, TextInput,
    TextInputEvent, TEXT_INPUT_MAX_IN_FLIGHT,
};
use nativeview_text_input_web::{
    web_composition_cancel_on_blur, web_composition_end, web_composition_start,
    web_composition_update, CompositionEndReplay, ImeCompositionGuard, InputSyncTracker,
    TextInputWebSystem, IME_PROCESS_KEY_CODE,
};

fn drain(web: &mut WebBackend) -> EventBatchBuf {
    let mut buf = EventBatchBuf::new();
    web.drain_events(&mut buf);
    buf
}

fn new_web_with_text_input() -> (WebBackend, TextInputWebSystem) {
    let mut web = WebBackend::new();
    let sys = TextInputWebSystem::new();
    web.register_table_system(sys.clone());
    (web, sys)
}

#[test]
fn ssr_renders_input_and_textarea_attributes_and_escapes_values() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut web, _) = new_web_with_text_input();

    {
        let mut tx = store.tx();
        let plain = tx.create();
        let email = tx.create();
        let pw_flag = tx.create();
        let pw_kind = tx.create();
        let zero_max = tx.create();
        let area = tx.create();
        tx.set_children(NodeId::ROOT, &[plain, email, pw_flag, pw_kind, zero_max, area]);

        tx.edit::<TextInput>(plain)
            .value("a\"<b&c>")
            .placeholder("Type \"here\"")
            .max_length(None);

        tx.edit::<TextInput>(email)
            .value("user@example.com")
            .input_kind(InputKind::Email)
            .input_mode(InputMode::Email)
            .autofill(Some(AutofillHint::Email))
            .pattern("[a-z]+@[a-z]+")
            .required(true)
            .read_only(true)
            .min_length(Some(3))
            .max_length(Some(64));

        tx.edit::<TextInput>(pw_flag)
            .secure(true)
            .autofill(Some(AutofillHint::CurrentPassword));

        tx.edit::<TextInput>(pw_kind).input_kind(InputKind::Password);

        tx.edit::<TextInput>(zero_max).max_length(Some(0));

        tx.edit::<TextInput>(area)
            .multiline(true)
            .value("line1\n<script>x</script>")
            .pattern("ignored-on-textarea")
            .placeholder("Notes")
            .placeholder_color(Some(nativeview_store::Rgba::new(10, 20, 30, 128)));

        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).unwrap();
    let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default());

    assert!(doc.contains("<input "), "{doc}");
    assert!(doc.contains("value=\"a&quot;&lt;b&amp;c&gt;\""), "{doc}");
    assert!(doc.contains("placeholder=\"Type &quot;here&quot;\""), "{doc}");
    assert!(!doc.contains("maxlength=\"65535\""), "{doc}");
    assert!(doc.contains("maxlength=\"0\""), "Some(0) max_length must be emitted: {doc}");
    assert!(doc.contains("type=\"email\""), "{doc}");
    assert!(doc.contains("inputmode=\"email\""), "{doc}");
    assert!(doc.contains("autocomplete=\"email\""), "{doc}");
    assert!(doc.contains("pattern=\"[a-z]+@[a-z]+\""), "{doc}");
    assert!(doc.contains(" required"), "{doc}");
    assert!(doc.contains(" readonly"), "{doc}");
    assert!(doc.contains("minlength=\"3\""), "{doc}");
    assert!(doc.contains("maxlength=\"64\""), "{doc}");
    assert_eq!(doc.matches("type=\"password\"").count(), 2, "{doc}");
    assert!(doc.contains("autocomplete=\"current-password\""), "{doc}");
    assert!(doc.contains("<textarea "), "{doc}");
    assert!(
        doc.contains(">line1\n&lt;script&gt;x&lt;/script&gt;</textarea>"),
        "textarea must escape child text: {doc}"
    );
    assert!(
        !doc.contains("ignored-on-textarea"),
        "textarea must not emit pattern attr: {doc}"
    );
    assert!(doc.contains("--nv-placeholder-color:rgba(10,20,30,"), "{doc}");
    assert!(doc.contains("::placeholder{color:var(--nv-placeholder-color);opacity:1}"), "{doc}");
}

#[test]
fn password_inputs_with_multiline_always_render_password_input_never_textarea() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut web, _) = new_web_with_text_input();

    let (sec_multi, kind_multi, plain_multi) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.edit::<TextInput>(a)
            .secure(true)
            .multiline(true)
            .value("top-secret-1");
        tx.edit::<TextInput>(b)
            .input_kind(InputKind::Password)
            .multiline(true)
            .value("top-secret-2");
        tx.edit::<TextInput>(c)
            .multiline(true)
            .value("visible-notes");
        tx.commit_into(&mut changes);
        (a, b, c)
    };

    assert!(!effective_multiline(store.try_row::<TextInput>(sec_multi).unwrap()));
    assert!(!effective_multiline(store.try_row::<TextInput>(kind_multi).unwrap()));
    assert!(effective_multiline(store.try_row::<TextInput>(plain_multi).unwrap()));

    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert_eq!(ssr.html.matches("type=\"password\"").count(), 2, "{}", ssr.html);
    assert_eq!(ssr.html.matches("<input ").count(), 2, "{}", ssr.html);
    assert_eq!(ssr.html.matches("<textarea ").count(), 1, "{}", ssr.html);
    assert!(ssr.html.contains("value=\"top-secret-1\""), "{}", ssr.html);
    assert!(ssr.html.contains("value=\"top-secret-2\""), "{}", ssr.html);
    assert!(ssr.html.contains(">visible-notes</textarea>"), "{}", ssr.html);
}

#[test]
fn input_sync_tracker_suppresses_echoes_and_respects_hydration_deferral() {
    let mut tracker = InputSyncTracker::new();
    let id = NodeId::new(2, 0);

    // Deferred hydration commit must NOT write DOM or overwrite baseline.
    assert!(!tracker.on_backend_value_commit(id, "server", 0, None, true, false, false));
    // Initial non-deferred commit writes; repeated unchanged value at same gen is a no-op.
    assert!(tracker.on_backend_value_commit(id, "hello", 0, None, false, false, false));
    assert!(!tracker.on_backend_value_commit(id, "hello", 0, None, false, false, false));
    assert_eq!(tracker.on_input_event(id, "hello".into(), false), None);

    // Real user edit emits change and same-gen echo is absorbed without clobbering.
    assert_eq!(
        tracker.on_input_event(id, "hello!".into(), false),
        Some("hello!".into())
    );
    assert!(!tracker.on_backend_value_commit(id, "hello!", 0, Some("hello!"), false, false, false));
    assert_eq!(tracker.on_input_event(id, "hello!".into(), false), None);

    // Composition input does not emit TextChange.
    assert_eq!(tracker.on_input_event(id, "に".into(), true), None);
    assert_eq!(
        tracker.on_input_event(id, "日".into(), false),
        Some("日".into())
    );

    tracker.remove(id);
    assert_eq!(
        tracker.on_input_event(id, "日".into(), false),
        Some("日".into())
    );
}

#[test]
fn input_sync_tracker_value_gen_reset_echo_ime_and_fifo_overflow() {
    let mut tracker = InputSyncTracker::new();
    let id = NodeId::new(10, 0);

    // 1. Same-gen delayed echo: A@0 -> user B -> user C -> app B@0 preserves C.
    assert!(tracker.on_backend_value_commit(id, "A", 0, Some(""), false, false, false));
    assert_eq!(tracker.on_input_event(id, "B".into(), false), Some("B".into()));
    assert_eq!(tracker.on_input_event(id, "C".into(), false), Some("C".into()));
    assert!(!tracker.on_backend_value_commit(id, "B", 0, Some("C"), false, false, false));
    assert!(!tracker.on_backend_value_commit(id, "C", 0, Some("C"), false, false, false));

    // 2. Explicit generation-bumped reset to intermediate edit: A@0 -> B -> C -> B@1 resets to B.
    let id2 = NodeId::new(11, 0);
    assert!(tracker.on_backend_value_commit(id2, "A", 0, Some(""), false, false, false));
    assert_eq!(tracker.on_input_event(id2, "B".into(), false), Some("B".into()));
    assert_eq!(tracker.on_input_event(id2, "C".into(), false), Some("C".into()));
    assert!(tracker.on_backend_value_commit(id2, "B", 1, Some("C"), false, false, false));
    assert_eq!(tracker.applied_value_gen(id2), 1);
    assert!(tracker.on_backend_value_commit(id2, "C", 1, Some("B"), false, false, false));

    // 3. ABA & repeated resets: A@0 -> user B -> app B@1 -> user C -> app B@2.
    let id3 = NodeId::new(12, 0);
    assert!(tracker.on_backend_value_commit(id3, "A", 0, Some(""), false, false, false));
    assert_eq!(tracker.on_input_event(id3, "B".into(), false), Some("B".into()));
    assert!(!tracker.on_backend_value_commit(id3, "B", 1, Some("B"), false, false, false));
    assert_eq!(tracker.applied_value_gen(id3), 1);
    assert_eq!(tracker.on_input_event(id3, "C".into(), false), Some("C".into()));
    assert!(tracker.on_backend_value_commit(id3, "B", 2, Some("C"), false, false, false));
    assert_eq!(tracker.applied_value_gen(id3), 2);

    // 4. IME composition + deferred value_gen reset to intermediate edit replays on cancel.
    let id4 = NodeId::new(13, 0);
    let guard = ImeCompositionGuard::new();
    let mut events = EventBatchBuf::new();
    assert!(tracker.on_backend_value_commit(id4, "A", 0, Some(""), false, false, false));
    assert_eq!(tracker.on_input_event(id4, "B".into(), false), Some("B".into()));
    assert_eq!(tracker.on_input_event(id4, "C".into(), false), Some("C".into()));
    web_composition_start(&guard, SurfaceId::ROOT, id4, TimestampUs(1), &mut events);
    assert!(!tracker.on_backend_value_commit(id4, "B", 1, Some("Cに"), false, true, false));
    assert_eq!(tracker.pending_value(id4), Some(("B", 1)));
    assert_eq!(tracker.applied_value_gen(id4), 0);
    let replay = web_composition_end(
        &guard,
        &mut tracker,
        SurfaceId::ROOT,
        id4,
        TimestampUs(2),
        "",
        "C",
        None,
        &mut events,
    );
    assert_eq!(
        replay,
        CompositionEndReplay {
            value: Some("B".into()),
            selection: None,
        }
    );
    assert_eq!(tracker.applied_value_gen(id4), 1);

    // 5. >32-edit FIFO overflow + bumped value_gen reset to in-flight e1.
    let id5 = NodeId::new(14, 0);
    assert!(tracker.on_backend_value_commit(id5, "", 0, Some(""), false, false, false));
    for i in 0..=TEXT_INPUT_MAX_IN_FLIGHT {
        assert_eq!(
            tracker.on_input_event(id5, format!("e{i}"), false),
            Some(format!("e{i}"))
        );
    }
    assert!(tracker.on_backend_value_commit(id5, "e1", 1, Some("e32"), false, false, false));
    assert_eq!(tracker.applied_value_gen(id5), 1);
}

#[test]
fn retag_with_unchanged_value_still_repopulates_dom_and_updates_tag() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut web, sys) = new_web_with_text_input();

    let inp = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextInput>(n).value("keep-me").multiline(false);
        tx.commit_into(&mut changes);
        n
    };
    web.commit(&store, &changes).unwrap();
    assert!(web.render_ssr(&store).html.contains("<input "));

    // Retag `<input>` -> `<textarea>` with the exact same value: tracker must still request DOM
    // sync (`on_backend_value_commit == true`) so the freshly created `<textarea>` is populated.
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(inp).multiline(true);
        tx.commit_into(&mut changes);
    }
    assert!(
        sys.lock_sync_tracker()
            .on_backend_value_commit(inp, "keep-me", 0, None, false, false, true)
    );
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("<textarea "), "{}", ssr.html);
    assert!(ssr.html.contains(">keep-me</textarea>"), "{}", ssr.html);
    assert_eq!(
        sys.lock_sync_tracker().on_input_event(inp, "keep-me".into(), false),
        None
    );
}

#[test]
fn ime_composition_guard_and_lifecycle_helpers() {
    let guard = ImeCompositionGuard::new();
    let mut sync = InputSyncTracker::new();
    let node = NodeId::new(5, 0);
    let mut events = EventBatchBuf::new();

    let sibling = NodeId::new(6, 0);

    assert!(!guard.is_composing());
    assert_eq!(guard.composing_node(), None);
    assert!(!guard.is_composing_node(NodeId::NULL));
    assert!(!guard.should_suppress_keydown(false, 65));
    assert!(guard.should_suppress_keydown(true, 65));
    assert!(guard.should_suppress_keydown(false, IME_PROCESS_KEY_CODE));

    web_composition_start(&guard, SurfaceId::ROOT, node, TimestampUs(1), &mut events);
    assert!(guard.is_composing());
    assert_eq!(guard.composing_node(), Some(node));
    assert!(guard.is_composing_node(node));
    assert!(!guard.is_composing_node(sibling), "only the composing control is guarded");
    assert!(!guard.is_composing_node(NodeId::NULL));
    assert!(guard.should_suppress_keydown(false, 65));
    // A stale end from another control leaves the active composition alone.
    guard.on_composition_end(sibling);
    assert!(guard.is_composing_node(node));
    // Blur on a sibling never cancels the composing control's preedit.
    assert!(!web_composition_cancel_on_blur(
        &guard,
        SurfaceId::ROOT,
        sibling,
        TimestampUs(2),
        &mut events
    ));
    assert!(guard.is_composing_node(node));

    web_composition_update(&guard, SurfaceId::ROOT, node, TimestampUs(2), "に", &mut events);
    web_composition_end(
        &guard,
        &mut sync,
        SurfaceId::ROOT,
        node,
        TimestampUs(3),
        "日本",
        "日本",
        None,
        &mut events,
    );
    assert!(!guard.is_composing());
    assert!(!guard.is_composing_node(node));

    // Blur while idle does not emit cancel.
    assert!(!web_composition_cancel_on_blur(
        &guard,
        SurfaceId::ROOT,
        node,
        TimestampUs(4),
        &mut events
    ));

    // Blur mid-composition cancels once and clears guard.
    web_composition_start(&guard, SurfaceId::ROOT, node, TimestampUs(5), &mut events);
    assert!(web_composition_cancel_on_blur(
        &guard,
        SurfaceId::ROOT,
        node,
        TimestampUs(6),
        &mut events
    ));
    assert!(!guard.is_composing());
    assert!(!web_composition_cancel_on_blur(
        &guard,
        SurfaceId::ROOT,
        node,
        TimestampUs(7),
        &mut events
    ));

    let validated = events.as_validated();
    assert_eq!(validated.len(), 6);
    assert_eq!(validated.get(1).unwrap().text(), "に");
    assert_eq!(validated.get(2).unwrap().text(), "日本");
    assert_eq!(validated.get(3).unwrap().text(), "日本");
}

#[test]
fn deferred_hydrated_control_keeps_echo_baseline_on_resolved_local_value() {
    let build = |store: &mut NodeStore, value: &str| {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let input = tx.create();
        tx.set_children(NodeId::ROOT, &[input]);
        tx.edit::<TextInput>(input).value(value);
        tx.commit_into(&mut changes);
        (input, changes)
    };
    let mut server_store = NodeStore::new();
    let (input, changes) = build(&mut server_store, "draft");
    let (mut server, _) = new_web_with_text_input();
    server.commit(&server_store, &changes).unwrap();
    let ssr = server.render_ssr(&server_store);

    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    let client_sys = TextInputWebSystem::new();
    client.register_table_system(client_sys.clone());
    client.set_hydrated_dom_control_value(input, "user-edited");
    let mut client_store = NodeStore::new();
    let (client_input, changes) = build(&mut client_store, "draft");
    client.commit(&client_store, &changes).unwrap();
    assert_eq!(client.hydration_report().reconciled_dirty_controls, 1);
    assert_eq!(
        client.native_dom_control_value(client_input),
        Some("user-edited")
    );

    let mut sync = client_sys.lock_sync_tracker();
    assert_eq!(
        sync.on_input_event(client_input, "user-edited".into(), false),
        None,
        "reconciled local value is the baseline: re-reporting it is an echo"
    );
    assert_eq!(
        sync.on_input_event(client_input, "draft".into(), false),
        Some("draft".into()),
        "editing back to the server value must emit TextChange"
    );
}

#[test]
fn shifted_node_ids_preserve_dirty_input_and_remap_pre_hydration_replay() {
    let build_tree = |store: &mut NodeStore, offset: u32, input_val: &str| {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let inp = NodeId::new(offset + 2, 0);
        tx.create_at(inp);
        tx.edit::<TextInput>(inp)
            .value(input_val)
            .listen(TextInputEvent::Change)
            .listen(TextInputEvent::Submit);
        let btn = NodeId::new(offset + 3, 0);
        tx.create_at(btn);
        tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(btn).listen(InteractionEvent::Press);
        let lbl = NodeId::new(offset + 4, 0);
        tx.create_at(lbl);
        tx.edit::<TextContent>(lbl).text("Submit");
        tx.set_children(btn, &[lbl]);
        tx.set_children(NodeId::ROOT, &[inp, btn]);
        tx.commit_into(&mut changes);
        changes
    };

    let (mut server, _) = new_web_with_text_input();
    let mut store = NodeStore::new();
    let changes = build_tree(&mut store, 0, "draft");
    server.commit(&store, &changes).unwrap();
    let ssr = server.render_ssr(&store);
    assert!(ssr.html.contains("value=\"draft\""), "{}", ssr.html);

    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    client.register_table_system(TextInputWebSystem::new());
    let before: Vec<u64> = [2, 3, 4]
        .iter()
        .map(|&id| client.native_dom_instance_id(NodeId::new(id, 0)).unwrap())
        .collect();

    // User types into SSR input #2, submits it, and clicks SSR label #4 before WASM boots!
    client.set_hydrated_dom_control_value(NodeId::new(2, 0), "user-edited-query");
    assert_eq!(
        client.native_dom_control_value(NodeId::new(2, 0)),
        Some("user-edited-query")
    );
    client.queue_pre_hydration_events(vec![
        CapturedPreHydrationEvent::Press {
            node_id: NodeId::new(4, 0),
            x: 15.0,
            y: 25.0,
            age_ms: 40,
        },
        CapturedPreHydrationEvent::Submit {
            node_id: NodeId::new(2, 0),
            value: "user-edited-query".into(),
            age_ms: 20,
        },
        // Non-existent SSR ID must be dropped.
        CapturedPreHydrationEvent::Press {
            node_id: NodeId::new(503, 0),
            x: 1.0,
            y: 1.0,
            age_ms: 10,
        },
    ]);

    // Client Frame 0 shifts ALL NodeIds by +500 (inp=502, btn=503, lbl=504)!
    let mut client_store = NodeStore::new();
    let client_changes = build_tree(&mut client_store, 500, "server-incoming");
    client.commit(&client_store, &client_changes).unwrap();

    let rep = client.hydration_report();
    assert!(rep.mismatches.is_empty(), "{:?}", rep.mismatches);
    assert_eq!(rep.replaced_nodes, 0);
    assert_eq!(rep.adopted_nodes, 4);
    assert_eq!(rep.reconciled_dirty_controls, 1);
    assert_eq!(rep.replayed_events, 2);

    for (client_id, instance) in [502, 503, 504].into_iter().zip(&before) {
        assert_eq!(
            client.native_dom_instance_id(NodeId::new(client_id, 0)),
            Some(*instance)
        );
    }
    assert_eq!(
        client.native_dom_control_value(NodeId::new(502, 0)),
        Some("user-edited-query")
    );

    let events = drain(&mut client);
    let validated = events.as_validated();
    assert_eq!(validated.len(), 3);
    let ev0 = validated.get(0).unwrap();
    assert_eq!(ev0.node(), NodeId::new(502, 0));
    assert_eq!(text_input_event(&ev0), Some(TextInputEvent::Change));
    assert_eq!(ev0.text(), "user-edited-query");
    let ev1 = validated.get(1).unwrap();
    assert_eq!(ev1.node(), NodeId::new(503, 0));
    assert_eq!(ev1.interaction(), Some(InteractionEvent::Press));
    assert_eq!((ev1.x(), ev1.y()), (15.0, 25.0));
    let ev2 = validated.get(2).unwrap();
    assert_eq!(ev2.node(), NodeId::new(502, 0));
    assert_eq!(text_input_event(&ev2), Some(TextInputEvent::Submit));

    // Clean (untouched) control adopts incoming client value without emitting events.
    let mut clean = WebBackend::hydrate_from_ssr(&ssr);
    clean.register_table_system(TextInputWebSystem::new());
    let mut clean_store = NodeStore::new();
    let clean_changes = build_tree(&mut clean_store, 500, "server-incoming");
    clean.commit(&clean_store, &clean_changes).unwrap();
    assert_eq!(clean.hydration_report().reconciled_dirty_controls, 0);
    assert_eq!(
        clean.native_dom_control_value(NodeId::new(502, 0)),
        Some("server-incoming")
    );
    assert!(drain(&mut clean).is_empty());
}

#[test]
fn commit_updates_and_removes_text_input_node_cleanly() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut web, sys) = new_web_with_text_input();

    let inp = {
        let mut tx = store.tx();
        let inp = tx.create();
        tx.set_children(NodeId::ROOT, &[inp]);
        tx.edit::<TextInput>(inp)
            .value("initial")
            .required(true)
            .max_length(Some(10));
        tx.commit_into(&mut changes);
        inp
    };
    web.commit(&store, &changes).unwrap();
    assert_eq!(sys.lock_sync_tracker().on_input_event(inp, "initial".into(), false), None);

    // Update to multiline + remove required/max_length
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(inp)
            .multiline(true)
            .value("updated")
            .required(false)
            .max_length(None);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("<textarea "), "{}", ssr.html);
    assert!(ssr.html.contains(">updated</textarea>"), "{}", ssr.html);
    assert!(!ssr.html.contains("required"), "{}", ssr.html);
    assert!(!ssr.html.contains("maxlength"), "{}", ssr.html);

    // Remove node -> tracker forgets its baseline
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(inp);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        sys.lock_sync_tracker().on_input_event(inp, "updated".into(), false),
        Some("updated".into()),
        "removing node must forget its echo-suppression baseline"
    );
}
