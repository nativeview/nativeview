//! RFC 9111 HTTP response cache (in-memory + optional CBOR disk persistence) and RFC 6265 cookie jar.

pub mod cookies;
pub mod http_date;
pub mod store;

pub use cookies::CookieJar;
pub use http_date::parse_http_date_ms;
pub use store::{CacheLookup, HttpCacheStore};
