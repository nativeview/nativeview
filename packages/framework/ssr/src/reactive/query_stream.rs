//! Tokio `LocalSet` entrypoint for reactive + `<QuerySuspense>` streaming SSR, delegating to the
//! single-source [`PreparedSsr`] state machine and [`drive_tokio_prepared_ssr`].

use http::Response;
use nativeview_http_hyper::HttpBody;
use nativeview_query_view::ErasedQueryClient;
use nativeview_view::ReactiveSurface;
use tokio::sync::{oneshot, OwnedSemaphorePermit};

use crate::options::{SsrPageOptions, StreamPlan};
use crate::reactive::drive_tokio_prepared_ssr;
use crate::reactive::stream_core::PreparedSsr;
use crate::SsrError;

/// Executes one reactive + query streaming SSR render on its dedicated `LocalSet` worker, holding
/// `render_slot` until completion, `plan.total_deadline`, or client disconnect.
pub(crate) async fn execute_reactive_query_render_streaming<F>(
    page: SsrPageOptions,
    plan: StreamPlan,
    client: ErasedQueryClient,
    build_surface: F,
    headers_tx: oneshot::Sender<Result<Response<HttpBody>, SsrError>>,
    render_slot: OwnedSemaphorePermit,
) where
    F: FnOnce(ErasedQueryClient) -> ReactiveSurface + Send + 'static,
{
    let prepared = PreparedSsr::prepare_reactive_query(&page, client, build_surface);
    drive_tokio_prepared_ssr(plan, prepared, headers_tx, render_slot).await;
}
