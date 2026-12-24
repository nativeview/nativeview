//! RFC 9111 HTTP cache, RFC 9110 HTTP-date parser, and RFC 6265 cookie jar.

pub mod cookies;
pub mod date;
mod disk;
mod freshness;
pub mod store;

pub use cookies::CookieJar;
pub use date::parse_http_date_ms;
pub use store::{CacheLookup, HttpCacheStore};
