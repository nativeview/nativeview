//! Pure-Rust RFC 9113 HTTP/2 multiplexed client engine (`H2Pool`, `H2Conn`, `H2StreamBody`).
//!
//! HTTP/3 (QUIC) feasibility note: the workspace carries `quinn` (async `tokio`-only) without `h3`
//! or `h3-quinn`. Because `nativeview-http` is intentionally synchronous and `tokio`-free, HTTP/3
//! on the embedded Rust engine remains disabled (`HttpCapabilities::http3 = false`) until a
//! zero-bloat workspace `h3` path exists; OS-native leaves (`URLSession`, `WinHTTP`, Browser
//! `fetch`, opt-in Android `Cronet`) provide HTTP/3 where available.

mod conn;
mod dispatch;
mod frame;
mod hpack;
mod stream;
mod wake;

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::client::hop::UploadProgress;
use crate::error::HttpError;
use crate::framing::{ExchangeParams, ParsedResponseHead, is_framing_header};
use crate::pool::{PoolKey, TransportStream};
use crate::session::metrics::{MetricsTracker, elapsed_u32};
use crate::spec::{HttpMethod, HttpProtocol};
use crate::ssrf::{SchemePolicy, SsrfPolicy, is_ip_allowed, is_loopback_ip};
use crate::url::{validate_header_name, validate_header_value};

pub(crate) use stream::H2StreamBody;

use frame::{DEFAULT_INITIAL_WINDOW, DEFAULT_MAX_FRAME_SIZE};
use hpack::encode_headers;
use stream::{H2BodyWriter, StreamShared};
use wake::{Waker, wake_pair};

const DEFAULT_MAX_CONCURRENT_STREAMS: u32 = 100;
const MAX_H2_POOL_CONNS: usize = 64;

pub(in crate::client::h2) enum Cmd {
    OpenStream {
        stream_id: u32,
        header_block: Vec<u8>,
        end_stream: bool,
        is_head: bool,
        init_win: i64,
        shared: Arc<StreamShared>,
    },
    SendData {
        stream_id: u32,
        data: Vec<u8>,
        end_stream: bool,
    },
    UpdateStreamWindow {
        stream_id: u32,
        increment: u32,
    },
    CancelStream {
        stream_id: u32,
    },
    Shutdown,
}

pub(in crate::client::h2) struct ConnQueue {
    pub cmds: VecDeque<Cmd>,
    pub next_stream_id: u32,
    pub terminal_error: Option<HttpError>,
}

pub(in crate::client::h2) struct ConnShared {
    pub queue: Mutex<ConnQueue>,
    pub alive: AtomicBool,
    pub draining: AtomicBool,
    pub exhausted: AtomicBool,
    pub active_streams: AtomicU32,
    pub max_concurrent_streams: AtomicU32,
    pub peer_max_frame_size: AtomicU32,
    pub peer_initial_window: AtomicU32,
    pub waker: Waker,
}

impl ConnShared {
    fn push(&self, cmd: Cmd) {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cmds
            .push_back(cmd);
        self.waker.wake();
    }
}

/// Multiplexed HTTP/2 connection handle shared across concurrent streams to the same origin.
pub(crate) struct H2Conn {
    remote_addr: SocketAddr,
    shared: Arc<ConnShared>,
}

impl H2Conn {
    /// Spawns the H2 I/O driver thread owning `transport` and begins sending the client preface.
    pub(crate) fn connect(
        transport: TransportStream,
        remote_addr: SocketAddr,
        idle_ttl: Duration,
    ) -> Result<Arc<Self>, HttpError> {
        transport
            .tcp_ref()
            .set_nonblocking(true)
            .map_err(|e| HttpError::Io(format!("failed to configure nonblocking H2 socket: {e}")))?;
        let (waker, wake_reader) = wake_pair()?;
        let shared = Arc::new(ConnShared {
            queue: Mutex::new(ConnQueue {
                cmds: VecDeque::new(),
                next_stream_id: 1,
                terminal_error: None,
            }),
            alive: AtomicBool::new(true),
            draining: AtomicBool::new(false),
            exhausted: AtomicBool::new(false),
            active_streams: AtomicU32::new(0),
            max_concurrent_streams: AtomicU32::new(DEFAULT_MAX_CONCURRENT_STREAMS),
            peer_max_frame_size: AtomicU32::new(DEFAULT_MAX_FRAME_SIZE),
            peer_initial_window: AtomicU32::new(DEFAULT_INITIAL_WINDOW),
            waker,
        });
        let driver_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("nv-http-h2".to_owned())
            .spawn(move || conn::run_driver(transport, wake_reader, driver_shared, idle_ttl))
            .map_err(|e| HttpError::Io(format!("failed to spawn HTTP/2 driver thread: {e}")))?;
        Ok(Arc::new(Self {
            remote_addr,
            shared,
        }))
    }

