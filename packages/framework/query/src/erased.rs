//! Transport-erased [`ErasedQueryClient`], [`DynTransport`], [`OptimisticDropGuard`], and shared
//! retry-fetch helper used by `nativeview-query-view`.

use nativeview_rpc::{
    BoxFuture, CborCodec, Procedure, Query, RawCall, RawReply, RpcCodec, Transport, TransportError,
};

use crate::sleep::SleepHandle;
use crate::{Clock, OptimisticHandle, QueryClient, QueryClientConfig, QueryHandle, Shared};

/// Object-safe type-erased [`Transport`] wrapper so shared cross-platform UI components never
/// thread `<T: Transport>` generics across Web, Native, and SSR.
#[derive(Clone)]
pub struct DynTransport(Shared<dyn Transport>);

impl DynTransport {
    /// Wraps any concrete [`Transport`] in a reference-counted [`DynTransport`].
    #[inline]
    pub fn new<T: Transport>(transport: T) -> Self {
        Self(Shared::new(transport))
    }
}

impl Transport for DynTransport {
    #[inline]
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        self.0.call_raw(req)
    }
}

/// Concrete transport-erased [`QueryClient`] used inside reactive providers and UI hooks.
pub type ErasedQueryClient = QueryClient<DynTransport, CborCodec>;

/// Pre-spawn RAII guard rolling back an optimistic layer if its provider-scoped task is dropped
/// before first poll (e.g. provider unmount).
pub struct OptimisticDropGuard {
    /// Target client on which the optimistic handle will be rolled back if unconsumed.
    pub client: ErasedQueryClient,
    /// Pending optimistic handle (`None` once taken by the executing action future).
    pub handle: Option<OptimisticHandle>,
}

impl Drop for OptimisticDropGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take()
            && handle.touched_count() > 0
        {
            self.client.rollback_optimistic(&handle);
        }
    }
}

/// Creates an interactive [`ErasedQueryClient`] backed by any native [`Transport`] and
/// [`crate::SystemClock`].
#[cfg(not(target_arch = "wasm32"))]
pub fn erased_query_client<T: Transport>(transport: T) -> ErasedQueryClient {
    QueryClient::new(DynTransport::new(transport))
}

/// Creates a per-request SSR [`ErasedQueryClient`] in [`crate::QueryMode::Ssr`].
#[cfg(not(target_arch = "wasm32"))]
pub fn erased_ssr_query_client<T: Transport>(transport: T) -> ErasedQueryClient {
    QueryClient::ssr(DynTransport::new(transport))
}

/// Creates an [`ErasedQueryClient`] with an explicit [`Clock`] and [`QueryClientConfig`]
/// (required on `wasm32`, e.g. with `nativeview_http_web::BrowserClock`).
pub fn erased_query_client_with_clock<T: Transport>(
    transport: T,
    clock: Shared<dyn Clock>,
    config: QueryClientConfig,
) -> ErasedQueryClient {
    QueryClient::with_clock(
        DynTransport::new(transport),
        CborCodec::default(),
        clock,
        config,
    )
}

impl ErasedQueryClient {
    /// Returns a `'static` future executing a retryable query fetch for `handle` using `sleep`.
    pub fn retry_fetch<P>(
        &self,
        handle: QueryHandle,
        sleep: &SleepHandle,
    ) -> impl core::future::Future<Output = ()> + 'static
    where
        P: Procedure<Effect = Query>,
        CborCodec: RpcCodec<P::Output> + RpcCodec<P::Error>,
    {
        fetch_query_handle_with_retry::<P>(self, handle, sleep)
    }
}

/// Returns a `'static` future executing a retryable query fetch for `handle` using `sleep`.
pub fn fetch_query_handle_with_retry<P>(
    client: &ErasedQueryClient,
    handle: QueryHandle,
    sleep: &SleepHandle,
) -> impl core::future::Future<Output = ()> + 'static
where
    P: Procedure<Effect = Query>,
    CborCodec: RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    let client = client.clone();
    let sleep = sleep.clone();
    async move {
        let _ = client
            .fetch_handle_with_retry::<P, _, _>(handle, |ms| sleep.sleep_ms(ms))
            .await;
    }
}
