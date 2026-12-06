// Native headless hydration simulator only (`hydrate/native.rs`).
#![cfg(all(feature = "ssr", feature = "hydrate", not(target_arch = "wasm32")))]
//! Slice 1c top-down positional hydration over `NodeStore` (`hydrate_from_ssr` &
//! `hydrate_from_streaming_html`):
//! - `stream_slot_state` + `render_ssr_subtree_delta` stateful CSS deduplication.
//! - Post-stream out-of-order `[slot2, slot1]` and mid-stream partial `[slot2 only]` with
//!   COMPLETELY SHIFTED `NodeId`s.
//! - Mutation test: swapping two same-tag siblings with different child counts fails loudly;
//!   a tag mismatch replaces only the diverging subtree.
//! - 3-way dirty `<input>` preservation + SSR->client remapped pre-hydration click replay.
//! - Duplicate slot chunks (last wins) and TCP-split truncated slot chunks.

mod support;

use nativeview_abi::{EventBatchBuf, InteractionEvent};
use nativeview_backend_web::{
    CapturedPreHydrationEvent, PendingStreamSlot, StreamSlotState, StreamingDocumentOptions, StreamingSsrSession,
    WebBackend,
};
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, TextContent};
use nativeview_engine::StoreBackend;
use nativeview_store::{NodeId, NodeStore, Transaction};

use support::*;

fn drain(web: &mut WebBackend) -> EventBatchBuf {
    let mut buf = EventBatchBuf::new();
    web.drain_events(&mut buf);
    buf
}

