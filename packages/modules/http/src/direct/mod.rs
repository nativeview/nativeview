//! Asynchronous [`HttpAsyncBackend`] trait, [`WireHttpClient`] adapter, and bounded-pool
//! [`DirectHttpEngine`] (`impl = "rust"`) implementing the full v2 [`crate::HttpHybrid`] surface.

mod hybrid_impl;

#[cfg(not(target_arch = "wasm32"))]
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Condvar, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::{self, JoinHandle};

use nativeview_abi::NvModStatus;
use nativeview_abi::codec::ByteTransport;

#[cfg(not(target_arch = "wasm32"))]
use crate::client::HttpClient;
#[cfg(not(target_arch = "wasm32"))]
use crate::error::http_error_to_status;
#[cfg(not(target_arch = "wasm32"))]
use crate::policy::{DEFAULT_MAX_INFLIGHT, DEFAULT_WORKER_THREADS};
#[cfg(not(target_arch = "wasm32"))]
use crate::session::SessionRegistry;
use crate::spec::wire::WireHttpClient;
#[cfg(not(target_arch = "wasm32"))]
use crate::spec::{HttpCookie, HttpSessionConfig};
use crate::spec::{HttpRequest, HttpResponse};
#[cfg(not(target_arch = "wasm32"))]
use crate::streaming::StreamManager;
#[cfg(not(target_arch = "wasm32"))]
use crate::transfer::{Owner, TransferManager};

/// Completion callback delivered once for an asynchronous HTTP request.
pub type HttpDoneFn = Box<dyn FnOnce(Result<HttpResponse, NvModStatus>) + Send>;

/// Asynchronous HTTP backend seam implemented by [`DirectHttpEngine`] (native thread pool),
/// [`WireHttpClient`] (WASM guest / `nv://pair` `ByteTransport`), and browser fetch leaves.
pub trait HttpAsyncBackend: Send + Sync {
    /// Starts an asynchronous HTTP request and delivers the response or status to `on_done`.
    ///
    /// Returns an optional backend-scoped cancellation handle that can be passed to [`Self::cancel`].
    fn send(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64>;

    /// Requests cooperative cancellation of an in-flight request started by [`Self::send`].
    fn cancel(&self, _request_id: u64) {}
}

impl<T: HttpAsyncBackend + ?Sized> HttpAsyncBackend for Arc<T> {
    #[inline]
    fn send(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        (**self).send(req, on_done)
    }

    #[inline]
    fn cancel(&self, request_id: u64) {
        (**self).cancel(request_id);
    }
}

impl<T: ByteTransport> HttpAsyncBackend for WireHttpClient<T> {
    #[inline]
    fn send(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        WireHttpClient::send(self, req, on_done)
    }

