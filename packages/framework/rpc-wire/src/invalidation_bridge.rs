//! Client-side bridge wiring [`nativeview_query::QueryClient`] active tag interest deltas and
//! server-push `PushOp::Invalidate` events to a [`WireTransport`].

use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_query::{QueryClient, QueryHandle};
use nativeview_rpc::{MaybeSend, MaybeSync, Tag64, Transport};
use nativeview_wire::RpcLaneSender;
use tokio::sync::Notify;
use tokio::task::AbortHandle;

use crate::client::WireTransport;
use crate::push_mailbox::{PushBridgeEvent, PushMailbox};
use crate::wire_codec::{
    encode_push_subscribe_into, encode_push_sync_into, encode_push_unsubscribe_into,
    frame_push_payload_into, PushInvalidateView, MAX_PUSH_DELTA_TAGS, MAX_PUSH_SYNC_TAGS,
};
use crate::WireRpcError;

/// RAII handle returned by [`attach_query_client`]; detaches the tag-interest callback,
/// unregisters the push listener, and stops the bridge task on drop.
pub struct InvalidationBridgeGuard {
    cleanup: Option<Box<dyn FnOnce() + Send>>,
    abort: AbortHandle,
    watermark: Arc<Mutex<Option<(u64, u64)>>>,
}

