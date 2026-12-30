//! `nativeview-view` / `nativeview-reactive` Server-Side Rendering ([`ReactiveSsr`]) with
//! `StateSlab` hydration snapshot embedding, adaptive Light-DOM fast path, Declarative Shadow DOM
//! `<slot>` streaming ([`StreamingSuspense`]), and immediate `< 250ms` client-disconnect
//! cancellation.

#[cfg(feature = "hyper")]
mod query_stream;
mod snapshot;
pub(crate) mod stream_core;

#[cfg(feature = "hyper")]
pub(crate) use query_stream::execute_reactive_query_render_streaming;

use core::cell::RefCell;
use core::marker::PhantomData;
use std::rc::Rc;

#[cfg(feature = "hyper")]
use bytes::Bytes;
#[cfg(feature = "hyper")]
use http::Response;
use nativeview_abi::SurfaceId;
#[cfg(feature = "hyper")]
use nativeview_backend_web::NV_STREAM_KEEPALIVE_COMMENT;
use nativeview_backend_web::{sanitize_stream_slot_id, StreamingError};
#[cfg(feature = "hyper")]
use nativeview_http_hyper::HttpBody;
use nativeview_reactive::{
    create_child_scope, current_scope_id, in_scope, provide_context_in_scope, try_use_context,
};
use nativeview_view::{table_fn, ChildTarget, MountCx, Node, ReactiveSurface, SuspenseBoundary, View};
use nativeview_web_html::{register_web_html_tables, StreamBoundary, StreamSlotRole};
#[cfg(feature = "hyper")]
use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit};

use crate::options::SsrPageOptions;
#[cfg(feature = "hyper")]
use crate::options::StreamPlan;
#[cfg(feature = "hyper")]
use crate::render::send_chunk_until_deadline;
#[cfg(feature = "hyper")]
use crate::SsrLocalPool;
use crate::SsrError;

pub use snapshot::{extract_state_snapshot, push_state_snapshot_tag, STATE_SNAPSHOT_SCRIPT_TYPE};
use stream_core::{flush_reactive_until_quiescent, render_fast_path_html};
#[cfg(feature = "hyper")]
use stream_core::{PreparedSsr, FINAL_TRAILER_GRACE};

/// Internal context installed on `ScopeId::ROOT` during reactive streaming SSR so
/// [`StreamingSuspense`] validates slot IDs pre-headers and bubbles nested boundaries into their
/// enclosing DSD slot.
#[derive(Clone, Default)]
pub(crate) struct ReactiveSsrBoundaryTracker {
    error: Rc<RefCell<Option<StreamingError>>>,
}

impl ReactiveSsrBoundaryTracker {
    fn install(surface: &ReactiveSurface) -> Self {
        let tracker = Self::default();
        surface.in_root_scope(|| provide_context_in_scope(nativeview_reactive::ScopeId::ROOT, tracker.clone()));
        tracker
    }

    fn record_error(&self, err: StreamingError) {
        let mut slot = self.error.borrow_mut();
        if slot.is_none() {
            *slot = Some(err);
        }
    }

    pub(crate) fn take_error(&self) -> Option<StreamingError> {
        self.error.borrow_mut().take()
    }
}

/// Marker context provided inside an outer SSR [`StreamingSuspense`] so nested
/// [`StreamingSuspense`] boundaries bubble suspension to the outer slot rather than emitting an
/// unprojectable nested `<slot>` or taking the fast path with stuck fallback HTML.
#[derive(Clone, Copy)]
struct InDeferredReactiveSuspense(bool);

/// Output produced by [`ReactiveSsr::render_to_string_with_snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactiveSsrOutput {
    /// Final response status after mounting the root.
    pub status: http::StatusCode,
    /// Committed HTTP fields, preserving repeated cookies.
    pub headers: http::HeaderMap,
    /// Complete HTML5 document (including any embedded `StateSlab` hydration snapshot tag).
    pub html: String,
    /// Raw `StateSlab` binary snapshot bytes from `ReactiveSurface::dump_all_state()`.
    pub state_snapshot: Vec<u8>,
}

