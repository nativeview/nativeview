//! Optional Fullstack Issues demo app plugin (`feature = "app-issues"`, `wasm32`).

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_engine::Viewport;
use nativeview_example_issues_api::parse_comments_issue_query;
use nativeview_example_issues_client::browser::{browser_query_client, BrowserIssuesRoot, IssuesBootConfig};
use crate::registry::WebAppDescriptor;

pub fn new_session_with_state(sid: SurfaceId, b: WebBackend, vp: Viewport, _: Option<&[u8]>) -> (WebAppSession, bool) {
    let featured_issue_id = parse_comments_issue_query(web_sys::window().and_then(|w| w.location().search().ok()).as_deref());
    let client = browser_query_client("");
    let app = ReactiveRuntimeApp::from_view(sid, move || BrowserIssuesRoot::new(IssuesBootConfig { client, featured_issue_id, stream_guard: Default::default() }));
    (WebAppSession::new_reactive(sid, app, crate::register_issues_web_systems, b, vp), false)
}

pub fn descriptor() -> WebAppDescriptor {
    WebAppDescriptor {
        slug: "issues", app_name: "IssuesApp", label: "Issues", title: "NV Issues · Fullstack Demo",
        brand_title: "NV Issues · Fullstack Web WASM", schema_version: 1, owns_theme_prop: false, supports_tv_mode: false,
        build_session_with_state: new_session_with_state, attach_tv: None, on_live_mount: None,
    }
}
