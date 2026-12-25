//! Shared secret redaction, environment lookup, and streaming HTTP transport (`curl` + mock).

mod curl;
pub mod http;
pub mod secret;

pub use http::{
    build_curl_invocation, parse_curl_header_dump, send_with_retry, CurlHttpTransport, HttpBody,
    HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport, MockHttpTransport,
    RecordedRequest, RetryPolicy,
};
pub use secret::{EnvLookup, MapEnv, OsEnv, SecretValue};
