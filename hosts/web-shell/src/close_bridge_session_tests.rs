//! `WebAppSession::pump_events` contract for bridged native closes (`<dialog>` `close`,
//! `[popover]` `toggle` to `closed`), which `wasm_close_bridge_probe` checks live: a drained
//! target-only `close` reaches only its own node's `onclose`; when that node has none, nothing
//! changes and no frame renders (`None`), exactly like an empty queue. A rendered frame is the
//! app's answer, never proof of delivery.

use nativeview_abi::{EventFlags, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use nativeview_reactive::LocalSignal;
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, Text};

use crate::session::WebAppSession;

fn session() -> WebAppSession {
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let outer = LocalSignal::new(0u32);
        let inner = LocalSignal::new(0u32);
        Node::new()
            .test_id("outer")
            .on_custom("close", move |_| outer.with_mut(|v| *v += 1))
            .child(Node::new().test_id("bare").child(Text("bare")))
            .child(
                Node::new()
                    .test_id("listening")
                    .on_custom("close", move |_| inner.with_mut(|v| *v += 1))
                    .child(Text("listening")),
            )
            .child(Text(move || format!("{}|{}", outer.get(), inner.get())).test_id("closes"))
    });
    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        app,
        nativeview_web_html_web::register_web_html_systems,
        WebBackend::new(),
        Viewport::default(),
    );
    session.render_initial().expect("initial render");
    session
}

fn queue_close(session: &mut WebAppSession, test_id: &str, bubbles: bool) {
    let node = session.store().find_by_test_id(test_id).expect("mounted node");
    session.backend_mut().with_pending_events(|q| {
        q.push_custom_with_flags(SurfaceId::ROOT, node, TimestampUs(1), "close", &[], EventFlags::EMPTY.with_bubbles(bubbles));
    });
}

/// `outer|inner` `onclose` counts as rendered.
fn closes(session: &WebAppSession, expected: &str) -> bool {
    session.render_html().contains(&format!(">{expected}<"))
}

#[test]
fn a_target_only_close_without_onclose_renders_nothing_and_never_reaches_an_ancestor() {
    let mut session = session();
    assert!(session.pump_events().unwrap().is_none(), "empty queue");

    queue_close(&mut session, "bare", false);
    assert!(
        session.pump_events().unwrap().is_none(),
        "an onclose-less target changes nothing: no frame, though the event was drained"
    );
    assert!(session.pump_events().unwrap().is_none(), "the close was drained, not left queued");
    assert!(closes(&session, "0|0"), "{}", session.render_html());

    queue_close(&mut session, "listening", false);
    assert!(session.pump_events().unwrap().is_some(), "its own onclose re-renders");
    assert!(closes(&session, "0|1"), "target-only: the enclosing onclose never runs");

    queue_close(&mut session, "bare", true);
    assert!(session.pump_events().unwrap().is_some(), "control: a bubbling close reaches the ancestor");
    assert!(closes(&session, "1|1"), "{}", session.render_html());
}