/// Declarative Shadow DOM streaming suspense boundary for `nativeview-view`.
///
/// Wraps [`SuspenseBoundary`] in a `StreamBoundary { suspense: slot_id }` container and stamps
/// `StreamBoundary { stream_slot: slot_id, slot_role: Some(Output) }` on its fallback branch so
/// [`nativeview_backend_web::WebBackend::render_ssr_streaming_shell`] emits
/// `<slot name="nv-slot-{slot_id}">` while suspended and streams `<div slot="nv-slot-{slot_id}">`
/// out-of-order once descendant [`nativeview_reactive::SuspendGuard`]s resolve.
pub struct StreamingSuspense<V, FB, FV> {
    slot_id: String,
    content: V,
    fallback: FB,
    _marker: PhantomData<fn() -> FV>,
}

impl<V: View + 'static, FV: View + 'static, FB: Fn() -> FV + 'static>
    StreamingSuspense<V, FB, FV>
{
    /// Creates a streaming suspense boundary for `slot_id` with primary `content` and `fallback`.
    #[inline]
    pub fn new(slot_id: impl Into<String>, content: V, fallback: FB) -> Self {
        Self {
            slot_id: slot_id.into(),
            content,
            fallback,
            _marker: PhantomData,
        }
    }
}

impl<V: View + 'static, FV: View + 'static, FB: Fn() -> FV + 'static> View
    for StreamingSuspense<V, FB, FV>
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        register_web_html_tables();
        let tracker = try_use_context::<ReactiveSsrBoundaryTracker>();
        let in_deferred = try_use_context::<InDeferredReactiveSuspense>().is_some_and(|d| d.0);
        let is_ssr = tracker.is_some();

        let Some(clean_id) = sanitize_stream_slot_id(&self.slot_id) else {
            if let Some(tr) = tracker {
                tr.record_error(StreamingError::InvalidSlotId(self.slot_id));
            }
            return;
        };

        // Nested `StreamingSuspense` during SSR: never emit a nested `stream_slot` (unprojectable
        // in DSD) and let descendant `SuspendGuard`s suspend the outer `StreamingSuspense` so the
        // outer slot streams atomically once its entire subtree settles.
        if is_ssr && in_deferred {
            let outer_id = clean_id;
            Node::new()
                .with(table_fn(move |tx, node| {
                    tx.edit::<StreamBoundary>(node).suspense(&outer_id);
                }))
                .child(self.content)
                .mount(cx, target);
            return;
        }

        let parent_scope = current_scope_id();
        let Some(boundary_scope) = create_child_scope(parent_scope) else {
            return;
        };
        let outer_id = clean_id.clone();
        let slot_id = clean_id;
        let fallback_fn = self.fallback;

        in_scope(boundary_scope, || {
            if is_ssr {
                provide_context_in_scope(boundary_scope, InDeferredReactiveSuspense(true));
            }
            Node::new()
                .with(table_fn(move |tx, node| {
                    tx.edit::<StreamBoundary>(node).suspense(&outer_id);
                }))
                .child(SuspenseBoundary::new(self.content, move || {
                    let id = slot_id.clone();
                    Node::new()
                        .with(table_fn(move |tx, node| {
                            tx.edit::<StreamBoundary>(node)
                                .stream_slot(&id)
                                .slot_role(Some(StreamSlotRole::Output));
                        }))
                        .child((fallback_fn)())
                }))
                .mount(cx, target);
        });
    }
}

/// Namespace for `nativeview-view` / `nativeview-reactive` SSR helpers.
///
/// # Examples
///
/// ```rust
/// use nativeview_backend_web::WebBackend;
/// use nativeview_ssr::{ReactiveSsr, SsrPageOptions};
/// use nativeview_view::Text;
///
/// let page = SsrPageOptions::new("Hello", WebBackend::new);
/// let html = ReactiveSsr::render_to_string(&page, || Text("Hi SSR")).unwrap();
/// assert!(html.contains("Hi SSR"));
/// ```
pub struct ReactiveSsr;

