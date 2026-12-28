//! Shared API for application messages, independent of the NativeView wire protocol.
#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "websocket")]
pub mod ffi {
    /// Bounded exponential retry with jitter.
    #[nv_hybrid_struct]
    pub struct SocketRetry {
        /// Initial delay ceiling.
        pub initial_ms: u32,
        /// Maximum delay ceiling.
        pub limit_ms: u32,
        /// Maximum additional connections.
        pub attempts: u32,
    }

    /// Handshake settings. Browsers supply their own origin and authentication.
    #[nv_hybrid_struct]
    pub struct SocketOptions {
        /// Absolute ws or wss endpoint.
        pub url: String,
        /// Complete Authorization header value.
        pub authorization: Option<String>,
        /// Origin header value.
        pub origin: Option<String>,
        /// Allow a trusted local development server. Defaults to false.
        pub allow_loopback: bool,
        /// Abnormal closures only.
        pub retry: Option<SocketRetry>,
    }

    /// Owned outgoing payload transferred into the asynchronous writer.
    #[nv_hybrid_struct]
    pub struct SocketBinary {
        /// One whole binary message.
        pub data: Vec<u8>,
    }

    /// Application WebSocket connection service.
    #[nv_hybrid_module(name = "WebSocket", binding = "direct", impl = "rust")]
    pub trait WebSocketSpec {
        /// Starts connecting and returns an opaque identifier.
        fn connect(&self, options: SocketOptions) -> Result<u64, NvModStatus>;
        /// Send one complete text message.
        fn send_text(&self, socket: u64, text: String) -> Result<(), NvModStatus>;
        /// Send one complete binary message.
        fn send_binary(&self, socket: u64, message: SocketBinary) -> Result<(), NvModStatus>;
        /// Stop reconnecting and close.
        fn close(&self, socket: u64, code: u16, reason: String) -> Result<(), NvModStatus>;
        /// A connection is ready for messages.
        #[event]
        fn opened(&self, socket: u64);
        /// A complete text message.
        #[event]
        fn text(&self, socket: u64, text: String);
        /// A complete binary message.
        #[event]
        fn binary(&self, socket: u64, data: Vec<u8>);
        /// A retry has been scheduled.
        #[event]
        fn reconnecting(&self, socket: u64, attempt: u32, delay_ms: u32);
        /// Final close, with 1006 for an abnormal disconnect.
        #[event]
        fn closed(&self, socket: u64, code: u16, reason: String);
    }
}
pub use ffi::*;
