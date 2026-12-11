//! Single-source HTTP client limits (`HTTP_POLICY`) shared between the Rust client and
//! browser `fetch()` leaf (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Cross-platform HTTP request and response bounds (`nativeview_http::policy`).
    pub policy HTTP_POLICY = "http" in PolicyHome::Module("http"), consumers [
        PolicyConsumer {
            lang: PolicyLang::JavaScript,
            path: "packages/modules/http/web/js/",
        },
    ];
    /// Maximum HTTP 3xx redirect hops followed per request (`5`).
    pub const MAX_REDIRECTS: u32 = 5;
    /// Hard maximum response body size in bytes (`16 MiB`), enforced on both raw wire bytes and
    /// decompressed streams.
    pub const MAX_RESPONSE_BYTES: u32 = 16 * 1024 * 1024;
    /// Default per-request total timeout in milliseconds (`15_000`).
    pub const DEFAULT_TIMEOUT_MS: u32 = 15_000;
    /// Maximum UTF-8 URL length in bytes (`4_096`).
    pub const MAX_URL_BYTES: u32 = 4_096;
}

/// Default TCP connect timeout in milliseconds (`10_000`).
pub const DEFAULT_CONNECT_TIMEOUT_MS: u32 = 10_000;
/// Maximum response header lines parsed from one HTTP/1.1 response (`128`).
pub const MAX_RESPONSE_HEADERS: usize = 128;
/// Maximum byte length of a single HTTP/1.1 status or header line (`16 KiB`).
pub const MAX_HEADER_LINE_BYTES: usize = 16 * 1024;
/// Default worker thread count for [`crate::DirectHttpEngine`].
pub const DEFAULT_WORKER_THREADS: usize = 4;
/// Default queued/in-flight request ceiling for [`crate::DirectHttpEngine`].
pub const DEFAULT_MAX_INFLIGHT: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_policy_metadata_and_bounds() {
        assert_eq!(HTTP_POLICY.family, "http");
        assert_eq!(HTTP_POLICY.home, PolicyHome::Module("http"));
        assert_eq!(MAX_REDIRECTS, 5);
        assert_eq!(MAX_RESPONSE_BYTES, 16 * 1024 * 1024);
        assert_eq!(DEFAULT_TIMEOUT_MS, 15_000);
        assert_eq!(MAX_URL_BYTES, 4_096);
    }
}
