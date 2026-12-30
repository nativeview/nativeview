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
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/http/apple/Sources/NativeViewHttpDirect/",
        },
        PolicyConsumer {
            lang: PolicyLang::Kotlin,
            path: "packages/modules/http/android/src/main/kotlin/io/github/nativeview/http/",
        },
    ];
    /// Maximum HTTP 3xx redirect hops followed per request (`5`).
    pub const MAX_REDIRECTS: u32 = 5;
    /// Hard maximum response body size in bytes (`16 MiB`), enforced on both raw wire bytes and
    /// decompressed streams.
    pub const MAX_RESPONSE_BYTES: u32 = 16 * 1024 * 1024;
    /// Default per-request total timeout in milliseconds (`15_000`).
    pub const DEFAULT_TIMEOUT_MS: u32 = 15_000;
    /// Longest time a file transfer may go without moving a byte before it fails (`60_000`).
    pub const TRANSFER_IDLE_TIMEOUT_MS: u32 = 60_000;
    /// Maximum UTF-8 URL length in bytes (`4_096`).
    pub const MAX_URL_BYTES: u32 = 4_096;
    /// Minimum wall-clock interval in milliseconds between `transfer_progress` events (`100`).
    pub const PROGRESS_MIN_INTERVAL_MS: u32 = 100;
    /// Minimum byte delta between `transfer_progress` events when interval has not elapsed (`64 KiB`).
    pub const PROGRESS_MIN_BYTES_DELTA: u32 = 64 * 1024;
    /// Default initial streaming response read credit window in bytes (`256 KiB`).
    pub const DEFAULT_STREAM_READ_CREDITS: u32 = 256 * 1024;
    /// Maximum payload size in bytes accepted by `send_beacon` (`64 KiB`, matching browser `keepalive`).
    pub const MAX_BEACON_BYTES: u32 = 64 * 1024;
    /// Lowercase names of the request headers that belong to the origin they were set for:
    /// credentials, ranges and validators. A redirect to another origin drops them.
    pub const ORIGIN_BOUND_HEADERS: [&str; 9] = [
        "authorization",
        "cookie",
        "proxy-authorization",
        "range",
        "if-range",
        "if-none-match",
        "if-modified-since",
        "if-match",
        "if-unmodified-since",
    ];
    /// Lowercase names of the request headers that describe the body. A redirect that turns the
    /// request into one without a body drops them.
    pub const BODY_BOUND_HEADERS: [&str; 5] = [
        "content-type",
        "content-length",
        "content-encoding",
        "content-language",
        "content-location",
    ];
}

/// Whether `names` lists the header `name`, whose case does not matter.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn lists_header(names: &[&str], name: &str) -> bool {
    names.iter().any(|listed| name.eq_ignore_ascii_case(listed))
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

#[cfg(any(not(target_arch = "wasm32"), feature = "rpc"))]
pub(crate) const fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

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

    #[test]
    fn redirect_header_lists_name_every_header_in_lowercase() {
        for name in [
            "authorization",
            "cookie",
            "proxy-authorization",
            "range",
            "if-range",
            "if-none-match",
            "if-modified-since",
            "if-match",
            "if-unmodified-since",
        ] {
            assert!(ORIGIN_BOUND_HEADERS.contains(&name), "{name}");
            assert!(!BODY_BOUND_HEADERS.contains(&name), "{name}");
        }
        for name in [
            "content-type",
            "content-length",
            "content-encoding",
            "content-language",
            "content-location",
        ] {
            assert!(BODY_BOUND_HEADERS.contains(&name), "{name}");
        }
        for name in ORIGIN_BOUND_HEADERS.iter().chain(&BODY_BOUND_HEADERS) {
            assert!(!name.bytes().any(|b| b.is_ascii_uppercase()), "{name}");
        }
    }
}