    pub(crate) fn remote_addr(&self) -> SocketAddr {
        self.remote_addr
    }

    pub(crate) fn max_frame_size(&self) -> u32 {
        self.shared.peer_max_frame_size.load(Ordering::Acquire)
    }

    pub(crate) fn can_accept_stream(&self) -> bool {
        self.shared.alive.load(Ordering::Acquire)
            && !self.shared.draining.load(Ordering::Acquire)
            && !self.shared.exhausted.load(Ordering::Acquire)
            && self.shared.active_streams.load(Ordering::Acquire)
                < self.shared.max_concurrent_streams.load(Ordering::Acquire)
    }

    pub(crate) fn open_stream(
        &self,
        header_block: Vec<u8>,
        end_stream: bool,
        is_head: bool,
        auto_decompress: bool,
    ) -> Result<(u32, Arc<StreamShared>), HttpError> {
        let (stream_id, shared) = {
            let mut q = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            if !self.shared.alive.load(Ordering::Acquire)
                || self.shared.draining.load(Ordering::Acquire)
            {
                return Err(q
                    .terminal_error
                    .clone()
                    .unwrap_or_else(|| HttpError::Io("HTTP/2 connection is closing".into())));
            }
            let active = self.shared.active_streams.load(Ordering::Acquire);
            let max_conc = self.shared.max_concurrent_streams.load(Ordering::Acquire);
            if active >= max_conc {
                return Err(HttpError::Io(
                    "HTTP/2 max concurrent streams limit reached".into(),
                ));
            }
            if q.next_stream_id >= 0x7FFF_FFFD {
                self.shared.exhausted.store(true, Ordering::Release);
                self.shared.draining.store(true, Ordering::Release);
                return Err(HttpError::Io("HTTP/2 stream ID space exhausted".into()));
            }
            let stream_id = q.next_stream_id;
            q.next_stream_id = stream_id + 2;
            if q.next_stream_id >= 0x7FFF_FFFD {
                self.shared.exhausted.store(true, Ordering::Release);
            }
            let init_win = i64::from(self.shared.peer_initial_window.load(Ordering::Acquire));
            let shared = Arc::new(StreamShared::new(init_win, auto_decompress));
            self.shared.active_streams.fetch_add(1, Ordering::AcqRel);
            q.cmds.push_back(Cmd::OpenStream {
                stream_id,
                header_block,
                end_stream,
                is_head,
                init_win,
                shared: Arc::clone(&shared),
            });
            (stream_id, shared)
        };
        self.shared.waker.wake();
        Ok((stream_id, shared))
    }

    pub(crate) fn send_data(
        &self,
        stream_id: u32,
        data: Vec<u8>,
        end_stream: bool,
    ) -> Result<(), HttpError> {
        if !self.shared.alive.load(Ordering::Acquire) {
            return Err(HttpError::Io("HTTP/2 connection closed".into()));
        }
        self.shared.push(Cmd::SendData {
            stream_id,
            data,
            end_stream,
        });
        Ok(())
    }

    pub(crate) fn update_stream_window(&self, stream_id: u32, increment: u32) {
        if self.shared.alive.load(Ordering::Acquire) && increment > 0 {
            self.shared
                .push(Cmd::UpdateStreamWindow { stream_id, increment });
        }
    }

    pub(crate) fn cancel_stream(&self, stream_id: u32) {
        if self.shared.alive.load(Ordering::Acquire) {
            self.shared.push(Cmd::CancelStream { stream_id });
        }
    }

    pub(crate) fn active_streams(&self) -> u32 {
        self.shared.active_streams.load(Ordering::Acquire)
    }

    /// Marks the connection draining so no new streams are opened while active streams finish.
    pub(crate) fn start_draining(&self) {
        self.shared.draining.store(true, Ordering::Release);
        self.shared.waker.wake();
    }

    pub(crate) fn shutdown(&self) {
        self.shared.draining.store(true, Ordering::Release);
        if self.shared.alive.load(Ordering::Acquire) {
            self.shared.push(Cmd::Shutdown);
        }
    }
}