impl InvalidationBridgeGuard {
    /// Returns the most recent `(server_epoch, seq)` invalidation watermark observed from the
    /// server (`None` until the first baseline/push frame arrives).
    #[inline]
    pub fn last_watermark(&self) -> Option<(u64, u64)> {
        *self.watermark.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Explicitly detaches the bridge before drop.
    pub fn detach(mut self) {
        self.abort.abort();
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

impl Drop for InvalidationBridgeGuard {
    fn drop(&mut self) {
        self.abort.abort();
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

/// Attaches a [`QueryClient`] to `transport`'s server-push invalidation lane.
///
/// - Sends `PushOp::Sync` on initial connect and every reconnect (carrying `(last_server_epoch,
///   last_server_seq)` for exact ring catch-up or fail-closed `INVALIDATE_ALL`).
/// - Streams live `0 -> 1` / `1 -> 0` active tag transitions as `PushOp::Subscribe` /
///   `PushOp::Unsubscribe` deltas (chunked to `<= 256` tags), seamlessly promoting to
///   `subscribe_all` when active tags cross [`MAX_PUSH_SYNC_TAGS`] (`4096`).
/// - Applies incoming `PushOp::Invalidate` frames directly into `query.invalidate_tags_into` /
///   `query.invalidate_all` without round-tripping through HTTP headers.
pub fn attach_query_client<T, C>(
    transport: &WireTransport,
    query: QueryClient<T, C>,
) -> Result<InvalidationBridgeGuard, WireRpcError>
where
    T: Transport,
    C: Clone + MaybeSend + MaybeSync + 'static,
{
    let (listener_token, mailbox, sender) = transport.install_push_listener()?;
    let delta_notify = Arc::new(Notify::new());
    let notify_cb = Arc::clone(&delta_notify);
    let interest_token = query.set_tag_interest_callback(Arc::new(move || {
        notify_cb.notify_one();
    }));
    let watermark = Arc::new(Mutex::new(None));

    let task_transport = transport.clone();
    let task_query = query.clone();
    let task_watermark = Arc::clone(&watermark);
    let abort = transport
        .runtime()
        .spawn(run_bridge_loop(
            task_transport,
            task_query,
            mailbox,
            sender,
            delta_notify,
            task_watermark,
        ))
        .abort_handle();

    let cleanup_transport = transport.clone();
    let cleanup = Box::new(move || {
        query.clear_tag_interest_callback(interest_token);
        cleanup_transport.clear_push_listener(listener_token);
    });

    Ok(InvalidationBridgeGuard {
        cleanup: Some(cleanup),
        abort,
        watermark,
    })
}

#[inline]
fn want_subscribe_all<T, C>(query: &QueryClient<T, C>) -> bool {
    query.has_active_subscribed_all() || query.active_tag_count() > MAX_PUSH_SYNC_TAGS
}

#[inline]
fn record_watermark(
    shared: &Mutex<Option<(u64, u64)>>,
    last_epoch: &mut u64,
    last_seq: &mut u64,
    server_epoch: u64,
    seq: u64,
) -> bool {
    let advanced = if server_epoch != *last_epoch {
        *last_epoch = server_epoch;
        *last_seq = seq;
        true
    } else if seq > *last_seq {
        *last_seq = seq;
        true
    } else {
        false
    };
    if advanced {
        *shared.lock().unwrap_or_else(|e| e.into_inner()) = Some((*last_epoch, *last_seq));
    }
    advanced
}

async fn run_bridge_loop<T, C>(
    transport: WireTransport,
    query: QueryClient<T, C>,
    mailbox: Arc<PushMailbox>,
    sender: RpcLaneSender,
    delta_notify: Arc<Notify>,
    watermark: Arc<Mutex<Option<(u64, u64)>>>,
) where
    T: Transport,
    C: Clone + MaybeSend + MaybeSync + 'static,
{
    let mut current_epoch: u64 = 0;
    let mut has_connected_once = false;
    let mut last_server_epoch: u64 = 0;
    let mut last_server_seq: u64 = 0;
    let mut last_subscribed_all = false;

    let mut added: Vec<Tag64> = Vec::with_capacity(32);
    let mut removed: Vec<Tag64> = Vec::with_capacity(32);
    let mut snapshot_tags: Vec<Tag64> = Vec::with_capacity(64);
    let mut scratch_tags: Vec<Tag64> = Vec::with_capacity(32);
    let mut active_handles: Vec<QueryHandle> = Vec::with_capacity(32);
    let mut payload_buf: Vec<u8> = Vec::with_capacity(256);
    let mut frame_buf: Vec<u8> = Vec::with_capacity(280);

    loop {
        tokio::select! {
            ev = mailbox.next_event() => {
                let Some(ev) = ev else {
                    break;
                };
                match ev {
                    PushBridgeEvent::Connected { epoch } => {
                        if has_connected_once && last_server_epoch == 0 {
                            // Reconnected before initial server watermark arrived: fail closed.
                            let _ = query.invalidate_all();
                        }
                        has_connected_once = true;
                        current_epoch = epoch;
                        // Drain stale pre-sync deltas BEFORE taking the snapshot so any concurrent
                        // subscribe/unsubscribe between drain and snapshot is sent idempotently.
                        query.drain_tag_deltas(&mut added, &mut removed);
                        let mut sub_all = query.snapshot_active_tags_into(&mut snapshot_tags);
                        if snapshot_tags.len() > MAX_PUSH_SYNC_TAGS {
                            sub_all = true;
                            snapshot_tags.clear();
                        }
                        last_subscribed_all = sub_all;
                        if send_sync(
                            &transport,
                            &sender,
                            epoch,
                            last_server_epoch,
                            last_server_seq,
                            sub_all,
                            &snapshot_tags,
                            &mut payload_buf,
                            &mut frame_buf,
                        )
                        .await
                        .is_err()
                        {
                            current_epoch = 0;
                        }
                    }
                    PushBridgeEvent::Disconnected { epoch } => {
                        if current_epoch == epoch {
                            current_epoch = 0;
                        }
                    }
                    PushBridgeEvent::OverflowInvalidateAll { watermark: wm } => {
                        if let Some((ep, seq)) = wm {
                            let _ = record_watermark(
                                &watermark,
                                &mut last_server_epoch,
                                &mut last_server_seq,
                                ep,
                                seq,
                            );
                        }
                        let _ = query.invalidate_all();
                    }
                    PushBridgeEvent::Frame(frame) => {
                        let Ok(view) = PushInvalidateView::decode(&frame.payload) else {
                            continue;
                        };
                        let advanced = record_watermark(
                            &watermark,
                            &mut last_server_epoch,
                            &mut last_server_seq,
                            view.server_epoch,
                            view.seq,
                        );
                        if !advanced && !view.invalidate_all && view.tags.is_empty() {
                            continue;
                        }
                        if view.invalidate_all {
                            let _ = query.invalidate_all();
                        } else if !view.tags.is_empty() {
                            view.copy_tags_into(&mut scratch_tags);
                            query.invalidate_tags_into(&scratch_tags, &mut active_handles);
                        }
                    }
                }
            }
            _ = delta_notify.notified(), if current_epoch > 0 => {
                let epoch = current_epoch;
                let want_all = want_subscribe_all(&query);
                if want_all != last_subscribed_all {
                    query.drain_tag_deltas(&mut added, &mut removed);
                    let mut eff_all = query.snapshot_active_tags_into(&mut snapshot_tags);
                    if snapshot_tags.len() > MAX_PUSH_SYNC_TAGS {
                        eff_all = true;
                        snapshot_tags.clear();
                    }
                    last_subscribed_all = eff_all;
                    if send_sync(
                        &transport,
                        &sender,
                        epoch,
                        last_server_epoch,
                        last_server_seq,
                        eff_all,
                        &snapshot_tags,
                        &mut payload_buf,
                        &mut frame_buf,
                    )
                    .await
                    .is_err()
                    {
                        current_epoch = 0;
                    }
                    continue;
                }
                if want_all {
                    // Already subscribed to all tags on the server; drain local deltas without
                    // thrashing `PushOp::Sync` or sending redundant `PushOp::Subscribe` deltas.
                    query.drain_tag_deltas(&mut added, &mut removed);
                    continue;
                }

                query.drain_tag_deltas(&mut added, &mut removed);
                for chunk in added.chunks(MAX_PUSH_DELTA_TAGS) {
                    if encode_push_subscribe_into(chunk, &mut payload_buf).is_ok()
                        && frame_push_payload_into(
                            transport.alloc_wire_seq(),
                            &payload_buf,
                            &mut frame_buf,
                        )
                        .is_ok()
                        && sender
                            .send(epoch, Bytes::copy_from_slice(&frame_buf))
                            .await
                            .is_err()
                    {
                        current_epoch = 0;
                        break;
                    }
                }
                if current_epoch == 0 {
                    continue;
                }
                for chunk in removed.chunks(MAX_PUSH_DELTA_TAGS) {
                    if encode_push_unsubscribe_into(chunk, &mut payload_buf).is_ok()
                        && frame_push_payload_into(
                            transport.alloc_wire_seq(),
                            &payload_buf,
                            &mut frame_buf,
                        )
                        .is_ok()
                        && sender
                            .send(epoch, Bytes::copy_from_slice(&frame_buf))
                            .await
                            .is_err()
                    {
                        current_epoch = 0;
                        break;
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn send_sync(
    transport: &WireTransport,
    sender: &RpcLaneSender,
    wire_epoch: u64,
    server_epoch: u64,
    last_seq: u64,
    subscribe_all: bool,
    tags: &[Tag64],
    payload_buf: &mut Vec<u8>,
    frame_buf: &mut Vec<u8>,
) -> Result<(), ()> {
    encode_push_sync_into(server_epoch, last_seq, subscribe_all, tags, payload_buf)
        .map_err(|_| ())?;
    frame_push_payload_into(transport.alloc_wire_seq(), payload_buf, frame_buf).map_err(|_| ())?;
    sender
        .send(wire_epoch, Bytes::copy_from_slice(frame_buf))
        .await
        .map_err(|_| ())
}
