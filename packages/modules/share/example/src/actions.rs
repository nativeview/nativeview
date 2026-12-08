//! Direct-FFI action handlers wiring UI button presses to `DirectShareClient`.

use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_reactive::{SharedSignal, SharedSignalHandle};
use nativeview_share::{
    DirectShareClient, ShareAsyncBackend as _, ShareBackend as _, ShareOutcome,
};

use crate::state::{OutcomeKind, ShareSnapshot};

/// Resolves a live [`DirectShareClient`] from `host` without subscribing.
pub fn resolve_share_client(host: &DirectHostHandle) -> Option<DirectShareClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays valid until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectShareClient::from_env(env, Arc::clone(host.local_async())) }
}

/// Probes `DirectShareClient::can_share()` and updates `snap`.
pub fn trigger_check_can_share(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<ShareSnapshot>,
) {
    let Some(client) = resolve_share_client(host) else {
        snap.with_mut(|s| {
            s.can_share = Some(false);
            s.status_detail = "DirectShareClient unavailable on this host.".to_owned();
        });
        return;
    };
    match client.can_share() {
        Ok(can) => {
            snap.with_mut(|s| {
                s.can_share = Some(can);
                s.status_detail = if can {
                    "Host reports native share sheet available.".to_owned()
                } else {
                    "Host reports native share sheet unavailable.".to_owned()
                };
            });
        }
        Err(status) => {
            snap.with_mut(|s| {
                s.can_share = Some(false);
                s.status_detail = format!("can_share failed: {status:?}");
            });
        }
    }
}

/// Invokes `DirectShareClient::share(payload, ...)` for the currently selected preset.
pub fn trigger_share(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<ShareSnapshot>,
    shared_snap: &SharedSignal<ShareSnapshot>,
) {
    let preset = snap.with(ShareSnapshot::active_preset);
    let payload = preset.to_payload();

    let Some(client) = resolve_share_client(host) else {
        snap.with_mut(|s| {
            s.attempts += 1;
            s.outcome = OutcomeKind::Unsupported;
            s.activity_type = None;
            s.status_detail = "No DirectShareClient bound to host.".to_owned();
        });
        return;
    };

    snap.with_mut(|s| {
        s.attempts += 1;
        s.outcome = OutcomeKind::Pending;
        s.activity_type = None;
        s.status_detail = format!("Invoking share sheet for \"{}\"...", preset.button_label);
    });

    let shared_cb = shared_snap.clone();
    let _ = client.share(
        payload,
        Box::new(move |result| {
            shared_cb.with_mut(|s| match result {
                Ok(res) => match res.outcome {
                    ShareOutcome::Completed => {
                        s.outcome = OutcomeKind::Completed;
                        s.completed += 1;
                        s.activity_type = res.activity_type.clone();
                        s.status_detail = match res.activity_type.as_deref() {
                            Some(act) => format!("Shared via {act}."),
                            None => "Share completed.".to_owned(),
                        };
                    }
                    ShareOutcome::Dismissed => {
                        s.outcome = OutcomeKind::Dismissed;
                        s.dismissed += 1;
                        s.activity_type = res.activity_type;
                        s.status_detail = "User dismissed the share sheet.".to_owned();
                    }
                },
                Err(NvModStatus::InvalidArg) => {
                    s.outcome = OutcomeKind::ValidationError;
                    s.activity_type = None;
                    s.status_detail =
                        "ValidationError: payload rejected by ShareRules contract.".to_owned();
                }
                Err(NvModStatus::Unsupported) => {
                    s.outcome = OutcomeKind::Unsupported;
                    s.activity_type = None;
                    s.status_detail =
                        "Unsupported: OS or browser share sheet is unavailable.".to_owned();
                }
                Err(NvModStatus::PermissionDenied) => {
                    s.outcome = OutcomeKind::PermissionDenied;
                    s.activity_type = None;
                    s.status_detail =
                        "PermissionDenied: browser or OS denied share request.".to_owned();
                }
                Err(other) => {
                    s.outcome = OutcomeKind::Error;
                    s.activity_type = None;
                    s.status_detail = format!("Share error: {other:?}");
                }
            });
        }),
    );
}
