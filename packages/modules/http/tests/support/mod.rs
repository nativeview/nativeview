//! Loopback server helpers and Direct-FFI event capture shared by the HTTP integration tests.
#![allow(dead_code, clippy::unwrap_used)]

use core::ffi::c_void;
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_abi::codec::{ByteReader, NvDecode};
use nativeview_abi::{
    HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken, set_rust_module_event_sink,
};
use nativeview_http::{
    AuthChallenge, DownloadRequest, HttpConflictPolicy, HttpMethod, HttpResponseHead,
    HttpTransactionMetrics, HttpTransferMode, HttpTransferState, NV_MOD_HTTP_EVENT_AUTH_CHALLENGE,
    NV_MOD_HTTP_EVENT_RESPONSE_HEAD, NV_MOD_HTTP_EVENT_STREAM_CHUNK,
    NV_MOD_HTTP_EVENT_STREAM_CLOSED, NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS,
    NV_MOD_HTTP_EVENT_TRANSFER_STATE, NV_MOD_HTTP_SERVICE_ID, ResumeTransferRequest,
    TransferProgress, TransferStateEvent,
};

/// Reads one request head, or `None` when the peer closes first.
pub fn read_http_req_head(stream: &mut impl Read) -> Option<String> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(n) if n > 0 => buf.push(byte[0]),
            _ => return None,
        }
    }
    String::from_utf8(buf).ok()
}

/// Serves each connection on its own thread until the test process ends.
pub fn serve(handler: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let handler = Arc::clone(&handler);
            thread::spawn(move || {
                if let Some(head) = read_http_req_head(&mut stream) {
                    handler(&head, &mut stream);
                }
            });
        }
    });
    base
}

/// Every HTTP module event emitted while an [`EventSinkGuard`] is installed.
#[derive(Default)]
pub struct EventCapture {
    pub heads: Mutex<Vec<(u64, HttpResponseHead)>>,
    pub chunks: Mutex<Vec<(u64, Vec<u8>, bool)>>,
    pub closed: Mutex<Vec<(u64, NvModStatus, Option<HttpTransactionMetrics>)>>,
    pub progress: Mutex<Vec<TransferProgress>>,
    pub states: Mutex<Vec<TransferStateEvent>>,
    pub challenges: Mutex<Vec<AuthChallenge>>,
    pub bytes_delivered: AtomicUsize,
    changed: Mutex<()>,
    cv: Condvar,
}

impl EventCapture {
    pub fn body_of(&self, stream_id: u64) -> Vec<u8> {
        let chunks = self.chunks.lock().unwrap();
        let own = chunks.iter().filter(|(id, _, _)| *id == stream_id);
        own.flat_map(|(_, chunk, _)| chunk.clone()).collect()
    }

    pub fn wait_map<T>(
        &self,
        timeout: Duration,
        mut probe: impl FnMut(&Self) -> Option<T>,
    ) -> Option<T> {
        let deadline = Instant::now() + timeout;
        let mut guard = self.changed.lock().unwrap();
        loop {
            if let Some(value) = probe(self) {
                return Some(value);
            }
            let rem = deadline.checked_duration_since(Instant::now())?;
            guard = self
                .cv
                .wait_timeout(guard, rem.min(Duration::from_millis(25)))
                .unwrap()
                .0;
        }
    }

    pub fn wait_for(&self, timeout: Duration, mut pred: impl FnMut(&Self) -> bool) -> bool {
        self.wait_map(timeout, |c| pred(c).then_some(())).is_some()
    }

    pub fn wait_state(
        &self,
        transfer_id: &str,
        target: HttpTransferState,
        timeout: Duration,
    ) -> Option<TransferStateEvent> {
        self.wait_map(timeout, |c| {
            let states = c.states.lock().unwrap();
            states
                .iter()
                .find(|e| e.transfer_id == transfer_id && e.state == target)
                .cloned()
        })
    }

    pub fn wait_closed(&self, stream_id: u64, timeout: Duration) -> Option<NvModStatus> {
        self.wait_map(timeout, |c| {
            let closed = c.closed.lock().unwrap();
            closed
                .iter()
                .find(|(id, _, _)| *id == stream_id)
                .map(|(_, status, _)| *status)
        })
    }

