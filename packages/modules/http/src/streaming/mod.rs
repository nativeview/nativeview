//! Credit-gated streaming HTTP engine (`open_stream`, `grant_read_credits`, `write_stream_chunk`,
//! `cancel_stream`), zero-RAM request body streaming, and pure-Rust SSE + NDJSON adapters.

pub mod body;
pub mod ndjson;
pub mod reader;
pub mod sse;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use nativeview_abi::NvModStatus;

use crate::client::HttpClient;
use crate::error::http_error_to_status;
use crate::spec::{
    HttpBodySource, HttpRequest, push_http_response_head, push_http_stream_chunk,
    push_http_stream_closed,
};

pub use ndjson::{DEFAULT_MAX_NDJSON_LINE_BYTES, NdjsonParser, NdjsonStream};
pub use reader::HttpResponseStream;
pub use sse::{ReconnectingSseStream, SseEvent, SseParser, SseReconnectConfig, SseStream};

use body::UploadChunkChannel;

const MAX_CHUNK_EMIT_BYTES: usize = 64 * 1024;
const UPLOAD_CHANNEL_BUFFER_BYTES: usize = 256 * 1024;

struct StreamControl {
    session_id: u64,
    credits: Mutex<u64>,
    cv: Condvar,
    cancel: Arc<AtomicBool>,
    upload_channel: Option<Arc<UploadChunkChannel>>,
}

impl StreamControl {
    fn grant(&self, additional: u32) {
        let mut guard = self.credits.lock().unwrap_or_else(|e| e.into_inner());
        *guard = guard.saturating_add(u64::from(additional));
        self.cv.notify_all();
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(ref ch) = self.upload_channel {
            ch.close();
        }
        self.cv.notify_all();
    }

    /// Blocks until `credits > 0` or `cancel` is triggered, returning how many bytes may be read
    /// in the next chunk (clamped to `MAX_CHUNK_EMIT_BYTES`).
    fn wait_for_credit(&self) -> Option<usize> {
        let mut guard = self.credits.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return None;
            }
            if *guard > 0 {
                let avail = usize::try_from(*guard).unwrap_or(MAX_CHUNK_EMIT_BYTES);
                return Some(avail.min(MAX_CHUNK_EMIT_BYTES));
            }
            let (next, _) = self
                .cv
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
        }
    }

    fn consume_credit(&self, bytes: usize) {
        let mut guard = self.credits.lock().unwrap_or_else(|e| e.into_inner());
        *guard = guard.saturating_sub(bytes as u64);
    }
}

/// Manages active credit-gated streams across sessions for `HttpSpec`.
pub(crate) struct StreamManager {
    next_stream_id: AtomicU64,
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
        Self {
            next_stream_id: AtomicU64::new(1),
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
        let upload_channel = is_push_upload
            .then(|| Arc::new(UploadChunkChannel::new(UPLOAD_CHANNEL_BUFFER_BYTES)));

        let stream_id = self.next_stream_id.fetch_add(1, Ordering::Relaxed);
        let control = Arc::new(StreamControl {
            session_id,
            credits: Mutex::new(u64::from(initial_read_credits)),
            cv: Condvar::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            upload_channel: upload_channel.clone(),
        });

        {
            let mut map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(stream_id, Arc::clone(&control));
        }

        let active_map = Arc::clone(&self.active);
        let spawn_res = std::thread::Builder::new()
            .name(format!("nv-http-stream-{stream_id}"))
            .spawn(move || {
                run_stream_worker(stream_id, client, req, control, upload_channel);
                active_map
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&stream_id);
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
        let ctrl = {
            let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&stream_id).cloned()
        };
        let Some(ctrl) = ctrl else {
            return Err(NvModStatus::NotFound);
        };
        ctrl.grant(additional_bytes);
        Ok(())
    }

    pub(crate) fn write_stream_chunk(
        &self,
        stream_id: u64,
        data: Vec<u8>,
        eof: bool,
    ) -> Result<(), NvModStatus> {
        let ctrl = {
            let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&stream_id).cloned()
        };
        let Some(ctrl) = ctrl else {
            return Err(NvModStatus::NotFound);
        };
        let Some(ref ch) = ctrl.upload_channel else {
            return Err(NvModStatus::InvalidArg);
        };
        ch.push(data, eof).map_err(|e| http_error_to_status(&e))
    }

    pub(crate) fn cancel_stream(&self, stream_id: u64) -> Result<(), NvModStatus> {
        let ctrl = {
            let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&stream_id).cloned()
        };
        let Some(ctrl) = ctrl else {
            return Err(NvModStatus::NotFound);
        };
        ctrl.cancel();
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

fn run_stream_worker(
    stream_id: u64,
    client: Arc<HttpClient>,
    req: HttpRequest,
    control: Arc<StreamControl>,
    upload_channel: Option<Arc<UploadChunkChannel>>,
) {
    let mut stream = match client.open_response_stream_internal(
        &req,
        Arc::clone(&control.cancel),
        upload_channel,
        false,
    ) {
        Ok(s) => s,
        Err(err) => {
            let _ = push_http_stream_closed(stream_id, http_error_to_status(&err), None);
            return;
        }
    };

    let _ = push_http_response_head(stream_id, stream.head().clone());

    let mut scratch = vec![0u8; MAX_CHUNK_EMIT_BYTES];
    loop {
        let Some(allowed) = control.wait_for_credit() else {
            let metrics = stream.finish_metrics();
            let _ = push_http_stream_closed(stream_id, NvModStatus::Cancelled, Some(metrics));
            return;
        };
        let want = allowed.min(scratch.len());
        match stream.read_chunk(&mut scratch[..want]) {
            Ok(0) => {
                let _ = push_http_stream_chunk(stream_id, &[], true);
                let metrics = stream.finish_metrics();
                let _ = push_http_stream_closed(stream_id, NvModStatus::Ok, Some(metrics));
                return;
            }
            Ok(n) => {
                control.consume_credit(n);
                let _ = push_http_stream_chunk(stream_id, &scratch[..n], false);
            }
            Err(err) => {
                let metrics = stream.finish_metrics();
                let _ = push_http_stream_closed(
                    stream_id,
                    http_error_to_status(&err),
                    Some(metrics),
                );
                return;
            }
        }
    }
}
