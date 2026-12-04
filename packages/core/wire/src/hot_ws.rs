//! Full-duplex, auto-reconnecting binary WebSocket client on a single dedicated Tokio
//! `current_thread` runtime. Used by desktop hosts (`nativeview-skia-shell`, etc.) to receive
//! binary `NV_HOT_PATCH` messages and immediately transmit `ReloadAck` / `ClientHello` frames
//! with `<1 ms` outbound latency (zero read-timeout stalls).

use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, Receiver, TrySendError};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

const INBOUND_QUEUE_CAP: usize = 256;
const OUTBOUND_QUEUE_CAP: usize = 128;

/// Callback producing optional initial binary frame(s) to send on every fresh WS connection
/// (e.g. `HotPatchMsg::ClientHello`).
pub type BinaryWsConnectHook = Arc<dyn Fn() -> Vec<Vec<u8>> + Send + Sync + 'static>;

/// Full-duplex reconnecting binary WebSocket client with typed inbound decoding.
pub struct BinaryWsClient<T = Vec<u8>> {
    inbound_rx: Receiver<T>,
    outbound_tx: Option<mpsc::Sender<Vec<u8>>>,
    stop_tx: watch::Sender<bool>,
    worker: Option<JoinHandle<()>>,
}

async fn wait_for_stop(stop_rx: &mut watch::Receiver<bool>) {
    if *stop_rx.borrow() {
        return;
    }
    while stop_rx.changed().await.is_ok() {
        if *stop_rx.borrow() {
            return;
        }
    }
}

impl<T: Send + 'static> BinaryWsClient<T> {
    /// Spawns a background single-thread Tokio worker connecting to `ws_url`, decoding each
    /// inbound binary frame with `decode` (non-matching frames are dropped).
    pub fn spawn_decoded<D, F>(
        ws_url: String,
        decode: D,
        on_wake: F,
        on_connect: Option<BinaryWsConnectHook>,
    ) -> Self
    where
        D: Fn(&[u8]) -> Option<T> + Send + 'static,
        F: Fn() + Send + 'static,
    {
        let (in_tx, inbound_rx) = bounded(INBOUND_QUEUE_CAP);
        let (outbound_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_QUEUE_CAP);
        let (stop_tx, mut stop_rx) = watch::channel(false);

        let worker = thread::Builder::new()
            .name("nv-binary-ws".to_owned())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let mut backoff = Duration::from_millis(100);
                    let max_backoff = Duration::from_secs(2);

                    while !*stop_rx.borrow() {
                        let connect_fut = tokio_tungstenite::connect_async(ws_url.as_str());
                        let connect_res = tokio::select! {
                            biased;
                            _ = wait_for_stop(&mut stop_rx) => break,
                            res = connect_fut => res,
                        };
                        match connect_res {
                            Ok((ws_stream, _)) => {
                                backoff = Duration::from_millis(100);
                                if let tokio_tungstenite::MaybeTlsStream::Plain(tcp) =
                                    ws_stream.get_ref()
                                {
                                    let _ = tcp.set_nodelay(true);
                                }
                                let (mut sink, mut stream) = ws_stream.split();
                                let mut pending_init: std::collections::VecDeque<Vec<u8>> =
                                    on_connect
                                        .as_ref()
                                        .map(|h| h().into_iter().collect())
                                        .unwrap_or_default();
                                while !*stop_rx.borrow() {
                                    // Drain any already-buffered inbound frames before flushing
                                    // `on_connect` frames so write-only servers that close
                                    // immediately don't lose buffered frames to TCP RST.
                                    tokio::select! {
                                        biased;
                                        _ = wait_for_stop(&mut stop_rx) => {
                                            let _ = sink.close().await;
                                            return;
                                        }
                                        inbound = stream.next() => {
                                            match inbound {
                                                Some(Ok(Message::Binary(bytes))) => {
                                                    if let Some(msg) = decode(&bytes) {
                                                        match in_tx.try_send(msg) {
                                                            Ok(()) => on_wake(),
                                                            Err(TrySendError::Full(_)) => on_wake(),
                                                            Err(TrySendError::Disconnected(_)) => return,
                                                        }
                                                    }
                                                }
                                                Some(Ok(Message::Ping(payload))) => {
                                                    if sink.send(Message::Pong(payload)).await.is_err() {
                                                        break;
                                                    }
                                                }
                                                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                                Some(Ok(_)) => {}
                                            }
                                        }
                                        Some(init_frame) = async { pending_init.pop_front() }, if !pending_init.is_empty() => {
                                            if sink.send(Message::Binary(init_frame.into())).await.is_err() {
                                                break;
                                            }
                                        }
                                        outbound = out_rx.recv() => {
                                            let Some(bytes) = outbound else {
                                                let _ = sink.close().await;
                                                return;
                                            };
                                            if sink.send(Message::Binary(bytes.into())).await.is_err() {
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                            Err(_) => {
                                tokio::select! {
                                    biased;
                                    _ = wait_for_stop(&mut stop_rx) => break,
                                    _ = tokio::time::sleep(backoff) => {}
                                }
                                backoff = (backoff * 2).min(max_backoff);
                            }
                        }
                    }
                });
                rt.shutdown_background();
            })
            .ok();

        Self {
            inbound_rx,
            outbound_tx: Some(outbound_tx),
            stop_tx,
            worker,
        }
    }

    /// Non-blocking enqueue of an outbound binary frame (`ReloadAck`, `ClientHello`, etc.).
    #[inline]
    pub fn send_binary(&self, bytes: Vec<u8>) -> bool {
        self.outbound_tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(bytes).is_ok())
    }

    /// Drains all currently queued inbound decoded messages without blocking.
    pub fn try_drain(&self) -> Vec<T> {
        let mut out = Vec::new();
        while let Ok(msg) = self.inbound_rx.try_recv() {
            out.push(msg);
        }
        out
    }

    /// Exposes the underlying inbound receiver for blocking test assertions.
    pub fn receiver(&self) -> &Receiver<T> {
        &self.inbound_rx
    }
}

