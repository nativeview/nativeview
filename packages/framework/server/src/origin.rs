//! Shared request-scoped origin authorization.
use crate::csrf::canonicalize_origin;
use http::request::Parts;
use nativeview_rpc::BoxFuture;
use std::sync::Arc;

/// Receives the normalized origin and the actual request head, including trusted extensions.
/// Resolve the tenant from trusted routing information before accepting an origin.
pub type OriginPredicate = dyn for<'a> Fn(&'a str, &'a Parts) -> BoxFuture<'a, bool> + Send + Sync;

#[derive(Clone)]
pub(crate) struct Predicate(pub Arc<OriginPredicate>);

impl std::fmt::Debug for Predicate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OriginPredicate")
    }
}

impl Predicate {
    pub async fn admit(&self, raw: &str, parts: &Parts) -> Option<String> {
        // Opaque origins and WebView schemes are ineligible for CORS. They do
        // not make an otherwise well-formed bearer request invalid.
        let origin = canonicalize_origin(raw).ok()?;
        (self.0)(&origin, parts).await.then_some(origin)
    }
}

pub(crate) fn dns_name(name: &str) -> bool {
    name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