impl Drop for H2Conn {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Error returned by [`exchange_head`] distinguishing unprocessed GOAWAY/REFUSED_STREAM rejections
/// (safe to retry on a fresh connection) from terminal exchange errors.
pub(crate) enum H2ExchangeError {
    Retryable(HttpError),
    Fatal(HttpError),
}

type H2PoolBuckets = HashMap<PoolKey, Vec<(Arc<H2Conn>, Instant)>>;

/// Pool of live multiplexed HTTP/2 connections keyed by [`PoolKey`].
#[derive(Default)]
pub(crate) struct H2Pool {
    buckets: Mutex<H2PoolBuckets>,
}

impl std::fmt::Debug for H2Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("H2Pool")
            .field("origins", &map.len())
            .finish()
    }
}

impl H2Pool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns an active multiplexed H2 connection for `key` with spare stream capacity whose
    /// peer IP still satisfies `ssrf_policy` and `scheme_policy`.
    pub(crate) fn get(
        &self,
        key: &PoolKey,
        ssrf_policy: SsrfPolicy,
        scheme_policy: SchemePolicy,
    ) -> Option<Arc<H2Conn>> {
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let list = buckets.get_mut(key)?;
        list.retain(|(conn, _)| conn.can_accept_stream());
        let chosen = list.iter().find(|(conn, _)| {
            let ip = conn.remote_addr().ip();
            is_ip_allowed(ip, ssrf_policy)
                && (key.is_https
                    || scheme_policy != SchemePolicy::HttpsOrLoopbackHttp
                    || is_loopback_ip(ip))
        });
        let result = chosen.map(|(conn, _)| Arc::clone(conn));
        if list.is_empty() {
            buckets.remove(key);
        }
        result
    }

    /// Registers a newly negotiated H2 connection for multiplexing, pruning dead entries across
    /// all origins and capping total pooled connections at [`MAX_H2_POOL_CONNS`].
    pub(crate) fn insert(&self, key: PoolKey, conn: Arc<H2Conn>) {
        let mut evicted = Vec::new();
        {
            let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
            buckets.retain(|_, list| {
                list.retain(|(c, _)| c.can_accept_stream());
                !list.is_empty()
            });
            let mut total: usize = buckets.values().map(Vec::len).sum();
            while total >= MAX_H2_POOL_CONNS {
                // Prefer evicting idle connections (`active_streams == 0`) before busy ones.
                let oldest = buckets
                    .iter()
                    .filter_map(|(k, v)| {
                        v.iter()
                            .enumerate()
                            .min_by_key(|(_, (c, ts))| (u8::from(c.active_streams() > 0), *ts))
                            .map(|(idx, (c, ts))| {
                                (k.clone(), idx, u8::from(c.active_streams() > 0), *ts)
                            })
                    })
                    .min_by_key(|(_, _, busy, ts)| (*busy, *ts));
                let Some((evict_key, idx, _, _)) = oldest else {
                    break;
                };
                if let Some(list) = buckets.get_mut(&evict_key) {
                    let (old_conn, _) = list.remove(idx);
                    evicted.push(old_conn);
                    total = total.saturating_sub(1);
                    if list.is_empty() {
                        buckets.remove(&evict_key);
                    }
                }
            }
            buckets.entry(key).or_default().push((conn, Instant::now()));
        }
        for old in evicted {
            old.start_draining();
        }
    }

    /// Gracefully shuts down and drops all active H2 connections in the pool.
    pub(crate) fn clear(&self) {
        let drained: Vec<Arc<H2Conn>> = {
            let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
            buckets
                .drain()
                .flat_map(|(_, v)| v.into_iter().map(|(c, _)| c))
                .collect()
        };
        for conn in drained {
            conn.shutdown();
        }
    }
}

