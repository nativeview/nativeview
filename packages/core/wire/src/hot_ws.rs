//! Full-duplex, auto-reconnecting binary WebSocket client on a single dedicated Tokio
//! `current_thread` runtime. Used by desktop hosts (`nve-skia-shell`, etc.) to receive
//! binary `NVE_HOT_PATCH` messages and immediately transmit `ReloadAck` / `ClientHello` frames
//! with `<1 ms` outbound latency (zero read-timeout stalls).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, Notify};
use tokio_tungstenite::tungstenite::Message;

const OUTBOUND_QUEUE_CAP: usize = 128;

/// Callback producing optional initial binary frame(s) to send on every fresh WS connection
/// (e.g. `HotPatchMsg::ClientHello`).
pub type BinaryWsConnectHook = Arc<dyn Fn() -> Vec<Vec<u8>> + Send + Sync + 'static>;

/// Full-duplex reconnecting binary WebSocket client with typed inbound decoding.
pub struct BinaryWsClient<T = Vec<u8>> {
    inbound_rx: Receiver<T>,
    outbound_tx: mpsc::Sender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    stop_notify: Arc<Notify>,
    worker: Option<JoinHandle<()>>,
}

impl BinaryWsClient<Vec<u8>> {
    /// Spawns a raw binary WebSocket client yielding `Vec<u8>` frames.
    pub fn spawn<F>(ws_url: String, on_wake: F, on_connect: Option<BinaryWsConnectHook>) -> Self
    where
        F: Fn() + Send + 'static,
    {
        Self::spawn_decoded(ws_url, |raw| Some(raw.to_vec()), on_wake, on_connect)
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
        let (in_tx, inbound_rx) = unbounded();
        let (outbound_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_QUEUE_CAP);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_notify = Arc::new(Notify::new());
        let stop_flag = Arc::clone(&stop);
        let stop_wake = Arc::clone(&stop_notify);

        let worker = thread::Builder::new()
            .name("nve-binary-ws".to_owned())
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

                    while !stop_flag.load(Ordering::Acquire) {
                        let connect_fut = tokio_tungstenite::connect_async(ws_url.as_str());
                        let connect_res = tokio::select! {
                            biased;
                            _ = stop_wake.notified() => break,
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
                                while !stop_flag.load(Ordering::Acquire) {
                                    // Drain any already-buffered inbound frames before flushing
                                    // `on_connect` frames so write-only servers that close
                                    // immediately don't lose buffered frames to TCP RST.
                                    tokio::select! {
                                        biased;
                                        _ = stop_wake.notified() => {
                                            let _ = sink.close().await;
                                            return;
                                        }
                                        inbound = stream.next() => {
                                            match inbound {
                                                Some(Ok(Message::Binary(bytes))) => {
                                                    if let Some(msg) = decode(&bytes) {
                                                        if in_tx.send(msg).is_err() {
                                                            return;
                                                        }
                                                        on_wake();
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
                                    _ = stop_wake.notified() => break,
                                    _ = tokio::time::sleep(backoff) => {}
                                }
                                backoff = (backoff * 2).min(max_backoff);
                            }
                        }
                    }
                });
            })
            .ok();

        Self {
            inbound_rx,
            outbound_tx,
            stop,
            stop_notify,
            worker,
        }
    }

    /// Non-blocking enqueue of an outbound binary frame (`ReloadAck`, `ClientHello`, etc.).
    #[inline]
    pub fn send_binary(&self, bytes: Vec<u8>) -> bool {
        self.outbound_tx.try_send(bytes).is_ok()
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
        self.stop.store(true, Ordering::Release);
        self.stop_notify.notify_waiters();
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
