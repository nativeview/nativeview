//! Credit-gated streaming HTTP engine (`open_stream`, `grant_read_credits`, `write_stream_chunk`,
//! `cancel_stream`), zero-RAM request body streaming, and pure-Rust SSE + NDJSON adapters.

pub mod body;
pub mod ndjson;
pub mod reader;
pub mod sse;
pub(crate) mod upload_channel;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;

use crate::client::{ExchangeKind, HttpClient};
use crate::error::http_error_to_status;
use crate::framing::clamp_len;
use crate::policy::DEFAULT_MAX_INFLIGHT;
use crate::spec::{
    HttpBodySource, HttpRequest, HttpTransactionMetrics, push_http_response_head,
    push_http_stream_chunk, push_http_stream_closed,
};

pub use ndjson::{DEFAULT_MAX_NDJSON_LINE_BYTES, NdjsonParser, NdjsonStream};
pub use reader::HttpResponseStream;
pub use sse::{
    DEFAULT_MAX_SSE_EVENT_BYTES, MAX_SSE_RETRY_DELAY_MS, ReconnectingSseStream, SseCloseHandle,
    SseConnectionState, SseEvent, SseParser, SseReconnectConfig, SseStream, SseStreamError,
    SseStreamOptions, is_event_stream_content_type, is_retryable_sse_status,
};

use body::UploadChunkChannel;

const MAX_CHUNK_EMIT_BYTES: usize = 64 * 1024;
const UPLOAD_CHANNEL_BUFFER_BYTES: usize = 256 * 1024;

struct StreamControl {
    session_id: u64,
    credits: Mutex<u64>,
    cv: Condvar,
    cancel: Arc<AtomicBool>,
    /// Set while the consumer has no credits left and therefore waits for nothing.
    paused: Arc<AtomicBool>,
    upload_channel: Option<Arc<UploadChunkChannel>>,
}

impl StreamControl {
    fn grant(&self, additional: u32) {
        let mut guard = self.credits.lock().unwrap_or_else(|e| e.into_inner());
        *guard = guard.saturating_add(u64::from(additional));
        self.paused.store(*guard == 0, Ordering::Release);
        self.cv.notify_all();
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(ref ch) = self.upload_channel {
            ch.close();
        }
        self.cv.notify_all();
    }

    /// Bytes the next chunk may carry.
    fn available_credit(&self) -> usize {
        let credits = *self.credits.lock().unwrap_or_else(|e| e.into_inner());
        clamp_len(credits, MAX_CHUNK_EMIT_BYTES)
    }

    /// Blocks until `credits > 0`, `cancel` is triggered, or `deadline` expires.
    fn wait_for_credit(&self, deadline: Instant) -> Result<(), NvModStatus> {
        let mut guard = self.credits.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(NvModStatus::Cancelled);
            }
            if *guard > 0 {
                return Ok(());
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(NvModStatus::IoError);
            };
            let (next, _) = self
                .cv
                .wait_timeout(guard, rem.min(Duration::from_millis(50)))
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
        }
    }

    fn consume_credit(&self, bytes: usize) {
        let mut guard = self.credits.lock().unwrap_or_else(|e| e.into_inner());
        *guard = guard.saturating_sub(bytes as u64);
        self.paused.store(*guard == 0, Ordering::Release);
    }
}

/// Manages active credit-gated streams across sessions for `HttpSpec`.
pub(crate) struct StreamManager {
    next_stream_id: AtomicU64,
    max_active_streams: usize,
    active: Arc<Mutex<HashMap<u64, Arc<StreamControl>>>>,
}

impl Default for StreamManager {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamManager {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::with_max_active(DEFAULT_MAX_INFLIGHT)
    }

