//! Shared host-service binary framing limits (backed by `nativeview-codec`).

/// Upper bound on element count in a single decoded sequence to prevent OOM DoS on corrupt buffers.
pub const MAX_SEQ_ITEMS: usize = nativeview_codec::DEFAULT_MAX_ITEMS;

/// Upper bound on a single length-prefixed byte slice or UTF-8 string (`16 MiB`).
pub const MAX_PAYLOAD_BYTES: usize = nativeview_codec::DEFAULT_MAX_BYTES;
