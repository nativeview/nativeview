//! Integration tests for `nativeview-text-input-web` (`TextInputWebSystem`):
//! - SSR `<input>` / `<textarea>` tags, attributes, escaping, and `maxlength` edge cases.
//! - `InputSyncTracker` echo suppression, composition gating, and hydration deferral.
//! - `ImeCompositionGuard` & `web_composition_*` lifecycle (including blur cancellation & keyCode 229).
//! - 3-way SSR hydration reconciliation with shifted `NodeId`s, echo baseline sync, and Submit replay.

use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_backend_web::{
    CapturedPreHydrationEvent, SsrDocumentOptions, WebBackend,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, TextContent, Typography};
use nativeview_text_input::{
    effective_multiline, text_input_event, AutofillHint, InputKind, InputMode, TextInput,
    TextInputEvent, TextInputSpan, TextInputSpans, TextInputSpansView,
};
use nativeview_text_input_web::{
    render_spans_backdrop_html, web_composition_cancel_on_blur, web_composition_end,
    web_composition_start, web_composition_update, ImeCompositionGuard, InputSyncTracker,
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
            .placeholder("Notes");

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
    assert!(!tracker.on_backend_value_commit(id, "server", true));
    // Non-deferred commit always returns `true` so callers check live `el.value() != val`
    // (preserving caret when DOM already matches while fixing retagged/diverged DOM elements).
    assert!(tracker.on_backend_value_commit(id, "hello", false));
    assert!(tracker.on_backend_value_commit(id, "hello", false));
    assert_eq!(tracker.on_input_event(id, "hello".into(), false), None);

    // Real user edit emits change and updates baseline; subsequent backend commit still allows
    // live DOM check without echoing back through `on_input_event`.
    assert_eq!(
        tracker.on_input_event(id, "hello!".into(), false),
        Some("hello!".into())
    );
    assert!(tracker.on_backend_value_commit(id, "hello!", false));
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
    assert!(sys.lock_sync_tracker().on_backend_value_commit(inp, "keep-me", false));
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

    assert!(!guard.is_composing());
    assert!(!guard.should_suppress_input());
    assert!(!guard.should_suppress_keydown(false, 65));
    assert!(guard.should_suppress_keydown(true, 65));
    assert!(guard.should_suppress_keydown(false, IME_PROCESS_KEY_CODE));

    web_composition_start(&guard, SurfaceId::ROOT, node, TimestampUs(1), &mut events);
    assert!(guard.is_composing());
    assert!(guard.should_suppress_input());
    assert!(guard.should_suppress_keydown(false, 65));

    web_composition_update(&guard, SurfaceId::ROOT, node, TimestampUs(2), "に", &mut events);
    web_composition_end(
        &guard,
        &mut sync,
        SurfaceId::ROOT,
        node,
        TimestampUs(3),
        "日本",
        "日本".into(),
        &mut events,
    );
    assert!(!guard.is_composing());
    assert!(!guard.should_suppress_input());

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

#[test]
fn spans_ssr_attrs_inline_css_password_suppression_and_xss_escaping() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut web, _) = new_web_with_text_input();

    let mut spans = TextInputSpans::new();
    spans.push(
        TextInputSpan::new(0, 17)
            .with_color(ColorRgba::rgba(37, 99, 235, 255))
            .with_background(ColorRgba::rgba(226, 232, 240, 128))
            .with_font_weight(700)
            .italic()
            .underline()
            .strikethrough()
            .monospace(),
    );

    let xss_text = "<script>\"&'</script>\n";
    let (plain, spanned, pw_sec, pw_kind) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        let d = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c, d]);

        tx.edit::<TextInput>(a).value("plain");

        tx.edit::<Typography>(b).color(Rgba::rgb(15, 23, 42));
        tx.edit::<TextInput>(b)
            .multiline(true)
            .value(xss_text)
            .spans(Some(&spans));

        tx.edit::<TextInput>(c)
            .secure(true)
            .value("secret")
            .spans(Some(&spans));

        tx.edit::<TextInput>(d)
            .input_kind(InputKind::Password)
            .value("secret2")
            .spans(Some(&spans));

        tx.commit_into(&mut changes);
        (a, b, c, d)
    };
    let _ = (plain, spanned, pw_sec, pw_kind);

    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    // Exactly ONE node (`spanned`) gets `data-nv-spans="1"` and transparent foreground + caret-color.
    assert_eq!(ssr.html.matches("data-nv-spans=\"1\"").count(), 1, "{}", ssr.html);
    assert!(
        ssr.html.contains("color:transparent;-webkit-text-fill-color:transparent;"),
        "{}",
        ssr.html
    );
    assert!(ssr.html.contains("caret-color:rgb(15,23,42);"), "{}", ssr.html);

    // Password inputs MUST never get span styling or transparent text CSS.
    assert_eq!(ssr.html.matches("type=\"password\"").count(), 2, "{}", ssr.html);
    assert_eq!(
        ssr.html.matches("-webkit-text-fill-color:transparent;").count(),
        1,
        "only non-password spanned input may have transparent text: {}",
        ssr.html
    );
    assert_eq!(
        ssr.html.matches("style=\"").count(),
        1,
        "plain and password inputs must have zero inline span style: {}",
        ssr.html
    );

    // Verify backdrop HTML escapes `<script>`, `"`, `&`, `'`, clamps safely, and adds trailing ZWSP for `\n`.
    let mut words = Vec::new();
    assert!(spans.write_words(&mut words));
    let view = TextInputSpansView::decode(&words).expect("valid spans");
    let mut html = String::new();
    render_spans_backdrop_html(xss_text, view, true, &mut html);
    assert!(!html.contains("<script>"), "XSS tag must be escaped: {html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(html.contains("\"&amp;'"), "{html}");
    assert!(html.contains("color:rgb(37,99,235);"), "{html}");
    assert!(html.contains("background-color:rgba(226,232,240,0.502);border-radius:3px;"), "{html}");
    assert!(html.contains("font-weight:700;"), "{html}");
    assert!(html.contains("font-style:italic;"), "{html}");
    assert!(html.contains("font-family:ui-monospace"), "{html}");
    assert!(html.contains("text-decoration:underline line-through;"), "{html}");
    assert!(html.ends_with("&#8203;"), "trailing newline must append ZWSP sentinel: {html}");

    // Clearing spans reverts cleanly back to plain native `<textarea>`.
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(spanned).spans(None);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let cleared = web.render_ssr(&store);
    assert!(!cleared.html.contains("data-nv-spans"), "{}", cleared.html);
    assert!(!cleared.html.contains("color:transparent"), "{}", cleared.html);
}