#[test]
fn streaming_shell_delta_css_dedup_and_shifted_id_post_and_mid_stream_hydration() {
    // Server Frame 0 with two `<QuerySuspense>` boundaries (slot1, slot2) both pending.
    let mut server = web();
    let mut store = NodeStore::new();
    commit(&mut server, &mut store, |tx| {
        let h = heading(tx, 2);
        let s1 = pending_slot(tx, 3, 4, 5, "slot1");
        let s2 = pending_slot(tx, 6, 7, 8, "slot2");
        tx.set_children(NodeId::ROOT, &[h, s1, s2]);
    });

    let mut shell_out = server.render_ssr_streaming_shell(&store).unwrap();
    assert_eq!(
        shell_out.pending_slots,
        vec![
            PendingStreamSlot {
                slot_id: "slot1".into(),
                parent_node_id: nid(3)
            },
            PendingStreamSlot {
                slot_id: "slot2".into(),
                parent_node_id: nid(6)
            },
        ]
    );
    assert_eq!(server.stream_slot_state(&store, nid(3), "slot1"), StreamSlotState::Pending);
    assert_eq!(server.stream_slot_state(&store, nid(6), "slot2"), StreamSlotState::Pending);
    assert_eq!(server.stream_slot_state(&store, nid(999), "slot1"), StreamSlotState::Unmounted);
    // Shell keeps `<div data-nv-id="4" ... data-nv-stream-slot="slot1">` INSIDE `<slot>`.
    assert!(
        shell_out
            .ssr
            .html
            .contains("<slot name=\"nv-slot-slot1\"><div data-nv-id=\"4\"")
    );
    assert!(
        shell_out
            .ssr
            .html
            .contains("<slot name=\"nv-slot-slot2\"><div data-nv-id=\"7\"")
    );
    assert!(
        shell_out
            .ssr
            .html
            .contains("data-nv-stream-slot=\"slot1\"")
    );
    assert!(shell_out.ssr.html.contains("data-nv-suspense=\"slot2\""));
    assert_eq!(shell_out.ssr.html.matches("</slot>").count(), 2);
    // Plain SSR never emits shadow `<slot>` wrappers.
    assert!(!server.render_ssr(&store).html.contains("<slot "));

    let mut sess = StreamingSsrSession::new(
        StreamingDocumentOptions::from_streaming_shell("Stream App", &shell_out),
        ["slot1", "slot2"],
    );
    let shell_html = sess.begin_shell(&shell_out.ssr.html).unwrap();

    // Resolve slot2 FIRST (out-of-order!) using BOTH the already-sent shared style and a new one.
    commit(&mut server, &mut store, |tx| {
        tx.remove(nid(7));
        let boxed = node(tx, 20);
        shared_style(tx, boxed); // already sent in shell -> must NOT re-emit!
        let t = text(tx, 21, "Slot 2 Resolved");
        delta_style(tx, t); // brand new -> MUST emit once!
        tx.set_children(boxed, &[t]);
        tx.set_children(nid(6), &[boxed]);
    });
    assert_eq!(server.stream_slot_state(&store, nid(6), "slot2"), StreamSlotState::Resolved);
    assert_eq!(server.stream_slot_state(&store, nid(3), "slot1"), StreamSlotState::Pending);
    let delta2 = server.render_ssr_subtree_delta(&store, nid(6), &mut shell_out.style_tracker);
    assert_eq!(
        delta2.rule_hashes.len(),
        1,
        "only delta style should be emitted: {:?}",
        delta2.rule_hashes
    );
    assert!(delta2.style_css.contains("#16a34a"));
    assert!(
        !delta2.style_css.contains("#0f172a"),
        "already-sent shell rule must NOT re-emit"
    );
    assert!(
        delta2.html.starts_with("<div data-nv-id=\"20\""),
        "{}",
        delta2.html
    );
    let chunk2 = sess.resolve_slot_delta("slot2", &delta2, None).unwrap();

    // --- TEST A: MID-STREAM PARTIAL HYDRATION (slot2 arrived, slot1 STILL PENDING, no stream-end!) ---
    let mid_stream_html = format!("{shell_html}{chunk2}");
    let mut mid_client = WebBackend::hydrate_from_streaming_html(&mid_stream_html);
    let ssr_ids = [1, 2, 4, 5, 20, 21];
    let mid_instances: Vec<u64> = ssr_ids
        .iter()
        .map(|&id| mid_client.native_dom_instance_id(nid(id)).unwrap())
        .collect();

    // Client Frame 0 with COMPLETELY SHIFTED NodeIds (+1000)!
    let mut mid_store = NodeStore::new();
    commit(&mut mid_client, &mut mid_store, |tx| {
        let h = heading(tx, 1002);
        let s1 = pending_slot(tx, 1003, 1004, 1005, "slot1");
        let s2 = suspense(tx, 1006, "slot2");
        let boxed = node(tx, 1020);
        shared_style(tx, boxed);
        let t = text(tx, 1021, "Slot 2 Resolved");
        delta_style(tx, t);
        tx.set_children(boxed, &[t]);
        tx.set_children(s2, &[boxed]);
        tx.set_children(NodeId::ROOT, &[h, s1, s2]);
    });

    let mid_rep = mid_client.hydration_report();
    assert_eq!(mid_rep.mismatches, Vec::new(), "mid-stream mismatches");
    assert_eq!(mid_rep.replaced_nodes, 0);
    assert_eq!(mid_rep.adopted_nodes, 8);
    assert!(no_new_css_rules(&mid_client), "0 duplicate CSS rules");
    for (client_id, instance) in [1, 1002, 1004, 1005, 1020, 1021]
        .into_iter()
        .zip(&mid_instances)
    {
        assert_eq!(
            mid_client.native_dom_instance_id(nid(client_id)),
            Some(*instance),
            "node {client_id}"
        );
    }

    // --- TEST A2: TCP SPLIT right after `</div>` (slot-ack not yet parsed) ---
    // A closed `<div slot>` without its trailing ack is NOT complete: the shadow fallback stays.
    let ack2 = "<template data-nv-slot-ack=\"slot2\"></template>";
    let split_at = chunk2.find(ack2).expect("chunk2 carries its slot ack");
    let split_client =
        WebBackend::hydrate_from_streaming_html(&format!("{shell_html}{}", &chunk2[..split_at]));
    assert!(split_client.native_dom_instance_id(nid(8)).is_some(), "fallback must stay adopted");
    assert_eq!(split_client.native_dom_instance_id(nid(21)), None, "unacked chunk adopted early");

    // --- TEST B: POST-STREAM OUT-OF-ORDER [slot2, slot1] HYDRATION WITH SHIFTED NodeIds ---
    commit(&mut server, &mut store, |tx| {
        tx.remove(nid(4));
        let t = text(tx, 30, "Slot 1 Resolved Second");
        delta_style(tx, t);
        tx.set_children(nid(3), &[t]);
    });
    assert_eq!(server.stream_slot_state(&store, nid(3), "slot1"), StreamSlotState::Resolved);
    let delta1 = server.render_ssr_subtree_delta(&store, nid(3), &mut shell_out.style_tracker);
    assert!(
        delta1.rule_hashes.is_empty(),
        "style already sent in slot2 must dedup"
    );
    assert!(delta1.style_css.is_empty());
    let chunk1 = sess.resolve_slot_delta("slot1", &delta1, None).unwrap();
    assert!(!chunk1.contains("data-nv-ssr-chunk"));
    let trailer = sess.finish().unwrap();

    let full_html = format!("{shell_html}{chunk2}{chunk1}{trailer}");
    let mut full_client = WebBackend::hydrate_from_streaming_html(&full_html);
    let full_slot1_text = full_client.native_dom_instance_id(nid(30)).unwrap();
    let full_slot2_text = full_client.native_dom_instance_id(nid(21)).unwrap();

    let mut full_store = NodeStore::new();
    commit(&mut full_client, &mut full_store, |tx| {
        let h = heading(tx, 2002);
        let s1 = suspense(tx, 2003, "slot1");
        let t1 = text(tx, 2030, "Slot 1 Resolved Second");
        delta_style(tx, t1);
        tx.set_children(s1, &[t1]);
        let s2 = suspense(tx, 2006, "slot2");
        let boxed = node(tx, 2020);
        shared_style(tx, boxed);
        let t2 = text(tx, 2021, "Slot 2 Resolved");
        delta_style(tx, t2);
        tx.set_children(boxed, &[t2]);
        tx.set_children(s2, &[boxed]);
        tx.set_children(NodeId::ROOT, &[h, s1, s2]);
    });

    let full_rep = full_client.hydration_report();
    assert!(
        full_rep.mismatches.is_empty(),
        "post-stream mismatches: {:?}",
        full_rep.mismatches
    );
    assert_eq!(full_rep.replaced_nodes, 0);
    assert_eq!(full_rep.adopted_nodes, 7);
    assert!(no_new_css_rules(&full_client));
    assert_eq!(
        full_client.native_dom_instance_id(nid(2030)),
        Some(full_slot1_text)
    );
    assert_eq!(
        full_client.native_dom_instance_id(nid(2021)),
        Some(full_slot2_text)
    );
}

