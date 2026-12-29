//! Dedicated OS worker pool running single-threaded Tokio `LocalSet` runtimes for `!Send`
//! `nativeview-view` streaming SSR requests, backed by [`nativeview_http_hyper::LocalSetPool`].

use core::future::Future;

use http::Response;
use nativeview_http_hyper::{HttpBody, LocalPoolError, LocalPoolJob, LocalSetPool};
use tokio::sync::{oneshot, OwnedSemaphorePermit};

use crate::options::{SsrLocalPoolConfig, SsrPageOptions, StreamPlan};
use crate::SsrError;

pub(crate) type HeadersTx = oneshot::Sender<Result<Response<HttpBody>, SsrError>>;

#[inline]
fn map_pool_err(err: LocalPoolError) -> SsrError {
    match err {
        LocalPoolError::Init(msg) => SsrError::PoolInit(msg),
        LocalPoolError::Overloaded => SsrError::PoolOverloaded,
        LocalPoolError::Closed => SsrError::PoolClosed,
    }
}

/// Cloneable handle to a fixed pool of dedicated OS worker threads running single-threaded Tokio
/// `LocalSet` runtimes for `!Send` streaming SSR tasks.
///
/// Dropping the last [`SsrLocalPool`] clone closes every worker channel immediately without
/// blocking; each worker finishes draining any already-dispatched streaming responses and exits
/// cleanly on its own thread.
#[derive(Clone)]
pub struct SsrLocalPool {
    pool: LocalSetPool,
}

impl core::fmt::Debug for SsrLocalPool {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SsrLocalPool")
            .field("worker_count", &self.pool.worker_count())
            .field("queue_capacity_per_worker", &self.pool.slots_per_worker())
            .finish()
    }
}

impl SsrLocalPool {
    /// Creates an [`SsrLocalPool`] with [`SsrLocalPoolConfig::default`]
    /// (`available_parallelism().clamp(1, 16)` workers).
    pub fn new() -> Result<Self, SsrError> {
        Self::with_config(SsrLocalPoolConfig::default())
    }

    /// Creates an [`SsrLocalPool`] with explicit worker count and per-worker bounded queue depth.
    pub fn with_config(config: SsrLocalPoolConfig) -> Result<Self, SsrError> {
        if config.queue_capacity_per_worker > tokio::sync::Semaphore::MAX_PERMITS {
            return Err(SsrError::PoolInit("SSR pool capacity is out of range".into()));
        }
        let pool = LocalSetPool::new(
            "nv-ssr",
            config.worker_count,
            config.queue_capacity_per_worker,
        )
        .map_err(map_pool_err)?;
        Ok(Self { pool })
    }

    /// Number of dedicated `LocalSet` worker threads in this pool.
    #[inline]
    pub fn worker_count(&self) -> usize {
        self.pool.worker_count()
    }

    /// Maximum queued + actively streaming renders per worker thread.
    #[inline]
    pub fn queue_capacity_per_worker(&self) -> usize {
        self.pool.slots_per_worker()
    }

    /// Renders a `nativeview-view` [`nativeview_view::ReactiveSurface`] bound to a
    /// [`nativeview_query_view::ErasedQueryClient`] on a dedicated `LocalSet` worker, uniting
    /// adaptive Light-DOM fast path, out-of-order Declarative Shadow DOM `<QuerySuspense>` slot
    /// streaming, atomic per-slot `NV0Q` v2 query dehydration, and `StateSlab` hydration snapshots.
    pub async fn render_reactive_query_streaming<F>(
        &self,
        page: SsrPageOptions,
        plan: StreamPlan,
        client: nativeview_query_view::ErasedQueryClient,
        build_surface: F,
    ) -> Result<Response<HttpBody>, SsrError>
    where
        F: FnOnce(nativeview_query_view::ErasedQueryClient) -> nativeview_view::ReactiveSurface
            + Send
            + 'static,
    {
        self.run_render(plan, move |headers_tx, permit| {
            crate::reactive::execute_reactive_query_render_streaming(
                page,
                plan,
                client,
                build_surface,
                headers_tx,
                permit,
            )
        })
        .await
    }

    /// Renders a `nativeview-view` [`nativeview_view::ReactiveSurface`] on a dedicated `LocalSet`
    /// worker, executing Frame 1 and Declarative Shadow DOM placement hygiene BEFORE emitting HTTP
    /// headers.
    ///
    /// - **Adaptive fast path**: When zero streaming slots suspend, resolves to a buffered
    ///   `Response<HttpBody::Full>` Light-DOM HTML5 document embedding any `StateSlab` snapshot.
    /// - **Streaming path**: When one or more slots suspend, resolves immediately to
    ///   `Response<HttpBody::Stream>` carrying the DSD shell while the `LocalSet` worker streams
    ///   out-of-order `<div slot>` deltas until completion, `plan.total_deadline`, or client
    ///   disconnect (which drops the `ReactiveSurface` and cancels all `!Send` tasks immediately).
    pub async fn render_reactive_streaming<F>(
        &self,
        page: SsrPageOptions,
        plan: StreamPlan,
        build_surface: F,
    ) -> Result<Response<HttpBody>, SsrError>
    where
        F: FnOnce() -> nativeview_view::ReactiveSurface + Send + 'static,
    {
        self.run_render(plan, move |headers_tx, permit| {
            crate::reactive::execute_reactive_render_streaming(
                page,
                plan,
                build_surface,
                headers_tx,
                permit,
            )
        })
        .await
    }

    /// Dispatches one render job and awaits its pre-headers response.
    async fn run_render<Fut>(
        &self,
        plan: StreamPlan,
        render: impl FnOnce(HeadersTx, OwnedSemaphorePermit) -> Fut + Send + 'static,
    ) -> Result<Response<HttpBody>, SsrError>
    where
        Fut: Future<Output = ()> + 'static,
    {
        let now = tokio::time::Instant::now();
        if plan.channel_capacity > tokio::sync::Semaphore::MAX_PERMITS
            || now.checked_add(plan.total_deadline).is_none()
            || now.checked_add(plan.keepalive_interval).is_none()
        {
            return Err(SsrError::Render("SSR stream budget is out of range".into()));
        }
        let (headers_tx, headers_rx) = oneshot::channel();
        let job: LocalPoolJob = Box::new(move |permit| Box::pin(render(headers_tx, permit)));
        let worker = self.pool.dispatch(job).map_err(map_pool_err)?;
        // A dropped sender with the worker's channel still open means the render task panicked
        // (Tokio contains task panics), not that the pool shut down.
        headers_rx.await.map_err(|_| {
            if worker.is_closed() {
                SsrError::PoolClosed
            } else {
                SsrError::Render("SSR render task panicked".into())
            }
        })?
    }
}
