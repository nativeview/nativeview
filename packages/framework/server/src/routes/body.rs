use bytes::Bytes;
use http::Response;
use nativeview_rpc::MaybeSend;
use std::task::{Context, Poll};

#[cfg(not(target_arch = "wasm32"))]
type Producer = dyn FnMut(&mut Context<'_>) -> Poll<Option<Bytes>> + Send;
#[cfg(target_arch = "wasm32")]
type Producer = dyn FnMut(&mut Context<'_>) -> Poll<Option<Bytes>>;

/// Pull-driven response. Dropping it cancels the producer, including when a peer disconnects.
pub enum ResponseBody {
    /// An exact-size body. No boxing or copying.
    Full(Bytes),
    /// Poll one framed chunk when the adapter has capacity.
    Stream(Box<Producer>),
}

impl std::fmt::Debug for ResponseBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Full(b) => f.debug_tuple("Full").field(&b.len()).finish(),
            Self::Stream(_) => f.write_str("Stream"),
        }
    }
}
impl Default for ResponseBody {
    fn default() -> Self {
        Self::Full(Bytes::new())
    }
}
impl From<Bytes> for ResponseBody {
    fn from(b: Bytes) -> Self {
        Self::Full(b)
    }
}

impl ResponseBody {
    /// Stream arbitrary payloads, with no background task or implicit queue.
    pub fn stream(
        poll: impl FnMut(&mut Context<'_>) -> Poll<Option<Bytes>> + MaybeSend + 'static,
    ) -> Self {
        Self::Stream(Box::new(poll))
    }
    /// Stream pre-framed server-sent events (terminate each event with a blank line).
    pub fn sse(
        poll: impl FnMut(&mut Context<'_>) -> Poll<Option<Bytes>> + MaybeSend + 'static,
    ) -> Response<Self> {
        Self::stream(poll).response("text/event-stream")
    }
    /// Stream newline-delimited JSON, with a newline after each record.
    pub fn ndjson(
        poll: impl FnMut(&mut Context<'_>) -> Poll<Option<Bytes>> + MaybeSend + 'static,
    ) -> Response<Self> {
        Self::stream(poll).response("application/x-ndjson")
    }
    fn response(self, content_type: &'static str) -> Response<Self> {
        let mut resp = Response::new(self);
        let headers = resp.headers_mut();
        headers.insert(
            http::header::CONTENT_TYPE,
            http::HeaderValue::from_static(content_type),
        );
        headers.insert(
            http::header::CACHE_CONTROL,
            http::HeaderValue::from_static("no-store, no-transform"),
        );
        headers.insert(
            http::header::HeaderName::from_static("x-accel-buffering"),
            http::HeaderValue::from_static("no"),
        );
        resp
    }
    /// Poll the next chunk. EOF releases and permanently retires the producer.
    pub fn poll_chunk(&mut self, cx: &mut Context<'_>) -> Poll<Option<Bytes>> {
        match self {
            Self::Full(b) => Poll::Ready((!b.is_empty()).then(|| std::mem::take(b))),
            Self::Stream(poll) => match poll(cx) {
                Poll::Ready(None) => {
                    *self = Self::default();
                    Poll::Ready(None)
                }
                Poll::Ready(Some(b)) if b.is_empty() => {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
                other => other,
            },
        }
    }
    /// Await one chunk, preserving backpressure.
    pub async fn next_chunk(&mut self) -> Option<Bytes> {
        std::future::poll_fn(|cx| self.poll_chunk(cx)).await
    }
}
