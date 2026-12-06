//! Core pre-headers shell pass, adaptive Light-DOM fast path, and cancellation-safe out-of-order
//! Declarative Shadow DOM streaming loop executed on a `LocalSet` worker.

use core::pin::Pin;
use core::time::Duration;

use bytes::Bytes;
use http::{Response, StatusCode};
use nativeview_http_hyper::HttpBody;
use tokio::sync::mpsc;

use crate::SsrError;

pub(crate) const FINAL_TRAILER_GRACE: Duration = Duration::from_millis(50);
pub(crate) const MAX_SSR_SYNC_FOLLOWUP_PASSES: usize = 16;

pub(crate) fn build_http_response(
    status: StatusCode,
    headers: &[(&str, &str)],
    body: HttpBody,
) -> Result<Response<HttpBody>, SsrError> {
    let mut builder = Response::builder().status(status);
    for &(name, value) in headers {
        builder = builder.header(name, value);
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

