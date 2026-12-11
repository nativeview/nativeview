#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "http")]
pub mod ffi {
    /// HTTP request method supported by the Direct-FFI `Http` module.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum HttpMethod {
        /// HTTP `GET`.
        Get = 0,
        /// HTTP `POST`.
        Post = 1,
        /// HTTP `PUT`.
        Put = 2,
        /// HTTP `PATCH`.
        Patch = 3,
        /// HTTP `DELETE`.
        Delete = 4,
        /// HTTP `HEAD`.
        Head = 5,
    }

    /// Single HTTP header name/value pair.
    #[nv_hybrid_struct]
    pub struct HttpHeader {
        /// Header field name (ASCII token without control characters).
        pub name: String,
        /// Header field value (without CR/LF/NUL).
        pub value: String,
    }

    /// Outbound HTTP request descriptor passed to `HttpSpec::send`.
    #[nv_hybrid_struct]
    pub struct HttpRequest {
        /// HTTP method.
        pub method: HttpMethod,
        /// Target URL (`https://...` or `http://...`).
        pub url: String,
        /// Request headers.
        pub headers: Vec<HttpHeader>,
        /// Optional request payload bytes.
        pub body: Vec<u8>,
        /// Per-request total timeout in milliseconds (`0` uses `DEFAULT_TIMEOUT_MS`).
        pub timeout_ms: u32,
        /// Maximum response body size in bytes (`0` uses `MAX_RESPONSE_BYTES`; clamped to `MAX_RESPONSE_BYTES`).
        pub max_response_bytes: u32,
        /// Whether HTTP 3xx redirects are followed (up to `MAX_REDIRECTS` hops with per-hop validation).
        pub follow_redirects: bool,
    }

    /// HTTP response returned by `HttpSpec::send`.
    #[nv_hybrid_struct]
    pub struct HttpResponse {
        /// HTTP status code (e.g. `200`, `404`).
        pub status: u16,
        /// Response headers.
        pub headers: Vec<HttpHeader>,
        /// Decoded response payload bytes (bounded by `max_response_bytes`).
        pub body: Vec<u8>,
        /// Final resolved URL after any followed redirects.
        pub final_url: String,
    }

    /// Outbound HTTP client service (`impl = "rust"`, Direct-FFI `interface_id = 0x0023`).
    #[nv_hybrid_module(
        name = "Http",
        binding = "direct",
        impl = "rust",
        interface_id = 0x0023
    )]
    pub trait HttpSpec {
        /// Sends an HTTP request asynchronously off the UI thread with SSRF protection,
        /// per-hop redirect validation, bounded streaming reads/decompression, and cancellation.
        async fn send(&self, req: HttpRequest) -> Result<HttpResponse, NvModStatus>;
    }
}

pub use ffi::*;