    fn record(&self, event_id: u32, bytes: &[u8]) {
        let mut r = ByteReader::new(bytes);
        match event_id {
            NV_MOD_HTTP_EVENT_RESPONSE_HEAD => {
                let id = r.read_u64().unwrap();
                let head = HttpResponseHead::decode(&mut r).unwrap();
                self.heads.lock().unwrap().push((id, head));
            }
            NV_MOD_HTTP_EVENT_STREAM_CHUNK => {
                let id = r.read_u64().unwrap();
                let chunk = <Vec<u8>>::decode(&mut r).unwrap();
                let eof = r.read_bool().unwrap();
                self.bytes_delivered
                    .fetch_add(chunk.len(), Ordering::Relaxed);
                self.chunks.lock().unwrap().push((id, chunk, eof));
            }
            NV_MOD_HTTP_EVENT_STREAM_CLOSED => {
                let id = r.read_u64().unwrap();
                let status = NvModStatus::decode(&mut r).unwrap();
                let metrics = <Option<HttpTransactionMetrics>>::decode(&mut r).unwrap();
                self.closed.lock().unwrap().push((id, status, metrics));
            }
            NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS => {
                let progress = TransferProgress::decode(&mut r).unwrap();
                self.progress.lock().unwrap().push(progress);
            }
            NV_MOD_HTTP_EVENT_TRANSFER_STATE => {
                let state = TransferStateEvent::decode(&mut r).unwrap();
                self.states.lock().unwrap().push(state);
            }
            NV_MOD_HTTP_EVENT_AUTH_CHALLENGE => {
                let challenge = AuthChallenge::decode(&mut r).unwrap();
                self.challenges.lock().unwrap().push(challenge);
            }
            _ => return,
        }
        drop(self.changed.lock().unwrap());
        self.cv.notify_all();
    }
}

unsafe extern "C" fn capture_event(
    ctx: *mut c_void,
    _target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    if service_id == NV_MOD_HTTP_SERVICE_ID && !ctx.is_null() {
        // SAFETY: `ctx` is the capture leaked by `EventSinkGuard::install`, so it outlives any
        // worker that still holds the previous sink.
        let capture = unsafe { &*ctx.cast::<EventCapture>() };
        let bytes = if len == 0 || ptr.is_null() {
            &[]
        } else {
            // SAFETY: the emitter guarantees `ptr..ptr + len` for the duration of the call.
            unsafe { core::slice::from_raw_parts(ptr, len) }
        };
        capture.record(event_id, bytes);
    }
    NvModStatus::Ok.as_i32()
}

static SINK_LOCK: Mutex<()> = Mutex::new(());

/// Installs the process-global event sink, serializing the tests that use it.
pub struct EventSinkGuard {
    pub capture: Arc<EventCapture>,
    _serial: MutexGuard<'static, ()>,
}

impl EventSinkGuard {
    pub fn install() -> Self {
        let serial = SINK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let capture = Arc::new(EventCapture::default());
        set_rust_module_event_sink(NvDirectEventSink {
            sink_ctx: Arc::into_raw(Arc::clone(&capture)) as *mut c_void,
            emit_fn: Some(capture_event),
        });
        Self {
            capture,
            _serial: serial,
        }
    }
}

impl Drop for EventSinkGuard {
    fn drop(&mut self) {
        set_rust_module_event_sink(NvDirectEventSink::EMPTY);
    }
}

pub fn resume_request(id: &str, resume_token: Vec<u8>) -> ResumeTransferRequest {
    ResumeTransferRequest {
        transfer_id: Some(id.into()),
        resume_token,
        dest_path: None,
        conflict_policy: HttpConflictPolicy::Overwrite,
        expected_sha256: None,
        headers: Vec::new(),
        mode: HttpTransferMode::Foreground,
        constraints: None,
        timeout_ms: 0,
    }
}

pub fn download_request(id: &str, url: String, dest: &std::path::Path) -> DownloadRequest {
    DownloadRequest {
        transfer_id: Some(id.into()),
        url,
        method: HttpMethod::Get,
        headers: Vec::new(),
        dest_path: dest.to_string_lossy().into_owned(),
        conflict_policy: HttpConflictPolicy::Overwrite,
        expected_sha256: None,
        mode: HttpTransferMode::Foreground,
        constraints: None,
        timeout_ms: 0,
    }
}
