//! Regression tests for `HtmlFormWebSystem` (`WebTableCaps::SUBMIT_TARGET`) pre-hydration
//! `<form>` Submit replay and child hydration without `VALUE_CONTROL` / `owns_children`.

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::{
    CapturedPreHydrationEvent, WebBackend, WebEventState, WebTableCaps, WebTableSystem,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, TextContent};
use nativeview_web_html::{html_form_event, FormMethod, HtmlForm, HtmlFormEvent};
use nativeview_web_html_web::{register_web_html_systems, HtmlFormWebSystem};

fn drain(web: &mut WebBackend) -> EventBatchBuf {
    let mut out = EventBatchBuf::new();
    web.drain_events(&mut out);
    out
}

#[test]
fn html_form_opts_into_submit_target_without_value_control_or_owns_children() {
    let caps = HtmlFormWebSystem.capabilities();
    assert!(caps.contains(WebTableCaps::SUBMIT_TARGET));
    assert!(!caps.contains(WebTableCaps::VALUE_CONTROL));
    assert!(!WebTableCaps::ALL.contains(WebTableCaps::SUBMIT_TARGET));
    assert!(!HtmlFormWebSystem.owns_children());
    assert_eq!(HtmlFormWebSystem.tracked_events_word(), Some(HtmlForm::DESC.events_word));
}

#[test]
fn pre_hydration_form_submit_replays_html_form_submit_and_hydrates_children() {
    let build = |store: &mut NodeStore, offset: u32| {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let form = NodeId::new(offset + 2, 0);
        let child = NodeId::new(offset + 3, 0);
        let btn = NodeId::new(offset + 4, 0);
        tx.create_at(form);
        tx.edit::<HtmlForm>(form)
            .action("/api/save")
            .method(Some(FormMethod::Post))
            .listen(HtmlFormEvent::Submit);
        tx.create_at(child);
        tx.edit::<TextContent>(child).text("Email");
        tx.create_at(btn);
        tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button));
        tx.set_children(form, &[child, btn]);
        tx.set_children(NodeId::ROOT, &[form]);
        tx.commit_into(&mut changes);
        (form, child, btn, changes)
    };

    let mut server_store = NodeStore::new();
    let (ssr_form, ssr_child, _, changes) = build(&mut server_store, 0);
    let mut server = WebBackend::new();
    register_web_html_systems(server.table_registry_mut());
    server.commit(&server_store, &changes).unwrap();
    let ssr = server.render_ssr(&server_store);
    assert!(ssr.html.contains("<form "), "{}", ssr.html);
    assert!(ssr.html.contains("Email"), "{}", ssr.html);

    // Pre-hydration Submit on the `<form>` itself AND bubbling from a child inside `<form>`.
    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    register_web_html_systems(client.table_registry_mut());
    assert_ne!(client.table_registry().submit_target_mask() & HtmlForm::slot().bit(), 0);
    assert_eq!(client.table_registry().value_control_mask() & HtmlForm::slot().bit(), 0);
    client.queue_pre_hydration_events(vec![
        CapturedPreHydrationEvent::Submit {
            node_id: ssr_form,
            value: "direct".into(),
            age_ms: 10,
        },
        CapturedPreHydrationEvent::Submit {
            node_id: ssr_child,
            value: "bubbled".into(),
            age_ms: 15,
        },
    ]);

    let mut client_store = NodeStore::new();
    let (client_form, _, _, client_changes) = build(&mut client_store, 200);
    client.commit(&client_store, &client_changes).unwrap();

    let rep = client.hydration_report();
    assert!(rep.mismatches.is_empty(), "expected 0 mismatches, got {:?}", rep.mismatches);
    assert_eq!(rep.replaced_nodes, 0);
    assert_eq!(rep.adopted_nodes, 4, "ROOT + form + child + button must all adopt");
    assert_eq!(rep.replayed_events, 2);

    let events = drain(&mut client);
    let view = events.as_validated();
    assert_eq!(view.len(), 2);
    let ev0 = view.get(0).unwrap();
    assert_eq!(ev0.node(), client_form);
    assert_eq!(html_form_event(&ev0), Some(HtmlFormEvent::Submit));
    assert_eq!(ev0.text(), "direct");
    let ev1 = view.get(1).unwrap();
    assert_eq!(ev1.node(), client_form);
    assert_eq!(html_form_event(&ev1), Some(HtmlFormEvent::Submit));
    assert_eq!(ev1.text(), "bubbled");
}

