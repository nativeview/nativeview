//! Direct-FFI web-auth action helpers shared by `WebAuthShowcaseApp` buttons.

use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_reactive::{SharedSignal, SharedSignalHandle};
use nativeview_web_auth::{
    DirectWebAuthClient, WebAuthAsyncBackend as _, WebAuthBackend as _, WebAuthOutcome,
};

use crate::state::{SessionPhase, WebAuthSnapshot};

/// Resolves a live [`DirectWebAuthClient`] from `host` without subscribing.
pub fn resolve_web_auth_client(host: &DirectHostHandle) -> Option<DirectWebAuthClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays valid until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectWebAuthClient::from_env(env, Arc::clone(host.local_async())) }
}

fn record_unbound(snap: &SharedSignalHandle<WebAuthSnapshot>, op_label: &str) {
    snap.with_mut(|cur| {
        cur.phase = SessionPhase::Error;
        cur.last_op = op_label.to_owned();
        cur.last_error = Some("WebAuth Direct-FFI host not bound".to_owned());
    });
}

fn record_status_error(
    snap: &SharedSignalHandle<WebAuthSnapshot>,
    op_label: &str,
    status: NvModStatus,
) {
    snap.with_mut(|cur| {
        cur.phase = SessionPhase::Error;
        cur.last_op = op_label.to_owned();
        cur.last_error = Some(format!("{status:?}"));
    });
}

/// Queries `can_authenticate()` synchronously and updates the live status badge.
pub fn trigger_check_can_authenticate(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebAuthSnapshot>,
) {
    let Some(client) = resolve_web_auth_client(host) else {
        record_unbound(snap, "Check Availability");
        return;
    };
    match client.can_authenticate() {
        Ok(available) => snap.with_mut(|cur| {
            cur.can_authenticate = Some(available);
            cur.last_op = "Checked Availability".to_owned();
            cur.last_error = None;
        }),
        Err(status) => record_status_error(snap, "Check Availability", status),
    }
}

/// Starts an asynchronous `authenticate()` session using the current request configuration.
pub fn trigger_sign_in(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebAuthSnapshot>,
    shared: &SharedSignal<WebAuthSnapshot>,
) {
    let Some(client) = resolve_web_auth_client(host) else {
        record_unbound(snap, "Sign In");
        return;
    };
    let request = snap.with(|cur| cur.to_request());
    snap.with_mut(|cur| {
        cur.phase = SessionPhase::Pending;
        cur.attempt_count = cur.attempt_count.saturating_add(1);
        cur.last_op = "Authenticating...".to_owned();
        cur.last_error = None;
    });
    let shared_cb = shared.clone();
    let _ = client.authenticate(
        request,
        Box::new(move |res| {
            shared_cb.with_mut(|cur| match res {
                Ok(auth) => {
                    cur.last_outcome = Some(auth.outcome);
                    cur.callback_url = auth.callback_url;
                    cur.last_error = None;
                    match auth.outcome {
                        WebAuthOutcome::Completed => {
                            cur.phase = SessionPhase::Completed;
                            cur.last_op = "Signed In".to_owned();
                        }
                        WebAuthOutcome::Cancelled => {
                            cur.phase = SessionPhase::Cancelled;
                            cur.last_op = "Cancelled".to_owned();
                        }
                    }
                }
                Err(status) => {
                    cur.phase = SessionPhase::Error;
                    cur.last_op = "Sign In Rejected".to_owned();
                    cur.last_error = Some(format!("{status:?}"));
                }
            });
        }),
    );
}

/// Cancels the currently active web-auth session via `cancel_session()`.
pub fn trigger_cancel_session(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<WebAuthSnapshot>,
) {
    let Some(client) = resolve_web_auth_client(host) else {
        record_unbound(snap, "Cancel");
        return;
    };
    match client.cancel_session() {
        Ok(()) => snap.with_mut(|cur| {
            if cur.phase == SessionPhase::Pending {
                cur.phase = SessionPhase::Cancelled;
                cur.last_outcome = Some(WebAuthOutcome::Cancelled);
                cur.callback_url = None;
            }
            cur.last_op = "Cancelled Session".to_owned();
            cur.last_error = None;
        }),
        Err(status) => record_status_error(snap, "Cancel", status),
    }
}