impl ReactiveSsr {
    /// Synchronously renders a `nativeview-view` root into a complete Light-DOM HTML5 document,
    /// embedding any populated `StateSlab` snapshot for client hydration.
    pub fn render_to_string<V: View + 'static>(
        page: &SsrPageOptions,
        root: impl FnOnce() -> V + 'static,
    ) -> Result<String, SsrError> {
        Ok(Self::render_to_string_with_snapshot(page, root)?.html)
    }

    /// Synchronously renders a `nativeview-view` root, returning both the HTML5 document and the
    /// raw `StateSlab` snapshot bytes.
    pub fn render_to_string_with_snapshot<V: View + 'static>(
        page: &SsrPageOptions,
        root: impl FnOnce() -> V + 'static,
    ) -> Result<ReactiveSsrOutput, SsrError> {
        if let Some(bytes) = page.shell()? {
            let control = crate::ResponseControl::new(page.response.clone());
            let response = page.commit_response(&control, false)?;
            let html = if crate::response::bodyless(response.status()) {
                String::new()
            } else {
                String::from_utf8(bytes.to_vec()).map_err(|e| SsrError::Render(e.to_string()))?
            };
            return Ok(ReactiveSsrOutput {
                status: response.status(),
                headers: response.into_parts().0.headers,
                html,
                state_snapshot: Vec::new(),
            });
        }
        register_web_html_tables();
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, root);
        let tracker = ReactiveSsrBoundaryTracker::install(&surface);
        let control = page.install_response(&surface);
        let mut backend = (page.web_backend)();
        let mut frame_id = 1u64;
        flush_reactive_until_quiescent(&mut surface, &mut backend, &mut frame_id)?;
        if let Some(err) = tracker.take_error() {
            return Err(SsrError::Streaming(err));
        }

        let response = page.commit_response(&control, false)?;
        let state_snapshot = surface.dump_all_state();
        let html = if crate::response::bodyless(response.status()) {
            String::new()
        } else {
            render_fast_path_html(page, &backend, surface.store(), None, &state_snapshot)
        };
        Ok(ReactiveSsrOutput {
            status: response.status(),
            headers: response.into_parts().0.headers,
            html,
            state_snapshot,
        })
    }

    /// Renders a [`ReactiveSurface`] on `pool`'s dedicated `LocalSet` workers with adaptive
    /// Light-DOM fast path, out-of-order Declarative Shadow DOM streaming, `StateSlab` hydration
    /// snapshot embedding, and `< 250ms` client-disconnect cancellation.
    #[cfg(feature = "hyper")]
    pub async fn render_stream<F>(
        pool: &SsrLocalPool,
        page: SsrPageOptions,
        plan: StreamPlan,
        build_surface: F,
    ) -> Result<Response<HttpBody>, SsrError>
    where
        F: FnOnce() -> ReactiveSurface + Send + 'static,
    {
        pool.render_reactive_streaming(page, plan, build_surface).await
    }

    /// Renders a [`ReactiveSurface`] bound to a [`nativeview_query_view::ErasedQueryClient`] on
    /// `pool`'s dedicated `LocalSet` workers with adaptive Light-DOM fast path, out-of-order
    /// Declarative Shadow DOM `<QuerySuspense>` streaming, atomic per-slot `NV0Q` v2 query
    /// dehydration, and `StateSlab` hydration snapshot embedding.
    #[cfg(feature = "hyper")]
    pub async fn render_query_stream<F>(
        pool: &SsrLocalPool,
        page: SsrPageOptions,
        plan: StreamPlan,
        client: nativeview_query_view::ErasedQueryClient,
        build_surface: F,
    ) -> Result<Response<HttpBody>, SsrError>
    where
        F: FnOnce(nativeview_query_view::ErasedQueryClient) -> ReactiveSurface + Send + 'static,
    {
        pool.render_reactive_query_streaming(page, plan, client, build_surface)
            .await
    }
}

/// Synchronously renders a `nativeview-view` root into a complete HTML5 document (embedding any
/// populated `StateSlab` snapshot for hydration).
pub fn render_reactive_to_string<V: View + 'static>(
    page: &SsrPageOptions,
    root: impl FnOnce() -> V + 'static,
) -> Result<String, SsrError> {
    ReactiveSsr::render_to_string(page, root)
}

