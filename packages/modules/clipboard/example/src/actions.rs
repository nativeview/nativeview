//! Direct-FFI clipboard action helpers shared by `ClipboardShowcaseApp` buttons.

use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_clipboard::spec::ClipboardBackend as _;
use nativeview_clipboard::{
    ClipboardAsyncBackend as _, DirectClipboardClient, RichClipboardPayload,
};
use nativeview_reactive::{SharedSignal, SharedSignalHandle};

use crate::state::{ClipboardFormatProbe, ClipboardSnapshot, PROBED_CLIPBOARD_FORMATS};

/// Resolves a live [`DirectClipboardClient`] from `host` without subscribing.
pub fn resolve_clipboard_client(host: &DirectHostHandle) -> Option<DirectClipboardClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays valid until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectClipboardClient::from_env(env, Arc::clone(host.local_async())) }
}

/// Probes `has_text` and all five [`nativeview_clipboard::ClipboardFormat`] variants.
pub fn probe_formats(client: &DirectClipboardClient) -> (bool, ClipboardFormatProbe) {
    let has_text = client.has_text().unwrap_or(false);
    let mut probe = ClipboardFormatProbe::default();
    for &(fmt, _, _) in &PROBED_CLIPBOARD_FORMATS {
        probe.set(fmt, client.has_format(fmt).unwrap_or(false));
    }
    (has_text, probe)
}

/// Reads back plain or rich clipboard state synchronously and updates `snap`.
pub fn apply_sync_snapshot(
    client: &DirectClipboardClient,
    snap: &SharedSignalHandle<ClipboardSnapshot>,
    op_label: &str,
    read_rich_payload: bool,
) {
    let (has_text, formats) = probe_formats(client);
    let (plain_text, html, rtf, last_error) = if read_rich_payload {
        match client.read_rich() {
            Ok(Some(rich)) => (rich.plain_text, rich.html, rich.rtf, None),
            Ok(None) => (None, None, None, None),
            Err(status) => (None, None, None, Some(format!("read_rich: {status:?}"))),
        }
    } else {
        match client.read_text() {
            Ok(text) => (text, None, None, None),
            Err(status) => (None, None, None, Some(format!("read_text: {status:?}"))),
        }
    };
    snap.set(ClipboardSnapshot {
        has_text,
        plain_text,
        html,
        rtf,
        formats,
        last_op: op_label.to_owned(),
        last_error,
    });
}

/// Records an `NvModStatus` error into `snap` without clobbering prior read-back values.
pub fn record_status_error(
    snap: &SharedSignalHandle<ClipboardSnapshot>,
    op_label: &str,
    status: NvModStatus,
) {
    snap.with_mut(|cur| {
        cur.last_op = op_label.to_owned();
        cur.last_error = Some(format!("{status:?}"));
    });
}

/// Records an unbound Direct-FFI host status into `snap`.
pub fn record_unbound(snap: &SharedSignalHandle<ClipboardSnapshot>, op_label: &str) {
    snap.with_mut(|cur| {
        cur.last_op = op_label.to_owned();
        cur.last_error = Some("Clipboard Direct-FFI host not bound".to_owned());
    });
}

/// Starts `read_text_async` and applies its completion to `shared`.
///
/// Generated `DirectClipboardClient::read_text_async` invokes `on_done(Err(exact_status))`
/// synchronously whenever dispatching fails before returning `None`, so we preserve the exact
/// status delivered to `on_done` rather than overwriting it.
pub fn trigger_read_text_async(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<ClipboardSnapshot>,
    shared: &SharedSignal<ClipboardSnapshot>,
) {
    let Some(client) = resolve_clipboard_client(host) else {
        record_unbound(snap, "Read Async");
        return;
    };
    let shared_cb = shared.clone();
    let _ = client.read_text_async(Box::new(move |res| {
        shared_cb.with_mut(|cur| match res {
            Ok(text) => {
                cur.has_text = text.as_deref().is_some_and(|s| !s.is_empty());
                cur.plain_text = text;
                cur.html = None;
                cur.rtf = None;
                cur.formats = ClipboardFormatProbe {
                    plain_text: cur.has_text,
                    ..ClipboardFormatProbe::default()
                };
                cur.last_op = "Read Async".to_owned();
                cur.last_error = None;
            }
            Err(status) => {
                cur.last_op = "Read Async".to_owned();
                cur.last_error = Some(format!("{status:?}"));
            }
        });
    }));
}

/// Starts `read_rich_async` and applies its completion to `shared`.
pub fn trigger_read_rich_async(
    host: &DirectHostHandle,
    snap: &SharedSignalHandle<ClipboardSnapshot>,
    shared: &SharedSignal<ClipboardSnapshot>,
) {
    let Some(client) = resolve_clipboard_client(host) else {
        record_unbound(snap, "Read Rich Async");
        return;
    };
    let shared_cb = shared.clone();
    let _ = client.read_rich_async(Box::new(move |res| {
        shared_cb.with_mut(|cur| match res {
            Ok(Some(RichClipboardPayload {
                plain_text,
                html,
                rtf,
            })) => {
                cur.has_text = plain_text.as_deref().is_some_and(|s| !s.is_empty());
                cur.formats = ClipboardFormatProbe {
                    plain_text: cur.has_text,
                    html: html.as_deref().is_some_and(|s| !s.is_empty()),
                    rtf: rtf.as_deref().is_some_and(|s| !s.is_empty()),
                    ..ClipboardFormatProbe::default()
                };
                cur.plain_text = plain_text;
                cur.html = html;
                cur.rtf = rtf;
                cur.last_op = "Read Rich Async".to_owned();
                cur.last_error = None;
            }
            Ok(None) => {
                cur.has_text = false;
                cur.plain_text = None;
                cur.html = None;
                cur.rtf = None;
                cur.formats = ClipboardFormatProbe::default();
                cur.last_op = "Read Rich Async".to_owned();
                cur.last_error = None;
            }
            Err(status) => {
                cur.last_op = "Read Rich Async".to_owned();
                cur.last_error = Some(format!("{status:?}"));
            }
        });
    }));
}