    #[inline]
    fn cancel(&self, request_id: u64) {
        self.transport().cancel_async(request_id);
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct QueuedJob {
    request_id: u64,
    session_id: u64,
    client: Arc<HttpClient>,
    req: HttpRequest,
    cancel: Arc<AtomicBool>,
    on_done: HttpDoneFn,
}

#[cfg(not(target_arch = "wasm32"))]
struct PoolState {
    queue: VecDeque<QueuedJob>,
    inflight: HashMap<u64, (u64, Arc<AtomicBool>)>,
    shutdown: bool,
    workers_spawned: bool,
}

/// Clients number their requests from 1 on, and share `inflight` with requests numbered here.
#[cfg(not(target_arch = "wasm32"))]
const FIRST_INTERNAL_ID: u64 = 1 << 63;

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct PoolInner {
    pub sessions: SessionRegistry,
    pub streams: StreamManager,
    pub transfers: TransferManager,
    worker_threads: usize,
    max_inflight: usize,
    next_id: AtomicU64,
    state: Mutex<PoolState>,
    cv: Condvar,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

/// Off-UI Direct-FFI HTTP engine (`impl = "rust"`) backed by [`HttpClient`], isolated sessions,
/// credit-gated streaming, resumable disk transfers, and a bounded worker thread pool.
#[cfg(not(target_arch = "wasm32"))]
pub struct DirectHttpEngine {
    pub(super) inner: Arc<PoolInner>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for DirectHttpEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl DirectHttpEngine {
    /// Creates a [`DirectHttpEngine`] using the strict default [`HttpClient`] (`SsrfPolicy::BlockNonGlobal`).
    #[must_use]
    pub fn new() -> Self {
        Self::with_client(HttpClient::new())
    }

    /// Creates a [`DirectHttpEngine`] with a custom [`HttpClient`] and default worker pool limits.
    #[must_use]
    pub fn with_client(client: HttpClient) -> Self {
        Self::with_pool(client, DEFAULT_WORKER_THREADS, DEFAULT_MAX_INFLIGHT)
    }

    /// Creates a [`DirectHttpEngine`] with explicit worker thread count and in-flight ceiling.
    #[must_use]
    pub fn with_pool(client: HttpClient, worker_threads: usize, max_inflight: usize) -> Self {
        let inner = Arc::new(PoolInner {
            sessions: SessionRegistry::new(client),
            streams: StreamManager::with_max_active(max_inflight.max(1)),
            transfers: TransferManager::new(),
            worker_threads: worker_threads.max(1),
            max_inflight: max_inflight.max(1),
            next_id: AtomicU64::new(FIRST_INTERNAL_ID),
            state: Mutex::new(PoolState {
                queue: VecDeque::new(),
                inflight: HashMap::new(),
                shutdown: false,
                workers_spawned: false,
            }),
            cv: Condvar::new(),
            handles: Mutex::new(Vec::new()),
        });
        Self { inner }
    }

    /// Bind a WebView's cookie jar before starting the engine. Only sessions
    /// requesting SharedWithWebView read and update this jar.
    pub fn with_webview_cookie_jar(
        mut self,
        jar: Arc<crate::CookieJar>,
    ) -> Result<Self, NvModStatus> {
        if !jar.is_enabled() {
            return Err(NvModStatus::InvalidArg);
        }
        Arc::get_mut(&mut self.inner)
            .ok_or(NvModStatus::InvalidArg)?
            .sessions
            .webview_jar = Some(jar);
        Ok(self)
    }

    /// Keeps the journals of background sessions below `root` instead of the per-user default.
    /// Must be called before the engine is used.
    #[must_use]
    pub fn with_state_dir(mut self, root: impl Into<std::path::PathBuf>) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.sessions.state_root = Some(root.into());
        }
        self
    }

    /// Creates a session and, for a background session, continues the transfers recorded under its
    /// identifier.
    pub(super) fn create_session_impl(
        &self,
        config: HttpSessionConfig,
    ) -> Result<u64, NvModStatus> {
        let session_id = self.inner.sessions.create_session(config)?;
        let session = self.inner.sessions.get(session_id)?;
        self.inner.transfers.restore(&session.owner(session_id));
        Ok(session_id)
    }

    pub(super) fn ack_background_session_impl(&self, id: &str) -> Result<(), NvModStatus> {
        let session_id = self
            .inner
            .sessions
            .find_background(id)
            .ok_or(NvModStatus::NotFound)?;
        self.inner.transfers.acknowledge(session_id);
        Ok(())
    }

    /// Returns a reference to the default session's underlying [`HttpClient`].
    #[must_use]
    pub fn client(&self) -> &HttpClient {
        self.inner.sessions.default_client()
    }

    /// Returns the number of currently queued or executing buffered requests.
    #[must_use]
    pub fn inflight_count(&self) -> usize {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .inflight
            .len()
    }

    fn ensure_workers_spawned(&self) -> Result<(), NvModStatus> {
        {
            let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.shutdown {
                return Err(NvModStatus::Cancelled);
            }
            if st.workers_spawned {
                return Ok(());
            }
        }

        let mut handles = self.inner.handles.lock().unwrap_or_else(|e| e.into_inner());
        {
            let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.shutdown {
                return Err(NvModStatus::Cancelled);
            }
            if st.workers_spawned {
                return Ok(());
            }
        }

        let count = self.inner.worker_threads;
        let mut spawned = 0usize;
        for idx in 0..count {
            let pool = Arc::clone(&self.inner);
            if let Ok(handle) = thread::Builder::new()
                .name(format!("nv-http-worker-{idx}"))
                .spawn(move || worker_loop(pool))
            {
                handles.push(handle);
                spawned += 1;
            }
        }

        if spawned == 0 {
            return Err(NvModStatus::InternalError);
        }

        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        st.workers_spawned = true;
        if st.shutdown {
            Err(NvModStatus::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Enqueues an asynchronous HTTP request under a caller-supplied `request_id`.
    pub fn send_with_id(&self, request_id: u64, req: HttpRequest, on_done: HttpDoneFn) -> bool {
        let session_id = req.session_id;
        self.enqueue(request_id, session_id, req, on_done)
    }

    pub(super) fn enqueue(
        &self,
        request_id: u64,
        session_id: u64,
        req: HttpRequest,
        on_done: HttpDoneFn,
    ) -> bool {
        if let Err(status) = self.ensure_workers_spawned() {
            on_done(Err(status));
            return false;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.shutdown {
            drop(st);
            on_done(Err(NvModStatus::Cancelled));
            return false;
        }
        if st.inflight.contains_key(&request_id) {
            drop(st);
            on_done(Err(NvModStatus::InvalidArg));
            return false;
        }
        if st.inflight.len() >= self.inner.max_inflight {
            drop(st);
            on_done(Err(NvModStatus::IoError));
            return false;
        }
        // Looked up under the queue lock: `close_session` removes the session before it drains the
        // queue, so a job is either refused here or cancelled there.
        let session = match self.inner.sessions.get(session_id) {
            Ok(session) => session,
            Err(status) => {
                drop(st);
                on_done(Err(status));
                return false;
            }
        };
        st.inflight
            .insert(request_id, (session_id, Arc::clone(&cancel)));
        st.queue.push_back(QueuedJob {
            request_id,
            session_id,
            client: Arc::clone(&session.client),
            req,
            cancel,
            on_done,
        });
        self.inner.cv.notify_one();
        true
    }

    pub(super) fn cancel_request(&self, request_id: u64) {
        let mut removed_queued: Option<QueuedJob> = None;
        {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, flag)) = st.inflight.get(&request_id) {
                flag.store(true, Ordering::Release);
            }
            if let Some(pos) = st.queue.iter().position(|j| j.request_id == request_id) {
                removed_queued = st.queue.remove(pos);
                st.inflight.remove(&request_id);
            }
        }
        if let Some(job) = removed_queued {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (job.on_done)(Err(NvModStatus::Cancelled));
            }));
        }
    }

    pub(super) fn send_beacon_impl(
        &self,
        session_id: u64,
        req: HttpRequest,
    ) -> Result<bool, NvModStatus> {
        req.validate_beacon()?;
        self.inner.sessions.get(session_id)?;
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        Ok(self.enqueue(id, session_id, req, Box::new(|_| {})))
    }

    pub(super) fn close_session_impl(&self, session_id: u64) -> Result<(), NvModStatus> {
        // Validate and remove the session first so `session_id == 0` / unknown IDs fail with
        // zero side effects and no concurrent caller can enqueue new work on a closing session.
        let session = self.inner.sessions.close_session(session_id)?;
        self.inner.streams.cancel_session(session_id);
        self.inner
            .transfers
            .close_session(session_id, session.journal.as_deref());
        let mut drained = Vec::new();
        {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            for (sid, flag) in st.inflight.values() {
                if *sid == session_id {
                    flag.store(true, Ordering::Release);
                }
            }
            let mut kept = VecDeque::with_capacity(st.queue.len());
            while let Some(job) = st.queue.pop_front() {
                if job.session_id == session_id {
                    st.inflight.remove(&job.request_id);
                    drained.push(job);
                } else {
                    kept.push_back(job);
                }
            }
            st.queue = kept;
        }
        for job in drained {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (job.on_done)(Err(NvModStatus::Cancelled));
            }));
        }
        Ok(())
    }

    /// Refuses an operation that was registered while its session was being closed, since
    /// `close_session` may have cancelled the session's operations before this one was added.
    fn ensure_session_open<T>(
        &self,
        session_id: u64,
        started: T,
        cancel: impl FnOnce(&PoolInner, &T) -> Result<(), NvModStatus>,
    ) -> Result<T, NvModStatus> {
        if let Err(status) = self.inner.sessions.get(session_id) {
            let _ = cancel(&self.inner, &started);
            return Err(status);
        }
        Ok(started)
    }

    pub(super) fn open_stream_impl(
        &self,
        session_id: u64,
        req: HttpRequest,
        initial_read_credits: u32,
    ) -> Result<u64, NvModStatus> {
        let session = self.inner.sessions.get(session_id)?;
        let stream_id = self.inner.streams.open_stream(
            session_id,
            Arc::clone(&session.client),
            req,
            initial_read_credits,
        )?;
        self.ensure_session_open(session_id, stream_id, |inner, id| {
            inner.streams.cancel_stream(*id)
        })
    }

    /// Runs one of the [`TransferManager`] starters for an open session; the transfer is cancelled
    /// again when the session closed in the meantime.
    pub(super) fn start_transfer<R>(
        &self,
        session_id: u64,
        req: R,
        start: fn(&TransferManager, Owner, R) -> Result<String, NvModStatus>,
    ) -> Result<String, NvModStatus> {
        let session = self.inner.sessions.get(session_id)?;
        let id = start(&self.inner.transfers, session.owner(session_id), req)?;
        self.ensure_session_open(session_id, id, |inner, id| {
            inner.transfers.cancel_transfer(id)
        })
    }

    pub(super) fn clear_cache_impl(&self, session_id: u64) -> Result<(), NvModStatus> {
        let session = self.inner.sessions.get(session_id)?;
        session.client.clear_cache();
        Ok(())
    }

    pub(super) fn get_cookies_impl(
        &self,
        session_id: u64,
        url: &str,
    ) -> Result<Vec<HttpCookie>, NvModStatus> {
        let session = self.inner.sessions.get(session_id)?;
        session
            .client
            .get_cookies(url)
            .map_err(|e| http_error_to_status(&e))
    }

    pub(super) fn set_cookie_impl(
        &self,
        session_id: u64,
        url: &str,
        cookie: HttpCookie,
    ) -> Result<(), NvModStatus> {
        let session = self.inner.sessions.get(session_id)?;
        session
            .client
            .set_cookie(url, &cookie)
            .map_err(|e| http_error_to_status(&e))
    }

    pub(super) fn clear_cookies_impl(&self, session_id: u64) -> Result<(), NvModStatus> {
        let session = self.inner.sessions.get(session_id)?;
        session.client.clear_cookies();
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn worker_loop(pool: Arc<PoolInner>) {
    loop {
        let job = {
            let mut st = pool.state.lock().unwrap_or_else(|e| e.into_inner());
            while st.queue.is_empty() && !st.shutdown {
                st = pool.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            if st.shutdown && st.queue.is_empty() {
                return;
            }
            st.queue.pop_front()
        };
        let Some(job) = job else {
            continue;
        };

        let result = if job.cancel.load(Ordering::Acquire) {
            Err(NvModStatus::Cancelled)
        } else {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                job.client
                    .send_cancellable(&job.req, &job.cancel)
                    .map_err(|e| http_error_to_status(&e))
            })) {
                Ok(res) => res,
                Err(_) => Err(NvModStatus::InternalError),
            }
        };

        {
            let mut st = pool.state.lock().unwrap_or_else(|e| e.into_inner());
            st.inflight.remove(&job.request_id);
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (job.on_done)(result);
        }));
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for DirectHttpEngine {
    fn drop(&mut self) {
        self.inner.streams.cancel_all();
        self.inner.transfers.shut_down();
        let mut drained = Vec::new();
        {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            for (_, flag) in st.inflight.values() {
                flag.store(true, Ordering::Release);
            }
            while let Some(job) = st.queue.pop_front() {
                st.inflight.remove(&job.request_id);
                drained.push(job);
            }
            self.inner.cv.notify_all();
        }
        for job in drained {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (job.on_done)(Err(NvModStatus::Cancelled));
            }));
        }
        let handles = {
            let mut guard = self.inner.handles.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard)
        };
        let current_id = thread::current().id();
        for h in handles {
            if h.thread().id() != current_id {
                let _ = h.join();
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl HttpAsyncBackend for DirectHttpEngine {
    fn send(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let session_id = req.session_id;
        if self.enqueue(id, session_id, req, on_done) {
            Some(id)
        } else {
            None
        }
    }

    fn cancel(&self, request_id: u64) {
        self.cancel_request(request_id);
    }
}

/// On `wasm32`, Direct-FFI HTTP requests are served via [`WireHttpClient`] (WASM guest host bridge)
/// or the browser fetch leaf (`nativeview-http-browser`); [`DirectHttpEngine`] fails cleanly with
/// [`NvModStatus::Unsupported`].
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
pub struct DirectHttpEngine;

#[cfg(target_arch = "wasm32")]
impl DirectHttpEngine {
    /// Creates a `wasm32` placeholder [`DirectHttpEngine`].
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Rejects asynchronous HTTP requests on `wasm32` with [`NvModStatus::Unsupported`].
    pub fn send_with_id(&self, _request_id: u64, _req: HttpRequest, on_done: HttpDoneFn) -> bool {
        on_done(Err(NvModStatus::Unsupported));
        false
    }
}

#[cfg(target_arch = "wasm32")]
impl HttpAsyncBackend for DirectHttpEngine {
    fn send(&self, _req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
}