/// Renders a [`ReactiveSurface`] on `pool`'s dedicated `LocalSet` workers, streaming out-of-order
/// Declarative Shadow DOM slots when suspended or taking the buffered Light-DOM fast path when
/// zero slots suspend.
#[cfg(feature = "hyper")]
pub async fn render_reactive_stream<F>(
    pool: &SsrLocalPool,
    page: SsrPageOptions,
    plan: StreamPlan,
    build_surface: F,
) -> Result<Response<HttpBody>, SsrError>
where
    F: FnOnce() -> ReactiveSurface + Send + 'static,
{
    ReactiveSsr::render_stream(pool, page, plan, build_surface).await
}

/// Renders a [`ReactiveSurface`] + [`nativeview_query_view::ErasedQueryClient`] on `pool`'s
/// dedicated `LocalSet` workers with streaming `<QuerySuspense>` slots and `NV0Q` v2 chunks.
#[cfg(feature = "hyper")]
pub async fn render_reactive_query_stream<F>(
    pool: &SsrLocalPool,
    page: SsrPageOptions,
    plan: StreamPlan,
    client: nativeview_query_view::ErasedQueryClient,
    build_surface: F,
) -> Result<Response<HttpBody>, SsrError>
where
    F: FnOnce(nativeview_query_view::ErasedQueryClient) -> ReactiveSurface + Send + 'static,
{
    ReactiveSsr::render_query_stream(pool, page, plan, client, build_surface).await
}

/// Drives any [`PreparedSsr`] (reactive or reactive+query) on a dedicated Tokio `LocalSet` worker,
/// holding `_render_slot` until completion, `plan.total_deadline`, or client disconnect.
#[cfg(feature = "hyper")]
pub(crate) async fn drive_tokio_prepared_ssr(
    plan: StreamPlan,
    prepared: Result<PreparedSsr, SsrError>,
    headers_tx: oneshot::Sender<Result<Response<HttpBody>, SsrError>>,
    _render_slot: OwnedSemaphorePermit,
) {
    let prepared = match prepared {
        Ok(p) => p,
        Err(err) => {
            let _ = headers_tx.send(Err(err));
            return;
        }
    };

    let mut state = match prepared {
        PreparedSsr::FastPath { response, body } => {
            let _ = headers_tx.send(Ok(response.map(|_| HttpBody::full(body))));
            return;
        }
        PreparedSsr::Streaming(state) => state,
    };

    let (tx, rx) = mpsc::channel::<Bytes>(plan.channel_capacity.max(1));
    if tx.try_send(state.take_initial_bytes()).is_err() {
        let _ = headers_tx.send(Err(SsrError::PoolClosed));
        return;
    }

    let resp = std::mem::take(&mut state.response).map(|_| HttpBody::stream(rx));

    if headers_tx.send(Ok(resp)).is_err() {
        return;
    }

    let deadline = tokio::time::sleep(plan.total_deadline);
    tokio::pin!(deadline);

    let mut keepalive = (!plan.keepalive_interval.is_zero())
        .then(|| tokio::time::Instant::now().checked_add(plan.keepalive_interval))
        .flatten()
        .filter(|&start| start < deadline.deadline())
        .map(|start| {
            let mut iv = tokio::time::interval_at(start, plan.keepalive_interval);
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            iv
        });

    while !state.is_done() {
        tokio::select! {
            biased;
            _ = tx.closed() => return,
            _ = &mut deadline => break,
            _ = async {
                match keepalive.as_mut() {
                    Some(iv) => {
                        iv.tick().await;
                    }
                    None => core::future::pending::<()>().await,
                }
            } => {
                if !send_chunk_until_deadline(
                    &tx,
                    &mut deadline,
                    Bytes::from_static(NV_STREAM_KEEPALIVE_COMMENT.as_bytes()),
                )
                .await
                {
                    if tx.is_closed() {
                        return;
                    }
                    break;
                }
            }
            _ = state.wait_for_work() => {
                if state.flush_quiescent().is_err() {
                    break;
                }
                let mut stream_aborted = false;
                let mut should_break = false;
                loop {
                    match state.next_ready_chunk() {
                        Ok(Some(chunk)) => {
                            if !send_chunk_until_deadline(&tx, &mut deadline, chunk.bytes).await {
                                if tx.is_closed() {
                                    stream_aborted = true;
                                } else {
                                    should_break = true;
                                }
                                break;
                            }
                            state.ack_chunk(chunk.snapshot);
                        }
                        Ok(None) => break,
                        Err(_) => {
                            should_break = true;
                            break;
                        }
                    }
                }
                if stream_aborted {
                    return;
                }
                if should_break {
                    break;
                }
            }
        }
    }

    if tx.is_closed() {
        return;
    }

    if let Some(payload) = state.finish_trailer() {
        let wait = deadline
            .deadline()
            .saturating_duration_since(tokio::time::Instant::now())
            .max(FINAL_TRAILER_GRACE);
        let _ = tokio::time::timeout(wait, tx.send(payload)).await;
    }
}