impl<T> Drop for BinaryWsClient<T> {
    fn drop(&mut self) {
        let _ = self.stop_tx.send(true);
        self.outbound_tx.take();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

/// Generic multi-window present-gated reload ack tracker (`K` = host window identifier).
/// Tracks pending reload generations until every visible window has presented (or become
/// occluded/hibernated/closed), preventing premature screenshot races and occlusion deadlocks.
pub struct PendingReloadAckTracker<K> {
    pending: Vec<(u64, Instant, bool, Vec<K>)>,
}

impl<K> Default for PendingReloadAckTracker<K> {
    fn default() -> Self {
        Self { pending: Vec::new() }
    }
}

impl<K: Eq + Copy> PendingReloadAckTracker<K> {
    /// Queues `generation` across `visible_windows`, or immediately invokes `emit` when empty.
    pub fn queue_or_emit(
        &mut self,
        generation: u64,
        applied: bool,
        started: Instant,
        visible_windows: Vec<K>,
        mut emit: impl FnMut(u64, bool, u64),
    ) {
        if visible_windows.is_empty() {
            emit(generation, applied, started.elapsed().as_millis() as u64);
        } else {
            self.pending.push((generation, started, applied, visible_windows));
        }
    }

    /// Marks `window` completed (presented, occluded, or closed) and emits every ready generation.
    pub fn complete_window(&mut self, window: K, mut emit: impl FnMut(u64, bool, u64)) {
        self.pending.retain_mut(|(gen_id, started, applied, wins)| {
            wins.retain(|&w| w != window);
            if wins.is_empty() {
                emit(*gen_id, *applied, started.elapsed().as_millis() as u64);
                false
            } else {
                true
            }
        });
    }

    /// Flushes all pending generations immediately (e.g. on host suspension).
    pub fn flush_all(&mut self, mut emit: impl FnMut(u64, bool, u64)) {
        for (gen_id, started, applied, _) in self.pending.drain(..) {
            emit(gen_id, applied, started.elapsed().as_millis() as u64);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    use super::{BinaryWsClient, PendingReloadAckTracker};

    #[test]
    fn pending_reload_ack_tracker_gates_multi_window_and_flushes_on_suspend() {
        let mut tracker = PendingReloadAckTracker::<u32>::default();
        let mut emitted: Vec<(u64, bool)> = Vec::new();
        let now = Instant::now();

        // Empty visible list emits immediately.
        tracker.queue_or_emit(1, true, now, vec![], |g, a, _| emitted.push((g, a)));
        assert_eq!(emitted, vec![(1, true)]);

        // Two visible windows gate until both complete.
        tracker.queue_or_emit(2, true, now, vec![10, 20], |g, a, _| emitted.push((g, a)));
        tracker.complete_window(10, |g, a, _| emitted.push((g, a)));
        assert_eq!(emitted, vec![(1, true)]);
        tracker.complete_window(20, |g, a, _| emitted.push((g, a)));
        assert_eq!(emitted, vec![(1, true), (2, true)]);

        // Suspend flushes any remaining pending generation immediately.
        tracker.queue_or_emit(3, false, now, vec![10, 20], |g, a, _| emitted.push((g, a)));
        tracker.flush_all(|g, a, _| emitted.push((g, a)));
        assert_eq!(emitted, vec![(1, true), (2, true), (3, false)]);
    }

    #[test]
    fn binary_ws_client_drops_promptly_while_idle_or_backing_off() {
        // 1. Backoff drop (closed port).
        let closed_port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let client = BinaryWsClient::spawn_decoded(
            format!("ws://127.0.0.1:{closed_port}"),
            |b| Some(b.to_vec()),
            || {},
            None,
        );
        std::thread::sleep(Duration::from_millis(25));
        let t0 = Instant::now();
        drop(client);
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "BinaryWsClient drop stalled during reconnect backoff: {:?}",
            t0.elapsed()
        );

        // 2. Idle connected WS drop (server holds socket open without sending).
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (accepted_tx, accepted_rx) = crossbeam_channel::bounded(1);
        let srv = std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept()
                && let Ok(mut ws) = tokio_tungstenite::tungstenite::accept(stream)
            {
                let _ = accepted_tx.send(());
                let _ = ws.read();
            }
        });
        let client = BinaryWsClient::spawn_decoded(
            format!("ws://{addr}"),
            |b| Some(b.to_vec()),
            || {},
            None,
        );
        accepted_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("client connected");
        let t1 = Instant::now();
        drop(client);
        assert!(
            t1.elapsed() < Duration::from_secs(1),
            "BinaryWsClient drop deadlocked on idle WS: {:?}",
            t1.elapsed()
        );
        let _ = srv.join();
    }
}
