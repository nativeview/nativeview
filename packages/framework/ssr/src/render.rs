//! Core pre-headers shell pass, adaptive Light-DOM fast path, and cancellation-safe out-of-order
//! Declarative Shadow DOM streaming loop executed on a `LocalSet` worker.

use core::pin::Pin;

use bytes::Bytes;
use http::{Response, StatusCode};
use nativeview_http_hyper::HttpBody;
use tokio::sync::mpsc;

use crate::SsrError;

pub(crate) fn build_http_response(
    status: StatusCode,
    headers: &[(&str, &str)],
    link_header: Option<&str>,
    body: HttpBody,
) -> Result<Response<HttpBody>, SsrError> {
    let mut builder = Response::builder().status(status);
    for &(name, value) in headers {
        builder = builder.header(name, value);
    }
    if let Some(link) = link_header.map(str::trim).filter(|s| !s.is_empty()) {
        builder = builder.header("Link", link);
    }
    builder
        .body(body)
        .map_err(|err| SsrError::Http(err.to_string()))
}

pub(crate) async fn send_chunk_until_deadline(
    tx: &mpsc::Sender<Bytes>,
    deadline: &mut Pin<&mut tokio::time::Sleep>,
    chunk: Bytes,
) -> bool {
    tokio::select! {
        biased;
        res = tx.send(chunk) => res.is_ok(),
        _ = &mut *deadline => false,
    }
}

