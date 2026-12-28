//! Snapshot/option conversion and native `nativeview-http` RPC bridge helpers for
//! [`super::DirectQueryEngine`].

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_rpc::{
    classify_http_reply, BoxFuture, RawCall, RawReply, ReplyKind, Transport, TransportError,
};

#[cfg(not(target_arch = "wasm32"))]
use nativeview_http::{
    client::{HttpClient, HttpClientConfig},
    direct::DirectHttpEngine,
    rpc_transport::HttpRpcConfig,
    spec::{HttpHeader, HttpRequest},
    ssrf::SsrfPolicy,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_rpc::DEFAULT_RPC_PREFIX;

use crate::slab::RawErrorWire;
#[cfg(not(target_arch = "wasm32"))]
use crate::spec::QueryClientConfig as SpecClientConfig;
use crate::spec::{
    QueryEntryState, QueryErrorKind, QueryOptions as SpecQueryOptions,
    QuerySnapshot as SpecQuerySnapshot,
};
use crate::types::QueryOptions as CoreQueryOptions;

use super::raw_api::RawSlotSnapshot;

/// Placeholder sans-I/O transport for [`crate::QueryClient`] (actual network I/O runs through the
/// built-in `nativeview-http` `DirectHttpEngine` off-thread worker pool on native targets).
pub(super) struct DummyTransport;

impl Transport for DummyTransport {
    fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async { Err(TransportError::new("use DirectQueryEngine async fetch")) })
    }
}

pub(super) fn to_spec_snapshot(raw: RawSlotSnapshot) -> SpecQuerySnapshot {
    let state = if raw.is_fetching {
        QueryEntryState::Fetching
    } else if raw.has_data {
        if raw.is_stale {
            QueryEntryState::Stale
        } else {
            QueryEntryState::Fresh
        }
    } else if raw.has_error {
        QueryEntryState::Error
    } else {
        QueryEntryState::Pending
    };

    let (error_kind, error_bytes) = match raw.error {
        Some(RawErrorWire::Domain { body, .. }) => (Some(QueryErrorKind::Domain), Some(body.to_vec())),
        Some(RawErrorWire::Protocol { message, .. }) => {
            let kind = if message == "cancelled" {
                QueryErrorKind::Cancelled
            } else {
                QueryErrorKind::Transport
            };
            (Some(kind), Some(message.into_bytes()))
        }
        None => (None, None),
    };

    SpecQuerySnapshot {
        state,
        data_bytes: raw.data_bytes.map(|b| b.to_vec()),
        error_kind,
        error_bytes,
        updated_at_ms: raw.updated_at_ms,
        is_fetching: raw.is_fetching,
    }
}

pub(super) fn map_options(opts: &SpecQueryOptions, defaults: CoreQueryOptions) -> CoreQueryOptions {
    CoreQueryOptions {
        stale_time_ms: opts
            .stale_time_ms
            .map(|v| u32::try_from(v).unwrap_or(u32::MAX))
            .unwrap_or(defaults.stale_time_ms),
        gc_time_ms: opts
            .gc_time_ms
            .map(|v| u32::try_from(v).unwrap_or(u32::MAX))
            .unwrap_or(defaults.gc_time_ms),
        max_retries: opts.retry_count,
        retry_base_delay_ms: defaults.retry_base_delay_ms,
        refetch_on_focus: opts.refetch_on_focus,
        refetch_on_reconnect: opts.refetch_on_reconnect,
        keep_previous_data: defaults.keep_previous_data,
        enabled: opts.enabled.unwrap_or(true),
        poll_interval_ms: defaults.poll_interval_ms,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn build_http_engine_and_rpc_cfg(
    config: &SpecClientConfig,
) -> Result<(Arc<DirectHttpEngine>, HttpRpcConfig), NvModStatus> {
    let mut http_cfg = HttpClientConfig::default();
    if config.allow_loopback {
        http_cfg.ssrf_policy = SsrfPolicy::AllowLoopback;
    }
    let engine = Arc::new(DirectHttpEngine::with_client(HttpClient::with_config(http_cfg)));
    let mut rcfg = HttpRpcConfig::new(config.base_url.clone());
    if !config.rpc_prefix.is_empty() {
        rcfg = rcfg.with_prefix(config.rpc_prefix.clone());
    } else {
        rcfg = rcfg.with_prefix(DEFAULT_RPC_PREFIX);
    }
    if config.timeout_ms > 0 {
        rcfg = rcfg.with_timeout_ms(config.timeout_ms);
    }
    if let Some(tok) = config.bearer_token.as_deref()
        && !tok.is_empty()
    {
        rcfg = rcfg.with_bearer_token(tok).map_err(|_| NvModStatus::InvalidArg)?;
    }
    Ok((engine, rcfg))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn build_http_rpc_request(
    cfg: &HttpRpcConfig,
    proc_name: &str,
    body: &[u8],
) -> HttpRequest {
    let url = cfg.build_url(proc_name);
    let mut headers = Vec::with_capacity(3 + cfg.extra_headers.len());
    headers.push(HttpHeader {
        name: "Content-Type".to_owned(),
        value: "application/cbor".to_owned(),
    });
    headers.push(HttpHeader {
        name: "Accept".to_owned(),
        value: "application/cbor".to_owned(),
    });
    if let Some(auth) = &cfg.auth_header {
        headers.push(HttpHeader {
            name: "Authorization".to_owned(),
            value: auth.clone(),
        });
    }
    headers.extend(cfg.extra_headers.iter().cloned());
    let mut req = HttpRequest::post(url, body.to_vec());
    req.headers = headers;
    req.timeout_ms = cfg.timeout_ms.0;
    req.max_response_bytes = cfg.max_response_bytes;
    req.follow_redirects = false;
    req
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn classify_direct_http_response(resp: nativeview_http::spec::HttpResponse) -> RawReply {
    let err_kind = resp
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("nv-error-kind"))
        .map(|h| h.value.as_bytes());
    let inv_headers: Vec<&[u8]> = resp
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("nv-invalidate"))
        .map(|h| h.value.as_bytes())
        .collect();
    classify_http_reply(resp.status, err_kind, inv_headers, bytes::Bytes::from(resp.body))
}

#[cfg(target_arch = "wasm32")]
pub(super) fn classify_wasm_http_response(resp: super::wasm_fetch::WasmHttpResponse) -> RawReply {
    let err_kind = resp
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("nv-error-kind"))
        .map(|(_, v)| v.as_bytes());
    let inv_headers: Vec<&[u8]> = resp
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("nv-invalidate"))
        .map(|(_, v)| v.as_bytes())
        .collect();
    classify_http_reply(resp.status, err_kind, inv_headers, bytes::Bytes::from(resp.body))
}

pub(super) fn map_action_reply_status(kind: ReplyKind, http_status: u16) -> Result<(), NvModStatus> {
    match kind {
        ReplyKind::Ok => Ok(()),
        ReplyKind::Domain | ReplyKind::FormValidation | ReplyKind::Protocol => match http_status {
            401 | 403 => Err(NvModStatus::PermissionDenied),
            404 => Err(NvModStatus::NotFound),
            400 | 422 => Err(NvModStatus::InvalidArg),
            _ => Err(NvModStatus::IoError),
        },
    }
}