    #[must_use]
    pub(crate) fn with_max_active(max_active_streams: usize) -> Self {
        Self {
            next_stream_id: AtomicU64::new(1),
            max_active_streams: max_active_streams.max(1),
            active: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Opens a credit-gated stream backed by `client`, spawning a dedicated streaming worker
    /// thread that enforces exact credit backpressure before reading each response chunk.
    pub(crate) fn open_stream(
        &self,
        session_id: u64,
        client: Arc<HttpClient>,
        req: HttpRequest,
        initial_read_credits: u32,
    ) -> Result<u64, NvModStatus> {
        let is_push_upload = matches!(req.body_source, Some(HttpBodySource::Stream));
        let upload_channel =
            is_push_upload.then(|| Arc::new(UploadChunkChannel::new(UPLOAD_CHANNEL_BUFFER_BYTES)));

        let control = Arc::new(StreamControl {
            session_id,
            credits: Mutex::new(u64::from(initial_read_credits)),
            cv: Condvar::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(initial_read_credits == 0)),
            upload_channel: upload_channel.clone(),
        });

        let stream_id = {
            let mut map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if map.len() >= self.max_active_streams {
                return Err(NvModStatus::IoError);
            }
            // Only here, because every ID below the next one counts as a stream that has ended.
            let id = self.next_stream_id.fetch_add(1, Ordering::Relaxed);
            map.insert(id, Arc::clone(&control));
            id
        };

        let active_map = Arc::clone(&self.active);
        let spawn_res = std::thread::Builder::new()
            .name(format!("nv-http-stream-{stream_id}"))
            .spawn(move || {
                let (status, metrics) =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run_stream_worker(stream_id, &client, &req, &control, upload_channel)
                    }))
                    .unwrap_or((NvModStatus::InternalError, None));
                // Releases producers still waiting in `write_stream_chunk`.
                control.cancel();
                active_map
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&stream_id);
                let _ = push_http_stream_closed(stream_id, status, metrics);
            });
        if spawn_res.is_err() {
            self.active
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&stream_id);
            return Err(NvModStatus::InternalError);
        }
        Ok(stream_id)
    }

    pub(crate) fn grant_read_credits(
        &self,
        stream_id: u64,
        additional_bytes: u32,
    ) -> Result<(), NvModStatus> {
        if let Some(ctrl) = self.find_unless_ended(stream_id)? {
            ctrl.grant(additional_bytes);
        }
        Ok(())
    }

    /// `None` for a stream that has ended: a caller cannot know that yet when it grants credits for
    /// the last chunk or cancels, so neither is an error.
    fn find_unless_ended(&self, stream_id: u64) -> Result<Option<Arc<StreamControl>>, NvModStatus> {
        let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let ctrl = map.get(&stream_id).cloned();
        let was_opened = (1..self.next_stream_id.load(Ordering::Relaxed)).contains(&stream_id);
        if ctrl.is_none() && !was_opened {
            return Err(NvModStatus::NotFound);
        }
        Ok(ctrl)
    }

    pub(crate) fn write_stream_chunk_async(
        &self,
        stream_id: u64,
        data: Vec<u8>,
        eof: bool,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) {
        let ctrl = {
            let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&stream_id).cloned()
        };
        let Some(ctrl) = ctrl else {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                on_done(Err(NvModStatus::NotFound));
            }));
            return;
        };
        let Some(ref ch) = ctrl.upload_channel else {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                on_done(Err(NvModStatus::InvalidArg));
            }));
            return;
        };
        ch.write_async(data, eof, on_done);
    }

    pub(crate) fn cancel_stream(&self, stream_id: u64) -> Result<(), NvModStatus> {
        if let Some(ctrl) = self.find_unless_ended(stream_id)? {
            ctrl.cancel();
        }
        Ok(())
    }

    pub(crate) fn cancel_session(&self, session_id: u64) {
        let ctrls: Vec<Arc<StreamControl>> = {
            let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            map.values()
                .filter(|c| c.session_id == session_id)
                .cloned()
                .collect()
        };
        for ctrl in ctrls {
            ctrl.cancel();
        }
    }

    pub(crate) fn cancel_all(&self) {
        let ctrls: Vec<Arc<StreamControl>> = {
            let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            map.values().cloned().collect()
        };
        for ctrl in ctrls {
            ctrl.cancel();
        }
    }
}

/// Delivers one stream and returns the status and metrics it closes with.
fn run_stream_worker(
    stream_id: u64,
    client: &HttpClient,
    req: &HttpRequest,
    control: &StreamControl,
    upload_channel: Option<Arc<UploadChunkChannel>>,
) -> (NvModStatus, Option<HttpTransactionMetrics>) {
    let mut stream = match client.open_exchange(
        req,
        Arc::clone(&control.cancel),
        ExchangeKind::Stream,
        upload_channel,
    ) {
        Ok(stream) => stream,
        Err(err) => return (http_error_to_status(&err), None),
    };
    let _ = push_http_response_head(stream_id, stream.head().clone());

    stream.stop_idle_clock_while(Arc::clone(&control.paused));
    let deadline = stream.deadline();
    let mut scratch = vec![0u8; MAX_CHUNK_EMIT_BYTES];
    let status = loop {
        // Without credits one byte is read ahead and held back, so that the end of the body is
        // reported without asking the consumer for credits it has no use for.
        let allowed = control.available_credit().max(1);
        match stream.read_chunk(&mut scratch[..allowed]) {
            Ok(0) => {
                let _ = push_http_stream_chunk(stream_id, &[], true);
                break NvModStatus::Ok;
            }
            Ok(n) => {
                if let Err(status) = control.wait_for_credit(deadline) {
                    break status;
                }
                control.consume_credit(n);
                let _ = push_http_stream_chunk(stream_id, &scratch[..n], false);
            }
            Err(err) => break http_error_to_status(&err),
        }
    };
    (status, Some(stream.finish_metrics()))
}
