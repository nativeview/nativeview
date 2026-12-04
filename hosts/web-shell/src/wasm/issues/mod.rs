//! Browser `wasm32` entrypoint (`start_issues_app`) for `examples/fullstack-issues`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{DEFAULT_SURFACE_ID, MountHook, MountMode, MountedSurface, WebAppSession};
use nativeview_example_issues_api::parse_comments_issue_query;
use nativeview_reactive::provide_context;
use nativeview_example_issues_client::browser::{BrowserIssuesRoot, IssuesBootConfig, browser_query_client};
use nativeview_example_issues_client::wasm_query_stream::{QueryStreamGuard, SeedHashesFn, attach_nv_query_stream};
use wasm_bindgen::prelude::*;

use crate::wasm_shell::{WebAppController, start_shell_surface};

#[cfg(feature = "issues-probes")]
pub mod probe;

/// Mounts the cross-platform `examples/fullstack-issues` reactive app onto `#<mount_id>`.
#[wasm_bindgen]
pub fn start_issues_app(mount_id: &str, api_base: Option<String>) -> Result<WebAppController, JsValue> {
    let window = web_sys::window();
    let has_ssr = window.as_ref().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(mount_id))
        .is_some_and(|el| el.has_attribute("data-nv-id") || el.query_selector("[data-nv-id], [data-nv-dsd-host]").ok().flatten().is_some());
    let featured_issue_id = parse_comments_issue_query(window.as_ref().and_then(|w| w.location().search().ok()).as_deref());
    let client = browser_query_client(&api_base.unwrap_or_default());
    let stream_guard: Rc<RefCell<Option<QueryStreamGuard>>> = Rc::default();
    let mount_hook: Option<MountHook> = has_ssr.then(|| {
        let (client, slot) = (client.clone(), Rc::clone(&stream_guard));
        Box::new(move |mounted: &MountedSurface<'_>| {
            let weak = Rc::downgrade(mounted.session());
            let seed: SeedHashesFn = Rc::new(move |hashes: &str| {
                if let Some(s) = weak.upgrade() && let Ok(mut g) = s.try_borrow_mut() { g.backend_mut().seed_ssr_hashes(hashes); }
            });
            *slot.borrow_mut() = attach_nv_query_stream(mounted.container(), seed, client);
        }) as MountHook
    });
    start_shell_surface(
        "IssuesApp", DEFAULT_SURFACE_ID, mount_id, None, has_ssr, MountMode::Standalone,
        move |sid, backend, vp| {
            let app = ReactiveRuntimeApp::from_view(sid, move || {
                provide_context(IssuesBootConfig { client, featured_issue_id, stream_guard }); BrowserIssuesRoot::new()
            });
            WebAppSession::new_reactive(sid, app, crate::register_issues_web_systems, backend, vp)
        },
        mount_hook,
    )
}