/// Ensures that when another `SUBMIT_TARGET` plugin (e.g. a control table) is registered alongside
/// `HtmlFormWebSystem`, `push_submit_replay` routes each target node to its own matching plugin.
#[test]
fn submit_replay_dispatches_to_matching_submit_target_system_only() {
    use nativeview_tables::tables::DebugId;

    const CONTROL_KEY: nativeview_abi::Key64 = nativeview_abi::Key64::of("test.control_submit");

    #[repr(u8)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::EventEnum)]
    enum DummyControlEvent {
        Submit = 0,
    }

    struct DummyControlSubmit;
    impl WebTableSystem for DummyControlSubmit {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn priority(&self) -> u8 {
            40
        }
        fn capabilities(&self) -> WebTableCaps {
            WebTableCaps::VALUE_CONTROL | WebTableCaps::SUBMIT_TARGET
        }
        fn matches_submit_replay(&self, store: &NodeStore, _state: &WebEventState, node: NodeId) -> bool {
            store.has::<DebugId>(node)
        }
        fn push_submit_replay(
            &self,
            surface_id: SurfaceId,
            node: NodeId,
            timestamp: TimestampUs,
            value: &str,
            events: &mut EventBatchBuf,
        ) -> bool {
            events.push_event_text(
                CONTROL_KEY,
                surface_id,
                node,
                timestamp,
                DummyControlEvent::Submit,
                EventFlags::EMPTY,
                [0; 6],
                value,
            );
            true
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (form, ctrl) = {
        let mut tx = store.tx();
        let form = tx.create();
        tx.edit::<HtmlForm>(form).action("/post").listen(HtmlFormEvent::Submit);
        let ctrl = tx.create();
        tx.edit::<DebugId>(ctrl).slot("ctrl");
        tx.edit::<Interaction>(ctrl).focusable(true);
        tx.set_children(form, &[ctrl]);
        tx.set_children(NodeId::ROOT, &[form]);
        tx.commit_into(&mut changes);
        (form, ctrl)
    };

    let mut server = WebBackend::new();
    register_web_html_systems(server.table_registry_mut());
    server.register_table_system(DummyControlSubmit);
    server.commit(&store, &changes).unwrap();
    let ssr = server.render_ssr(&store);

    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    register_web_html_systems(client.table_registry_mut());
    client.register_table_system(DummyControlSubmit);
    client.queue_pre_hydration_events(vec![
        CapturedPreHydrationEvent::Submit { node_id: form, value: "from-form".into(), age_ms: 5 },
        CapturedPreHydrationEvent::Submit { node_id: ctrl, value: "from-ctrl".into(), age_ms: 6 },
    ]);
    client.commit(&store, &changes).unwrap();

    let events = drain(&mut client);
    let view = events.as_validated();
    assert_eq!(view.len(), 2);
    let e0 = view.get(0).unwrap();
    assert_eq!(e0.node(), form);
    assert_eq!(html_form_event(&e0), Some(HtmlFormEvent::Submit));
    assert_eq!(e0.text(), "from-form");
    let e1 = view.get(1).unwrap();
    assert_eq!(e1.node(), ctrl);
    assert_eq!(e1.table(), CONTROL_KEY);
    assert_eq!(e1.event().0, DummyControlEvent::Submit as u32);
    assert_eq!(e1.text(), "from-ctrl");
}