/// Executes one reactive streaming SSR render on its dedicated `LocalSet` worker, holding
/// `_render_slot` until completion, `plan.total_deadline`, or client disconnect.
#[cfg(feature = "hyper")]
pub(crate) async fn execute_reactive_render_streaming<F>(
    page: SsrPageOptions,
    plan: StreamPlan,
    build_surface: F,
    headers_tx: oneshot::Sender<Result<Response<HttpBody>, SsrError>>,
    render_slot: OwnedSemaphorePermit,
) where
    F: FnOnce() -> ReactiveSurface + Send + 'static,
{
    let prepared = PreparedSsr::prepare_reactive(&page, build_surface);
    drive_tokio_prepared_ssr(plan, prepared, headers_tx, render_slot).await;
}

#[cfg(all(test, feature = "hyper", not(target_arch = "wasm32")))]
mod tests {
    use core::time::Duration;
    use std::sync::Arc;

    use http_body_util::BodyExt as _;
    use nativeview_abi::SurfaceId;
    use nativeview_backend_web::WebBackend;
    use nativeview_reactive::{SuspenseContext, spawn, try_use_context};
    use nativeview_view::{LazyChildren, Node, ReactiveSurface, Text};
    use tokio::sync::{Semaphore, oneshot};

    use super::*;

    fn streaming_backend() -> WebBackend {
        let mut backend = WebBackend::new();
        nativeview_web_html_web::register_web_html_systems(backend.table_registry_mut());
        backend
    }

    #[tokio::test(flavor = "current_thread")]
    async fn drive_tokio_prepared_ssr_survives_overflowing_keepalive_interval() {
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let sem = Arc::new(Semaphore::new(1));
                let permit = sem.acquire_owned().await.expect("permit");
                let (tx, rx) = oneshot::channel();
                let page = SsrPageOptions::new("Max Keepalive", streaming_backend);
                let plan = StreamPlan::new()
                    .with_total_deadline(Duration::from_millis(20))
                    .with_keepalive_interval(Duration::MAX);

                tokio::task::spawn_local(async move {
                    let prepared = PreparedSsr::prepare_reactive(&page, || {
                        ReactiveSurface::new(SurfaceId::ROOT, || {
                            Node::new().child(StreamingSuspense::new(
                                "slot",
                                LazyChildren::new(|| {
                                    if let Some(susp) = try_use_context::<SuspenseContext>() {
                                        let guard = susp.suspend();
                                        spawn(async move {
                                            let _keep = guard;
                                            core::future::pending::<()>().await;
                                        });
                                    }
                                    Text("never")
                                }),
                                || Text("fallback"),
                            ))
                        })
                    });
                    drive_tokio_prepared_ssr(plan, prepared, tx, permit).await;
                });

                let resp = rx.await.expect("headers").expect("ok resp");
                let bytes = resp.into_body().collect().await.expect("body").to_bytes();
                let html = String::from_utf8(bytes.to_vec()).expect("utf8");
                assert!(
                    html.contains("<template data-nv-stream-end></template>"),
                    "stream must close cleanly without panicking: {html}"
                );
            })
            .await;
    }
}
