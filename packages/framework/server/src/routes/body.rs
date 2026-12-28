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

/// Safe WHATWG Server-Sent Event frame builder for [`ResponseBody::sse`].
///
/// Splits multi-line `data` across `\r\n`, `\n`, and `\r` into distinct `data:` lines and strips
/// CR, LF, and NUL bytes from `event`, `id`, and comment fields so untrusted values can never
/// forge frame boundaries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    event: Option<String>,
    id: Option<String>,
    retry_ms: Option<u64>,
    data: Option<String>,
    comment: Option<String>,
}

fn push_sanitized_field(prefix: &str, raw: &str, out: &mut String) {
    out.push_str(prefix);
    for ch in raw.chars() {
        if !matches!(ch, '\r' | '\n' | '\0') {
            out.push(ch);
        }
    }
    out.push('\n');
}

impl SseEvent {
    /// Creates an SSE event carrying `data` (multi-line text is framed automatically).
    pub fn data(data: impl Into<String>) -> Self {
        Self {
            data: Some(data.into()),
            ..Self::default()
        }
    }

    /// Creates a keepalive/diagnostic SSE comment frame (`: <text>\n\n`).
    pub fn comment(text: impl Into<String>) -> Self {
        Self {
            comment: Some(text.into()),
            ..Self::default()
        }
    }

    /// Sets the `event:` type name (CR/LF/NUL stripped).
    pub fn event(mut self, name: impl Into<String>) -> Self {
        self.event = Some(name.into());
        self
    }

    /// Sets the `id:` last-event-id token (CR/LF/NUL stripped).
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the client reconnection `retry:` delay in milliseconds.
    pub const fn retry_ms(mut self, ms: u64) -> Self {
        self.retry_ms = Some(ms);
        self
    }

    /// Serializes this event into a complete, blank-line-terminated SSE frame.
    pub fn to_bytes(&self) -> Bytes {
        use core::fmt::Write as _;
        let cap = self.event.as_ref().map_or(0, |s| s.len() + 8)
            + self.id.as_ref().map_or(0, |s| s.len() + 5)
            + self.data.as_ref().map_or(0, |s| s.len() + 16)
            + self.comment.as_ref().map_or(0, |s| s.len() + 4)
            + 24;
        let mut out = String::with_capacity(cap);
        if let Some(comment) = &self.comment {
            push_sanitized_field(": ", comment, &mut out);
        }
        if let Some(event) = &self.event {
            push_sanitized_field("event: ", event, &mut out);
        }
        if let Some(id) = &self.id {
            push_sanitized_field("id: ", id, &mut out);
        }
        if let Some(ms) = self.retry_ms {
            let _ = writeln!(out, "retry: {ms}");
        }
        if let Some(data) = &self.data {
            let bytes = data.as_bytes();
            let mut start = 0usize;
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] == b'\r' || bytes[i] == b'\n' {
                    out.push_str("data: ");
                    out.push_str(&data[start..i]);
                    out.push('\n');
                    if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                        i += 2;
                    } else {
                        i += 1;
                    }
                    start = i;
                } else {
                    i += 1;
                }
            }
            out.push_str("data: ");
            out.push_str(&data[start..]);
            out.push('\n');
        }
        out.push('\n');
        Bytes::from(out)
    }
}

impl From<SseEvent> for Bytes {
    #[inline]
    fn from(event: SseEvent) -> Self {
        event.to_bytes()
    }
}