#[test]
fn mutation_test_swapping_same_tag_siblings_with_different_child_counts_produces_mismatch() {
    let mut server = web();
    let mut store = NodeStore::new();
    commit(&mut server, &mut store, |tx| {
        // Sibling A (`div` with 2 `span` children), Sibling B (`div` with 0 children).
        let a = node(tx, 2);
        let one = text(tx, 3, "One");
        let two = text(tx, 4, "Two");
        tx.set_children(a, &[one, two]);
        let b = node(tx, 5);
        tx.set_children(NodeId::ROOT, &[a, b]);
    });
    let ssr = server.render_ssr(&store);

    // Client swaps sibling order: first `div` has 0 children, second `div` has 2 `span` children!
    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    let mut client_store = NodeStore::new();
    commit(&mut client, &mut client_store, |tx| {
        let a = node(tx, 10);
        let b = node(tx, 11);
        let one = text(tx, 12, "One");
        let two = text(tx, 13, "Two");
        tx.set_children(b, &[one, two]);
        tx.set_children(NodeId::ROOT, &[a, b]);
    });

    let rep = client.hydration_report();
    assert_eq!(
        rep.mismatches.len(),
        4,
        "2 excess spans under first div + 2 missing spans under second div: {:?}",
        rep.mismatches
    );
    assert_eq!(rep.replaced_nodes, 2);
    assert_eq!(rep.expected_root_hash, Some(ssr.root_hash));
    assert!(
        rep.mismatches
            .iter()
            .any(|m| m.node_id == nid(12) && m.actual_tag == "<missing>" && m.expected_tag == "span")
    );
    assert!(
        rep.mismatches
            .iter()
            .any(|m| m.node_id == nid(10) && m.expected_tag.is_empty() && m.actual_tag == "span")
    );
    // Missing nodes get fresh simulated DOM identities.
    assert!(client.native_dom_instance_id(nid(12)).is_some());
}

