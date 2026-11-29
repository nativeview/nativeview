//! Browser `wasm32` leaf provider for `nve-linking` (`NVE_MOD_LINKING_SERVICE_ID`).
//!
//! Enforces `validate_url` plus a strict browser scheme allowlist (`http`, `https`, `mailto`,
//! `tel`) rejecting `javascript:`, `data:`, `file:`, and other dangerous schemes before calling
//! `window.open(url, '_blank', 'noopener,noreferrer')`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nve_host_services::{validate_url, ServiceError};
pub use nve_linking::DirectLinkingClient;
use nve_linking::LinkingBackend;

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

/// Validates `url` structurally via [`validate_url`] and enforces [`ALLOWED_WEB_SCHEMES`],
/// rejecting `javascript:`, `data:`, `file:`, and all non-allowlisted schemes.
#[inline]
pub fn validate_web_url(url: &str) -> Result<(), ServiceError> {
    validate_url(url)?;
    if !is_allowed_web_url_scheme(url) {
        return Err(ServiceError::InvalidArg(
            "URL scheme not in browser allowlist (http, https, mailto, tel)".into(),
        ));
    }
    Ok(())
}

/// Browser [`LinkingBackend`] for Direct-FFI and `ServiceSlots`.
///
/// Tracks per-instance one-shot consumption of the page launch URL so `take_pending_url()` yields
/// `window.location.href` at most once per instance while keeping unit tests isolated.
#[derive(Debug, Default, Clone)]
pub struct WebLinking {
    consumed: Arc<AtomicBool>,
}

impl WebLinking {
    pub fn new() -> Self {
        Self {
            consumed: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl LinkingBackend for WebLinking {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        validate_web_url(url)?;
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
            Err(ServiceError::Unsupported)
        }
    }

    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
        validate_url(url)?;
        Ok(is_allowed_web_url_scheme(url))
    }

    fn initial_url(&self) -> Result<Option<String>, ServiceError> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(wasm_impl::initial_url())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Ok(None)
        }
    }

    fn take_pending_url(&self) -> Result<Option<String>, ServiceError> {
        if self.consumed.swap(true, Ordering::AcqRel) {
            return Ok(None);
        }
        #[cfg(target_arch = "wasm32")]
        {
            Ok(wasm_impl::initial_url())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_linking_take_pending_url_consumes_once_per_instance() {
        let a = WebLinking::new();
        let a_clone = a.clone();
        let b = WebLinking::new();

        assert!(!a.consumed.load(Ordering::Acquire));
        assert!(!b.consumed.load(Ordering::Acquire));

        assert_eq!(a.take_pending_url().unwrap(), None);
        assert!(a.consumed.load(Ordering::Acquire));
        assert!(a_clone.consumed.load(Ordering::Acquire));
        assert!(
            !b.consumed.load(Ordering::Acquire),
            "separate WebLinking instances must remain isolated"
        );
        assert_eq!(a_clone.take_pending_url().unwrap(), None);
        assert_eq!(b.take_pending_url().unwrap(), None);
        assert!(b.consumed.load(Ordering::Acquire));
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

export function nve_web_initial_url() {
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
        fn nve_web_initial_url() -> String;
    }

    pub(super) fn open_url(url: &str) -> bool {
        nve_web_open_url(url)
    }

    pub(super) fn initial_url() -> Option<String> {
        let href = nve_web_initial_url();
        (!href.is_empty()).then_some(href)
    }
}
