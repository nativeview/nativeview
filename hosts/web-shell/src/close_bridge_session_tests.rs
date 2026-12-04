//! `WebAppSession::pump_events` contract for bridged native closes (`<dialog>` `close`,
//! `[popover]` `toggle` to `closed`), which `wasm_close_bridge_probe` checks live: a drained
//! target-only `close` reaches only its own node's `onclose`; when that node has none, nothing
//! changes and no frame renders (`None`), exactly like an empty queue. A rendered frame is the
//! app's answer, never proof of delivery.

use nativeview_abi::{EventFlags, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::DioxusSurface;
use nativeview_engine::Viewport;
use nativeview_tables::TestIdExt;

use crate::session::WebAppSession;

#[component]
fn NestedCloseApp() -> Element {
    let mut outer = use_signal(|| 0u32);
    let mut inner = use_signal(|| 0u32);
    rsx! {
        view {
            test_id: "outer",
            onclose: move |_| outer += 1,
            view { test_id: "bare", text { "bare" } }
            view { test_id: "listening", onclose: move |_| inner += 1, text { "listening" } }
            text { test_id: "closes", "{outer}|{inner}" }
        }
    }
}

fn session() -> WebAppSession {
    let mut session = WebAppSession::new(
        SurfaceId::ROOT,
        DioxusSurface::new(SurfaceId::ROOT, NestedCloseApp),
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