#[test]
fn tag_mismatch_replaces_only_the_diverging_subtree() {
    let mut server = web();
    let mut store = NodeStore::new();
    commit(&mut server, &mut store, |tx| {
        let keep = text(tx, 2, "keep");
        let swap = tagged(tx, 3, "section");
        let inner = text(tx, 4, "inner");
        tx.set_children(swap, &[inner]);
        tx.set_children(NodeId::ROOT, &[keep, swap]);
    });
    let ssr = server.render_ssr(&store);
    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    client.register_table_system(TagOverrideSystem);
    let keep_instance = client.native_dom_instance_id(nid(2)).unwrap();
    let inner_instance = client.native_dom_instance_id(nid(4)).unwrap();
    let mut client_store = NodeStore::new();
    commit(&mut client, &mut client_store, |tx| {
        let keep = text(tx, 2, "keep");
        let swap = tagged(tx, 3, "article");
        let inner = text(tx, 4, "inner");
        tx.set_children(swap, &[inner]);
        tx.set_children(NodeId::ROOT, &[keep, swap]);
    });
    let rep = client.hydration_report();
    assert_eq!(rep.replaced_nodes, 1);
    assert_eq!(rep.adopted_nodes, 2, "root + keep");
    assert_eq!(
        rep.mismatches,
        vec![nativeview_backend_web::HydrationMismatch {
            node_id: nid(3),
            expected_tag: "article".into(),
            actual_tag: "section".into(),
        }]
    );
    assert_eq!(client.native_dom_instance_id(nid(2)), Some(keep_instance));
    assert_ne!(
        client.native_dom_instance_id(nid(4)),
        Some(inner_instance),
        "subtree rebuilt"
    );
}

#[test]
fn shifted_node_ids_remap_pre_hydration_click_replay() {
    let build_tree = |tx: &mut Transaction<'_>, offset: u32| {
        let btn = node(tx, offset + 2);
        tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(btn).listen(InteractionEvent::Press);
        let lbl = text(tx, offset + 3, "Submit");
        tx.set_children(btn, &[lbl]);
        tx.set_children(NodeId::ROOT, &[btn]);
    };

    let mut server = web();
    let mut store = NodeStore::new();
    commit(&mut server, &mut store, |tx| build_tree(tx, 0));
    let ssr = server.render_ssr(&store);

    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    let before: Vec<u64> = [2, 3]
        .iter()
        .map(|&id| client.native_dom_instance_id(nid(id)).unwrap())
        .collect();

    // User clicks SSR text label #3 before WASM boots!
    client.queue_pre_hydration_events(vec![
        CapturedPreHydrationEvent::Press {
            node_id: nid(3),
            x: 15.0,
            y: 25.0,
            age_ms: 40,
        },
        // Event targeting a non-existent SSR ID must be dropped (never misrouted).
        CapturedPreHydrationEvent::Press {
            node_id: nid(502),
            x: 1.0,
            y: 1.0,
            age_ms: 10,
        },
    ]);

    // Client Frame 0 shifts ALL NodeIds by +500 (btn=502, lbl=503)!
    let mut client_store = NodeStore::new();
    commit(&mut client, &mut client_store, |tx| build_tree(tx, 500));

    let rep = client.hydration_report();
    assert!(rep.mismatches.is_empty(), "{:?}", rep.mismatches);
    assert_eq!(rep.replaced_nodes, 0);
    assert_eq!(rep.adopted_nodes, 3);
    assert_eq!(rep.replayed_events, 1);

    // Exact DOM instances adopted under shifted IDs!
    for (client_id, instance) in [502, 503].into_iter().zip(&before) {
        assert_eq!(client.native_dom_instance_id(nid(client_id)), Some(*instance));
    }

    // Remapped+bubbled Press (3 -> 503 -> 502)!
    let events = drain(&mut client);
    let validated = events.as_validated();
    assert_eq!(validated.len(), 1);
    let ev = validated.get(0).unwrap();
    assert_eq!(ev.node(), nid(502));
    assert_eq!(ev.interaction(), Some(InteractionEvent::Press));
    assert_eq!((ev.x(), ev.y()), (15.0, 25.0));
}