/// Sends one HTTP/2 request (headers + optional body) on `conn` and waits for the response head.
pub(crate) fn exchange_head(
    conn: &Arc<H2Conn>,
    params: &ExchangeParams<'_>,
    metrics: &mut MetricsTracker,
    mut on_upload_progress: Option<&mut UploadProgress<'_>>,
) -> Result<(ParsedResponseHead, H2StreamBody), H2ExchangeError> {
    params.guard.check().map_err(H2ExchangeError::Fatal)?;

    let (header_block, auto_decompress) =
        build_request_header_block(params).map_err(H2ExchangeError::Fatal)?;
    let has_body = !matches!(params.body, crate::streaming::body::PreparedBody::Empty);

    let send_start = Instant::now();
    let (stream_id, shared) = conn
        .open_stream(
            header_block.clone(),
            !has_body,
            params.is_head,
            auto_decompress,
        )
        .map_err(H2ExchangeError::Retryable)?;
    let mut wire_sent = header_block.len() as u64;

    if has_body {
        let total_body_len = params.body.content_length();
        let mut writer = H2BodyWriter {
            stream_id,
            conn,
            shared: &shared,
            guard: params.guard,
        };
        let has_progress = on_upload_progress.is_some();
        let mut progress_cb = |written: u64| {
            if let Some(cb) = on_upload_progress.as_mut() {
                cb(written, total_body_len);
            }
        };
        let body_res = params.body.write_raw_to(
            &mut writer,
            params.guard,
            if has_progress {
                Some(&mut progress_cb)
            } else {
                None
            },
        );
        match body_res {
            Ok(body_written) => {
                wire_sent = wire_sent.saturating_add(body_written);
                if let Err(err) = conn.send_data(stream_id, Vec::new(), true)
                    && !shared.has_early_response()
                {
                    conn.cancel_stream(stream_id);
                    return Err(H2ExchangeError::Fatal(err));
                }
            }
            Err(err) => {
                if !shared.has_early_response() {
                    conn.cancel_stream(stream_id);
                    return Err(H2ExchangeError::Fatal(err));
                }
            }
        }
    }

    metrics.add_request_send_ms(elapsed_u32(send_start));
    metrics.add_request_wire_bytes(wire_sent);

    match shared.wait_head(params.guard) {
        Ok((head, _)) => {
            metrics.mark_ttfb();
            metrics.set_protocol(HttpProtocol::Http2);
            Ok((head, H2StreamBody::new(stream_id, Arc::clone(conn), shared)))
        }
        Err((err, retryable)) => {
            conn.cancel_stream(stream_id);
            if retryable {
                Err(H2ExchangeError::Retryable(err))
            } else {
                Err(H2ExchangeError::Fatal(err))
            }
        }
    }
}

fn build_request_header_block(params: &ExchangeParams<'_>) -> Result<(Vec<u8>, bool), HttpError> {
    let mut has_user_agent = false;
    let mut has_accept_encoding = false;
    let mut has_content_type = false;

    for h in params.headers {
        validate_header_name(&h.name)?;
        validate_header_value(&h.value)?;
        if h.name.eq_ignore_ascii_case("user-agent") {
            has_user_agent = true;
        } else if h.name.eq_ignore_ascii_case("accept-encoding") {
            has_accept_encoding = true;
        } else if h.name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
    }

    let scheme = if params.parsed.is_https { "https" } else { "http" };
    let mut owned: Vec<(String, String)> = Vec::with_capacity(params.headers.len() + 8);
    owned.push((":method".into(), params.method_str.to_owned()));
    owned.push((":scheme".into(), scheme.to_owned()));
    owned.push((":authority".into(), params.parsed.host_header.clone()));
    owned.push((":path".into(), params.parsed.path_and_query.clone()));

    if !has_user_agent && !params.user_agent.is_empty() {
        validate_header_value(params.user_agent)?;
        owned.push((
            "user-agent".into(),
            params.user_agent.trim_matches([' ', '\t']).to_owned(),
        ));
    }
    let auto_decompress = params.accept_compressed && !has_accept_encoding;
    if auto_decompress {
        owned.push(("accept-encoding".into(), "br, gzip, deflate".into()));
    }
    if !has_content_type && let Some(auto_ct) = params.body.auto_content_type() {
        owned.push((
            "content-type".into(),
            auto_ct.trim_matches([' ', '\t']).to_owned(),
        ));
    }
    if let Some(len) = params.body.content_length() {
        let expects_len = params.method_str.eq_ignore_ascii_case(HttpMethod::Post.as_str())
            || params.method_str.eq_ignore_ascii_case(HttpMethod::Put.as_str())
            || params.method_str.eq_ignore_ascii_case(HttpMethod::Patch.as_str());
        if len > 0 || expects_len {
            owned.push(("content-length".into(), len.to_string()));
        }
    }

    for h in params.headers {
        let lower = crate::url::lowercase_key(&h.name);
        let trimmed = h.value.trim_matches([' ', '\t']);
        if is_framing_header(&lower)
            || matches!(
                lower.as_str(),
                "keep-alive" | "proxy-connection" | "proxy-authorization" | "upgrade"
            )
            || (lower == "te" && !trimmed.eq_ignore_ascii_case("trailers"))
        {
            continue;
        }
        owned.push((lower, trimmed.to_owned()));
    }

    let refs: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    Ok((encode_headers(&refs), auto_decompress))
}
