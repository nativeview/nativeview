//! H5 regression test: opening, updating surroundings on, and closing the Component Page over
//! `WebAppSession::handle_devtools_request` immediately reconciles and commits to the web
//! backend without waiting for any unrelated DOM event.

#![cfg(feature = "origins")]

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_engine::devtools::{
    ComponentPageRequest, ComponentPageSurroundings, DevToolsRequest, DevToolsResponse,
};
use nativeview_engine::Viewport;
use nativeview_tables::tables::DebugId;
use nativeview_view::{component, view, ReactiveSurface, TextProp, View};

#[component]
fn WebBadge(label: TextProp, #[prop(default = false)] dense: bool) -> impl View {
    let _ = dense;
    view! {
        Node(test_id: "web-badge") {
            Text(label)
        }
    }
}

#[test]
fn web_session_commits_component_page_open_update_and_close_immediately() {
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || view! { WebBadge(label: "Live") });
    let mut session = WebAppSession::new_reactive_surface(
        SurfaceId::ROOT,
        surface,
        |_| {},
        WebBackend::new(),
        Viewport {
            width: 1024.0,
            height: 768.0,
            scale_factor: 1.0,
        },
    );
    session.render_and_submit().expect("initial frame");

    let has_tid = |s: &WebAppSession, tid: &str| {
        s.store().live_nodes().any(|id| {
            s.store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == tid)
        })
    };
    let badge_id = session
        .store()
        .live_nodes()
        .find(|&id| {
            session
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "web-badge")
        })
        .expect("web-badge");

    assert!(!has_tid(&session, "nv-comp-page-overlay"));

    // 1. Open via `handle_devtools_request` -> overlay MUST be mounted immediately with zero
    //    subsequent events or manual renders!
    let open_bytes = DevToolsRequest::SetComponentPage(ComponentPageRequest::Open {
        node_id: Some(badge_id.raw()),
        defined: None,
        stack_index: None,
        surroundings: ComponentPageSurroundings::default(),
        meta: None,
    })
    .to_bytes()
    .unwrap();
    let open_resp =
        DevToolsResponse::from_bytes(&session.handle_devtools_request(&open_bytes)).unwrap();
    match open_resp {
        DevToolsResponse::ComponentPage(st) => assert!(st.open),
        other => panic!("expected ComponentPage response, got {other:?}"),
    }
    assert!(
        has_tid(&session, "nv-comp-page-overlay"),
        "web-runtime must flush and mount the Component Page overlay immediately on Open"
    );

    // 2. UpdateSurroundings -> commits immediately without extra events.
    let upd_bytes = DevToolsRequest::SetComponentPage(ComponentPageRequest::UpdateSurroundings(
        ComponentPageSurroundings {
            dark: Some(true),
            interactive: true,
            ..ComponentPageSurroundings::default()
        },
    ))
    .to_bytes()
    .unwrap();
    let _ = session.handle_devtools_request(&upd_bytes);
    assert!(has_tid(&session, "nv-comp-page-preview-live"));

    // 3. Close -> removes overlay immediately with zero extra events!
    let close_bytes = DevToolsRequest::SetComponentPage(ComponentPageRequest::Close)
        .to_bytes()
        .unwrap();
    let _ = session.handle_devtools_request(&close_bytes);
    assert!(
        !has_tid(&session, "nv-comp-page-overlay"),
        "web-runtime must remove the Component Page overlay immediately on Close"
    );
}