#[test]
fn duplicate_slot_chunks_in_streaming_html_last_wins_on_promotion() {
    let mut sess = StreamingSsrSession::new(StreamingDocumentOptions::default(), ["feed"]);
    let shell = sess
        .begin_shell("<div data-nv-id=\"1\" class=\"nv\"><div data-nv-id=\"2\" class=\"nv\"><slot name=\"nv-slot-feed\"><div data-nv-id=\"3\" data-nv-stream-slot=\"feed\"><span>pending</span></div></slot></div></div>")
        .unwrap();
    let stale = sess
        .resolve_slot("feed", "<span data-nv-id=\"10\">stale</span>", None)
        .unwrap();
    let latest = sess
        .resolve_slot("feed", "<button data-nv-id=\"11\">latest</button>", None)
        .unwrap();
    let end = sess.finish().unwrap();

    let html = format!("{shell}{stale}{latest}{end}");
    let mut client = WebBackend::hydrate_from_streaming_html(&html);
    let latest_btn_instance = client.native_dom_instance_id(nid(11)).unwrap();
    let mut store = NodeStore::new();
    commit(&mut client, &mut store, |tx| {
        let wrap = node(tx, 2);
        let btn = text(tx, 99, "latest");
        tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button));
        tx.set_children(wrap, &[btn]);
        tx.set_children(NodeId::ROOT, &[wrap]);
    });
    assert!(
        client.hydration_report().mismatches.is_empty(),
        "{:?}",
        client.hydration_report()
    );
    assert_eq!(client.native_dom_instance_id(nid(99)), Some(latest_btn_instance));
}

#[test]
fn truncated_tcp_split_slot_chunk_does_not_prematurely_replace_pending_fallback() {
    let mut sess = StreamingSsrSession::new(StreamingDocumentOptions::default(), ["feed"]);
    let shell = sess
        .begin_shell("<div data-nv-id=\"1\" class=\"nv\"><div data-nv-id=\"2\" data-nv-suspense=\"feed\"><slot name=\"nv-slot-feed\"><div data-nv-id=\"3\" data-nv-stream-slot=\"feed\"><span data-nv-id=\"4\">Loading...</span></div></slot></div></div>")
        .unwrap();
    // Simulate a TCP split midway through a Light-DOM slot chunk (unclosed `<div>`!).
    let truncated = format!(
        "{shell}<div slot=\"nv-slot-feed\" data-nv-slot=\"feed\" class=\"nv-slot\"><button data-nv-id=\"10\">Half"
    );
    let mut client = WebBackend::hydrate_from_streaming_html(&truncated);
    let fallback_slot = client.native_dom_instance_id(nid(3)).unwrap();
    let fallback_span = client.native_dom_instance_id(nid(4)).unwrap();
    let mut store = NodeStore::new();
    commit(&mut client, &mut store, |tx| {
        let s = pending_slot(tx, 200, 201, 202, "feed");
        tx.set_children(NodeId::ROOT, &[s]);
    });
    assert!(client.hydration_report().mismatches.is_empty());
    assert_eq!(client.hydration_report().replaced_nodes, 0);
    assert_eq!(client.native_dom_instance_id(nid(201)), Some(fallback_slot));
    assert_eq!(client.native_dom_instance_id(nid(202)), Some(fallback_span));
}

