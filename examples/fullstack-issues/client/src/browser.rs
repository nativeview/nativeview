//! Browser `wasm32` root component (`BrowserIssuesRoot`) and `FetchTransport` + `BrowserClock`
//! setup for `examples/fullstack-issues/client`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_example_issues_api::IssueId;
use nativeview_http_web::{
    attach_browser_lifecycle, BrowserClock, FetchConfig, FetchTransport, LifecycleGuard,
};
use nativeview_query::{QueryClientConfig, Shared};
use nativeview_query_view::{erased_query_client_with_clock, ErasedQueryClient};
use nativeview_reactive::{on_cleanup, try_use_context};
use nativeview_view::{component, view, View};

use crate::wasm_query_stream::QueryStreamGuard;
use crate::IssuesApp;

#[derive(Clone)]
pub struct IssuesBootConfig {
    pub client: ErasedQueryClient,
    pub featured_issue_id: IssueId,
    pub stream_guard: Rc<RefCell<Option<QueryStreamGuard>>>,
}

#[component]
pub fn BrowserIssuesRoot() -> impl View {
    let boot = try_use_context::<IssuesBootConfig>()
        .expect("IssuesBootConfig must be provided before mounting BrowserIssuesRoot");
    let client_for_lifecycle = boot.client.clone();
    // Hold `LifecycleGuard` inside the root scope so unmount detaches window listeners cleanly.
    let focus_client = client_for_lifecycle.clone();
    let online_client = client_for_lifecycle;
    let guard_slot: Rc<RefCell<Option<LifecycleGuard>>> = Rc::new(RefCell::new(Some(
        attach_browser_lifecycle(
            move || {
                let stale = focus_client.on_window_focus();
                focus_client.invalidate_handles(&stale);
            },
            move || {
                let stale = online_client.on_network_online();
                online_client.invalidate_handles(&stale);
            },
        ),
    )));
    let stream_guard_slot: Rc<RefCell<Option<QueryStreamGuard>>> =
        Rc::new(RefCell::new(boot.stream_guard.borrow_mut().take()));
    on_cleanup(move || {
        let _ = guard_slot.borrow_mut().take();
        let _ = stream_guard_slot.borrow_mut().take();
    });
    view! {
        IssuesApp(
            client: boot.client,
            featured_issue_id: boot.featured_issue_id,
        )
    }
}

pub fn browser_query_client(api_base: &str) -> ErasedQueryClient {
    let cfg = if api_base.trim().is_empty() {
        FetchConfig::same_origin()
    } else {
        FetchConfig::with_base_url(api_base)
    };
    erased_query_client_with_clock(
        FetchTransport::with_config(cfg),
        Shared::new(BrowserClock::new()),
        QueryClientConfig::default(),
    )
}
