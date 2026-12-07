//! Direct-FFI WebView control-plane actions shared across `WebViewShowcaseApp` buttons.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_app::DirectHostHandle;
use nativeview_reactive::{SharedSignal, SharedSignalHandle};
use nativeview_webview::{DirectWebViewClient, WebViewConfig};

use crate::state::{
    WebViewShowcaseState, DEMO_EVAL_SCRIPT, DEMO_HTML_BASE_URL, DEMO_INLINE_HTML,
    DEMO_POST_MESSAGE, WEBVIEW_URL_PRESETS,
};

/// Resolves a live [`DirectWebViewClient`] from `host` without creating a reactive subscription.
pub fn resolve_webview_client(host: &DirectHostHandle) -> Option<DirectWebViewClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays live until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectWebViewClient::from_env(env, Arc::clone(host.local_async())) }
}

fn with_webview_client(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
    op: &str,
    run: impl FnOnce(DirectWebViewClient),
) {
    let Some(client) = resolve_webview_client(host) else {
        snap.with_mut(|st| st.record_error(op, "WebView Direct-FFI host not bound"));
        return;
    };
    run(client);
}

fn sync_session_telemetry(
    client: &DirectWebViewClient,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
    sid: u32,
    op: &str,
) {
    let nav = client.navigation_state(sid);
    let url = client.current_url(sid);
    snap.with_mut(|st| {
        st.last_op = op.to_owned();
        match (nav, url) {
            (Ok(nav_state), Ok(current_url)) => {
                st.nav_state = Some(nav_state);
                st.current_url = current_url;
                st.last_error = None;
            }
            (Err(status), _) | (_, Err(status)) => {
                st.last_error = Some(format!("{status:?}"));
            }
        }
    });
}

/// Queries `DirectWebViewClient::capabilities` and stores the POD flags in `snap`.
pub fn query_webview_capabilities(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
    op: &str,
) {
    with_webview_client(host, snap, op, |client| match client.capabilities() {
        Ok(caps) => snap.with_mut(|st| {
            st.capabilities = Some(caps);
            st.last_op = op.to_owned();
            st.last_error = None;
        }),
        Err(status) => snap.with_mut(|st| st.record_error(op, format!("{status:?}"))),
    });
}

/// Creates a new WebView session initialized to the currently selected URL preset.
///
/// Calls `create_session` before closing any prior session so an `InvalidArg` failure leaves
/// the active session intact.
pub fn create_webview_session(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
) {
    with_webview_client(host, snap, "Create Session", |client| {
        let (prev_sid, prev_eval_req, preset_idx, allows_bf) = snap.with(|st| {
            (
                st.session_id,
                st.pending_eval_req,
                st.selected_preset,
                st.allows_back_forward,
            )
        });
        let config = WebViewConfig {
            initial_url: WEBVIEW_URL_PRESETS[preset_idx].url.to_owned(),
            allows_back_forward: allows_bf,
            javascript_enabled: true,
            user_agent: None,
        };
        match client.create_session(config) {
            Ok(sid) => {
                if let Some(req_id) = prev_eval_req {
                    client.cancel(req_id);
                }
                if prev_sid != 0 {
                    let _ = client.close_session(prev_sid);
                }
                snap.with_mut(|st| {
                    st.session_id = sid;
                    st.nav_state = None;
                    st.current_url.clear();
                    st.last_eval_result = None;
                    st.pending_eval_req = None;
                });
                sync_session_telemetry(&client, snap, sid, "Created Session");
            }
            Err(status) => snap.with_mut(|st| {
                st.last_eval_result = None;
                st.record_error("Create Session", format!("{status:?}"));
            }),
        }
    });
}

/// Navigates the active session to the currently selected preset URL.
pub fn navigate_selected_url(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
) {
    with_webview_client(host, snap, "Navigate", |client| {
        let (sid, preset_idx) = snap.with(|st| (st.session_id, st.selected_preset));
        let url = WEBVIEW_URL_PRESETS[preset_idx].url;
        match client.navigate(sid, url) {
            Ok(()) => sync_session_telemetry(&client, snap, sid, "Navigated"),
            Err(status) => snap.with_mut(|st| st.record_error("Navigate", format!("{status:?}"))),
        }
    });
}

/// Loads [`DEMO_INLINE_HTML`] with [`DEMO_HTML_BASE_URL`] into the active session.
pub fn load_demo_html(host: &DirectHostHandle, snap: &SharedSignalHandle<WebViewShowcaseState>) {
    with_webview_client(host, snap, "Load HTML", |client| {
        let sid = snap.with(|st| st.session_id);
        match client.load_html(sid, DEMO_INLINE_HTML, Some(DEMO_HTML_BASE_URL.to_owned())) {
            Ok(()) => sync_session_telemetry(&client, snap, sid, "Loaded HTML"),
            Err(status) => snap.with_mut(|st| st.record_error("Load HTML", format!("{status:?}"))),
        }
    });
}