/// `[press button, disabled?] -> label` tree with ids `offset + {2, 3}`.
fn button_with_label(tx: &mut Transaction<'_>, offset: u32, disabled: bool) {
    let btn = node(tx, offset + 2);
    tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button));
    tx.edit::<Interaction>(btn)
        .listen(InteractionEvent::Press)
        .disabled(disabled);
    let lbl = text(tx, offset + 3, "Go");
    tx.set_children(btn, &[lbl]);
    tx.set_children(NodeId::ROOT, &[btn]);
}

fn press(node_id: u32) -> CapturedPreHydrationEvent {
    CapturedPreHydrationEvent::Press {
        node_id: nid(node_id),
        x: 1.0,
        y: 1.0,
        age_ms: 10,
    }
}

#[test]
fn pre_hydration_press_inside_disabled_button_is_dropped_not_replayed() {
    for (disabled, expected) in [(true, 0), (false, 1)] {
        let mut server = web();
        let mut store = NodeStore::new();
        commit(&mut server, &mut store, |tx| button_with_label(tx, 0, disabled));
        let mut client = WebBackend::hydrate_from_ssr(&server.render_ssr(&store));
        client.queue_pre_hydration_events(vec![press(3), press(2)]);
        let mut client_store = NodeStore::new();
        commit(&mut client, &mut client_store, |tx| button_with_label(tx, 100, disabled));
        let events = drain(&mut client);
        let validated = events.as_validated();
        assert_eq!(validated.len(), expected * 2, "disabled={disabled}: {validated:?}");
        assert!(
            validated
                .iter()
                .all(|e| e.node() == nid(102) && e.interaction() == Some(InteractionEvent::Press))
        );
        assert_eq!(client.hydration_report().replayed_events, (expected * 2) as u32);
    }
}

#[test]
fn queued_pre_hydration_events_without_ssr_pairing_are_discarded() {
    // No SSR root to pair against: captured SSR ids cannot be remapped, so replaying them raw
    // would hit whatever client node happens to own that id.
    for html in ["", "<!doctype html><html><body><div id=\"app\"></div></body></html>"] {
        let mut client = WebBackend::hydrate_from_streaming_html(html);
        client.queue_pre_hydration_events(vec![press(2), press(3)]);
        let mut store = NodeStore::new();
        commit(&mut client, &mut store, |tx| button_with_label(tx, 0, false));
        assert!(drain(&mut client).is_empty(), "html={html:?}");
        assert_eq!(client.hydration_report().replayed_events, 0);
    }

    // Events queued after the pairing commit also carry stale SSR ids: discarded too.
    let mut server = web();
    let mut store = NodeStore::new();
    commit(&mut server, &mut store, |tx| button_with_label(tx, 0, false));
    let mut client = WebBackend::hydrate_from_ssr(&server.render_ssr(&store));
    let mut client_store = NodeStore::new();
    commit(&mut client, &mut client_store, |tx| button_with_label(tx, 0, false));
    client.queue_pre_hydration_events(vec![press(2)]);
    commit(&mut client, &mut client_store, |tx| {
        tx.edit::<TextContent>(nid(3)).text("Again");
    });
    assert!(drain(&mut client).is_empty());
}

#[test]
fn uppercase_ssr_tags_and_close_tags_hydrate_with_zero_mismatches() {
    let mut server = web();
    let mut store = NodeStore::new();
    commit(&mut server, &mut store, |tx| button_with_label(tx, 0, false));
    let mut ssr = server.render_ssr(&store);
    let lower = ssr.html.clone();
    ssr.html = lower
        .replace("<div", "<DIV")
        .replace("</div>", "</Div>")
        .replace("<button", "<BUTTON")
        .replace("</button>", "</BUTTON>");
    assert_ne!(ssr.html, lower, "fixture must exercise mixed-case tags");

    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    let mut client_store = NodeStore::new();
    commit(&mut client, &mut client_store, |tx| button_with_label(tx, 0, false));
    let report = client.hydration_report();
    assert!(report.is_clean(), "{report:?}");
    assert!(report.adopted_nodes >= 2, "{report:?}");
}
