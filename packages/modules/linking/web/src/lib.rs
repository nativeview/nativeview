//! Browser `wasm32` leaf provider for `nve-linking` (`NVE_MOD_LINKING_SERVICE_ID`).
//!
//! Enforces `validate_linking_url` plus a strict browser scheme allowlist (`http`, `https`, `mailto`,
//! `tel`) rejecting `javascript:`, `data:`, `file:`, and other dangerous schemes before calling
//! `window.open(url, '_blank', 'noopener,noreferrer')`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::{Arc, Mutex};

use nve_abi::SurfaceToken;
use nve_host_services::ServiceError;
pub use nve_linking::DirectLinkingClient;
use nve_linking::{validate_linking_url, LinkingBackend, PendingUrlQueue, BROADCAST_SURFACE};

/// Allowed external URL schemes in a browser context (case-insensitive ASCII).
pub const ALLOWED_WEB_SCHEMES: &[&str] = &["http", "https", "mailto", "tel"];

/// Returns `true` if `url` starts with an explicitly allowlisted browser URL scheme
/// (`http`, `https`, `mailto`, `tel`) with zero heap allocation.
#[inline]
pub fn is_allowed_web_url_scheme(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    ALLOWED_WEB_SCHEMES
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
}

/// Validates `url` structurally via [`validate_linking_url`] and enforces [`ALLOWED_WEB_SCHEMES`],
/// rejecting `javascript:`, `data:`, `file:`, and all non-allowlisted schemes. Returns the
/// trimmed URL.
#[inline]
pub fn validate_web_url(url: &str) -> Result<&str, ServiceError> {
    let url = validate_linking_url(url)?;
    if !is_allowed_web_url_scheme(url) {
        return Err(ServiceError::InvalidArg(
            "URL scheme not in browser allowlist (http, https, mailto, tel)".into(),
        ));
    }
    Ok(url)
}

/// Browser [`LinkingBackend`] for Direct-FFI and `ServiceSlots`.
///
/// The page's launch URL (`window.location.href`) is queued once at construction on the shared
/// contract [`PendingUrlQueue`] (broadcast: browser pages are single-surface), so the app drains
/// it via `take_pending_url()` exactly like any native host's launch deep link.
#[derive(Debug, Default, Clone)]
pub struct WebLinking {
    pending: Arc<Mutex<PendingUrlQueue>>,
}

impl WebLinking {
    pub fn new() -> Self {
        let linking = Self::default();
        #[cfg(target_arch = "wasm32")]
        if let Some(href) = wasm_impl::page_url() {
            let _ = linking.lock().enqueue(BROADCAST_SURFACE, &href);
        }
        linking
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, PendingUrlQueue> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queues an incoming deep link (e.g. from a `popstate` / service-worker hand-off).
    pub fn enqueue_url(&self, url: &str) -> Result<(), ServiceError> {
        self.lock().enqueue(BROADCAST_SURFACE, url)
    }

    /// Queues an incoming deep link targeted at `surface` (`SurfaceToken::NULL` = broadcast).
    pub fn enqueue_url_for_surface(
        &self,
        surface: SurfaceToken,
        url: &str,
    ) -> Result<(), ServiceError> {
        self.lock()
            .enqueue(surface.canonicalize().surface_id.raw(), url)
    }
}

impl LinkingBackend for WebLinking {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        let url = validate_web_url(url)?;
        #[cfg(target_arch = "wasm32")]
        {
            if wasm_impl::open_url(url) {
                Ok(())
            } else {
                Err(ServiceError::Unsupported)
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = url;
            Err(ServiceError::Unsupported)
        }
    }

    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
        Ok(is_allowed_web_url_scheme(validate_linking_url(url)?))
    }

    fn take_pending_url(&self) -> Result<Option<String>, ServiceError> {
        Ok(self.lock().take(BROADCAST_SURFACE))
    }

    fn take_pending_url_for_surface(
        &self,
        surface: SurfaceToken,
    ) -> Result<Option<String>, ServiceError> {
        Ok(self.lock().take(surface.canonicalize().surface_id.raw()))
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        self.lock()
            .discard_surface(surface.canonicalize().surface_id.raw());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_linking_instances_own_isolated_queues_shared_by_clones() {
        let a = WebLinking::new();
        let a_clone = a.clone();
        let b = WebLinking::new();
        assert_eq!(a.take_pending_url().unwrap(), None, "no page URL outside wasm32");
        a.enqueue_url(" nve://doc/1 ").unwrap();
        assert!(a.enqueue_url("not a url").is_err());
        assert_eq!(b.take_pending_url().unwrap(), None, "separate instances stay isolated");
        assert_eq!(a_clone.take_pending_url().unwrap().as_deref(), Some("nve://doc/1"));
        assert_eq!(a.take_pending_url().unwrap(), None);
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_impl {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = "
export function nve_web_open_url(url) {
  try {
    if (typeof window === 'undefined' || typeof window.open !== 'function') return false;
    window.open(url, '_blank', 'noopener,noreferrer');
    return true;
  } catch (_) {
    return false;
  }
}

export function nve_web_page_url() {
  try {
    if (typeof window !== 'undefined' && window.location && typeof window.location.href === 'string') {
      return window.location.href;
    }
  } catch (_) {}
  return '';
}
")]
    extern "C" {
        fn nve_web_open_url(url: &str) -> bool;
        fn nve_web_page_url() -> String;
    }

    pub(super) fn open_url(url: &str) -> bool {
        nve_web_open_url(url)
    }

    pub(super) fn page_url() -> Option<String> {
        let href = nve_web_page_url();
        (!href.is_empty()).then_some(href)
    }
}