/// Navigates backward in history (`DirectWebViewClient::go_back`).
pub fn webview_go_back(host: &DirectHostHandle, snap: &SharedSignalHandle<WebViewShowcaseState>) {
    with_webview_client(host, snap, "Go Back", |client| {
        let sid = snap.with(|st| st.session_id);
        match client.go_back(sid) {
            Ok(()) => sync_session_telemetry(&client, snap, sid, "Went Back"),
            Err(status) => snap.with_mut(|st| st.record_error("Go Back", format!("{status:?}"))),
        }
    });
}

/// Navigates forward in history (`DirectWebViewClient::go_forward`).
pub fn webview_go_forward(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
) {
    with_webview_client(host, snap, "Go Forward", |client| {
        let sid = snap.with(|st| st.session_id);
        match client.go_forward(sid) {
            Ok(()) => sync_session_telemetry(&client, snap, sid, "Went Forward"),
            Err(status) => snap.with_mut(|st| st.record_error("Go Forward", format!("{status:?}"))),
        }
    });
}

/// Toggles `allows_back_forward` via `DirectWebViewClient::set_allows_back_forward`.
pub fn toggle_back_forward_policy(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
) {
    with_webview_client(host, snap, "Set Back/Forward", |client| {
        let (sid, next) = snap.with(|st| (st.session_id, !st.allows_back_forward));
        if sid == 0 {
            snap.with_mut(|st| {
                st.allows_back_forward = next;
                st.last_op = "Toggled Back/Forward".to_owned();
                st.last_error = None;
            });
            return;
        }
        match client.set_allows_back_forward(sid, next) {
            Ok(()) => {
                snap.with_mut(|st| st.allows_back_forward = next);
                sync_session_telemetry(&client, snap, sid, "Set Back/Forward");
            }
            Err(status) => {
                snap.with_mut(|st| st.record_error("Set Back/Forward", format!("{status:?}")));
            }
        }
    });
}

/// Refreshes `navigation_state` and `current_url` for the active session.
pub fn refresh_webview_telemetry(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
) {
    with_webview_client(host, snap, "Refresh State", |client| {
        let sid = snap.with(|st| st.session_id);
        sync_session_telemetry(&client, snap, sid, "Refreshed State");
    });
}

/// Posts [`DEMO_POST_MESSAGE`] into the active WebView document.
pub fn send_webview_post_message(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
) {
    with_webview_client(host, snap, "Post Message", |client| {
        let sid = snap.with(|st| st.session_id);
        match client.post_message(sid, DEMO_POST_MESSAGE) {
            Ok(()) => snap.with_mut(|st| {
                st.posted_messages = st.posted_messages.saturating_add(1);
                st.last_op = "Posted Message".to_owned();
                st.last_error = None;
            }),
            Err(status) => {
                snap.with_mut(|st| st.record_error("Post Message", format!("{status:?}")));
            }
        }
    });
}

/// Dispatches async `DirectWebViewClient::evaluate_script`, preserving the exact `NvModStatus`
/// delivered to the completion callback, cancelling any prior in-flight eval, and ignoring stale
/// completions if the session changed or closed before completion arrived.
pub fn trigger_evaluate_script(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
    shared: &SharedSignal<WebViewShowcaseState>,
) {
    with_webview_client(host, snap, "Evaluate Script", |client| {
        let (sid, prev_req) = snap.with(|st| (st.session_id, st.pending_eval_req));
        if let Some(req_id) = prev_req {
            client.cancel(req_id);
            snap.with_mut(|st| st.pending_eval_req = None);
        }
        let shared_cb = shared.clone();
        let finished_sync = Arc::new(AtomicBool::new(false));
        let finished_cb = Arc::clone(&finished_sync);
        let req_id = client.evaluate_script(
            sid,
            DEMO_EVAL_SCRIPT,
            Box::new(move |res| {
                finished_cb.store(true, Ordering::Release);
                shared_cb.with_mut(|st| {
                    if st.session_id != sid {
                        return;
                    }
                    st.pending_eval_req = None;
                    match res {
                        Ok(value) => {
                            st.last_eval_result = Some(value);
                            st.last_op = "Evaluated Script".to_owned();
                            st.last_error = None;
                        }
                        Err(status) => st.record_error("Evaluate Script", format!("{status:?}")),
                    }
                });
            }),
        );
        if let Some(id) = req_id
            && !finished_sync.load(Ordering::Acquire)
        {
            snap.with_mut(|st| {
                if st.session_id == sid {
                    st.pending_eval_req = Some(id);
                }
            });
        }
    });
}

/// Closes the active WebView session and resets presentation binding to `session_id = 0`.
pub fn close_webview_session(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebViewShowcaseState>,
) {
    with_webview_client(host, snap, "Close Session", |client| {
        let (sid, pending_req) = snap.with(|st| (st.session_id, st.pending_eval_req));
        if let Some(req_id) = pending_req {
            client.cancel(req_id);
        }
        match client.close_session(sid) {
            Ok(()) => snap.with_mut(|st| {
                st.session_id = 0;
                st.nav_state = None;
                st.current_url.clear();
                st.last_eval_result = None;
                st.pending_eval_req = None;
                st.last_op = "Closed Session".to_owned();
                st.last_error = None;
            }),
            Err(status) => {
                snap.with_mut(|st| {
                    st.pending_eval_req = None;
                    st.record_error("Close Session", format!("{status:?}"));
                });
            }
        }
    });
}
