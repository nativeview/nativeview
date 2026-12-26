//! Native streaming Server-Sent Events adapters built over [`crate::sse`].

mod options;
mod stream;

pub use crate::sse::{
    DEFAULT_MAX_SSE_EVENT_BYTES, MAX_SSE_RETRY_DELAY_MS, SseConnectionState, SseEvent, SseParser,
    SseReconnectConfig, SseStreamError, is_event_stream_content_type, is_retryable_sse_status,
};
pub use options::{SseCloseHandle, SseStreamOptions};
pub use stream::{ReconnectingSseStream, SseStream};
