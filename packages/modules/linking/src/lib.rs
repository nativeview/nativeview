//! Cross-platform deep linking, external URL launching, and `nv.link` hyperlink primitives for **Native View Engine**.
//!
//! `nativeview-linking` opens external URLs (`open_url`, `can_open_url`), validates and queues
//! incoming deep links in a bounded FIFO (`take_pending_url`, `url_received`), and provides the
//! cross-platform [`Link`] (`nv.link`) hyperlink table and drag-payload contributor.
//!
//! Keep the default `spec` feature in app crates and hot-reloadable dynamic libraries; enable
//! `features = ["native"]` only in host executables that link the macOS/iOS, Windows, or Linux
//! C/ObjC cores.
//!
//! ## Quick Start
//!
//! Validate URLs with the shared contract, open an external URL, and drain a queued deep link
//! using [`MemoryLinking`]:
//!
//! ```rust
//! use nativeview_linking::{
//!     is_safe_external_link_url, validate_linking_url, LinkingBackend, MemoryLinking,
//! };
//!
//! // Shared URL validation across Rust, C/C++, Swift, Kotlin/Java, and Dart:
//! assert_eq!(validate_linking_url("  myapp://docs/42 \n").unwrap(), "myapp://docs/42");
//! assert!(is_safe_external_link_url("https://nativeview.org/docs"));
//! assert!(!is_safe_external_link_url("javascript:alert(1)"));
//!
//! // Deterministic in-memory backend for headless tests:
//! let linking = MemoryLinking::new();
//! linking.enqueue_url("myapp://items/7").expect("enqueue");
//! assert_eq!(linking.take_pending_url().unwrap().as_deref(), Some("myapp://items/7"));
//!
//! linking.open_url("https://nativeview.org").expect("open");
//! assert_eq!(linking.opened_urls(), vec!["https://nativeview.org"]);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Enables |
//! | :--- | :---: | :--- |
//! | `spec` | Yes | [`LinkingBackend`], [`DirectLinkingClient`], [`LinkingService`], [`contract`], [`Link`] table, [`MemoryLinking`] |
//! | `native` | No | OS-native `native::NativeLinking` and `native::OsDeepLinkHookGuard` (macOS/iOS, Windows, Linux) |
//!
//! ## Key Types
//!
//! - [`LinkingBackend`] / [`DirectLinkingClient`] / [`LinkingService`] — Core URL launcher and pending-link consumer.
//! - [`MemoryLinking`] — Deterministic in-memory backend for unit and UI tests.
//! - [`contract`] / [`PendingUrlQueue`] / [`validate_linking_url`] / [`validate_external_link_url`] — Single-source URL validation and bounded 16-entry FIFO queue.
//! - [`Link`] / [`LinkValue`] / [`LinkTarget`] / [`LinkRel`] / [`LinkDragContributor`] — Cross-platform `nv.link` hyperlink table and drag payload contributor.
//! - [`LinkingEvent`] / [`decode_linking_event`] — Payload-free host push wake-up (`url_received`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Generated Direct-FFI hybrid specification (`NV_MOD_LINKING_SERVICE_ID = 0x0013`).
pub mod spec;
/// Shared URL validation rules, [`PendingUrlQueue`], and cross-language conformance vectors.
pub mod contract;
/// Cross-platform `nv.link` sparse word table and drag-payload contributor.
pub mod table;
/// Opt-in NativeView DevTools deep-link simulator plugin (`devtools` feature).
#[cfg(feature = "devtools")]
pub mod devtools;
/// Native OS URL launcher and inbound deep-link hooks (macOS/iOS, Windows, Linux).
#[cfg(feature = "native")]
pub mod native;

use std::sync::Mutex;

pub use contract::{
    is_safe_external_link_url, validate_external_link_url, validate_linking_url, LinkingRules,
    PendingUrlQueue, BROADCAST_SURFACE, MAX_PENDING_URLS, MAX_URL_BYTES,
};
pub use spec::{
    box_linking_host_ops, emit_linking_url_received, AppClipOverlayPosition, DirectLinkingClient,
    LinkingBackend, LinkingContract, LinkingProvider, LinkingService, NvModLinkingHostOps,
    NV_MOD_LINKING_SCHEMA_HASH, NV_MOD_LINKING_SERVICE_ID,
};
pub use table::{
    register_link_drag_contributor, Link, LinkDragContributor, LinkMut, LinkRef, LinkRel, LinkValue,
    LinkTarget,
};
use nativeview_abi::NvModStatus;
use nativeview_host_services::{
    HostPushEvent, ServiceError, ServiceSlot, ServiceSlotId, SLOT_LINKING,
};

#[cfg(feature = "native")]
pub use native::{NativeLinking, OsDeepLinkHookGuard};
#[cfg(feature = "devtools")]
pub use devtools::{LINKING_PLUGIN_ID, linking_devtools_plugin, register_linking_devtools};

/// Wire method ID for [`LinkingBackend::open_url`].
pub const METHOD_OPEN_URL: u32 = spec::NV_MOD_LINKING_METHOD_OPEN_URL;
/// Wire method ID for [`LinkingBackend::can_open_url`].
pub const METHOD_CAN_OPEN_URL: u32 = spec::NV_MOD_LINKING_METHOD_CAN_OPEN_URL;
/// Wire method ID for [`LinkingBackend::take_pending_url`].
pub const METHOD_TAKE_PENDING_URL: u32 = spec::NV_MOD_LINKING_METHOD_TAKE_PENDING_URL;
/// Wire method ID for [`LinkingBackend::is_app_clip`].
pub const METHOD_IS_APP_CLIP: u32 = spec::NV_MOD_LINKING_METHOD_IS_APP_CLIP;
/// Wire method ID for [`LinkingBackend::present_app_clip_overlay`].
pub const METHOD_PRESENT_APP_CLIP_OVERLAY: u32 = spec::NV_MOD_LINKING_METHOD_PRESENT_APP_CLIP_OVERLAY;
/// Wire method ID for [`LinkingBackend::dismiss_app_clip_overlay`].
pub const METHOD_DISMISS_APP_CLIP_OVERLAY: u32 = spec::NV_MOD_LINKING_METHOD_DISMISS_APP_CLIP_OVERLAY;

/// Payload-free host push event: at least one deep link was queued; drain `take_pending_url()`.
pub const EVENT_URL_RECEIVED: u32 = spec::NV_MOD_LINKING_EVENT_URL_RECEIVED;

/// Push event emitted by the host when deep links were queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkingEvent {
    /// Wake-up signal indicating one or more pending deep links are ready to drain.
    UrlReceived,
}

/// Decodes a host push event if it belongs to [`NV_MOD_LINKING_SERVICE_ID`].
pub fn decode_linking_event(push: &HostPushEvent) -> Result<Option<LinkingEvent>, ServiceError> {
    if push.service_id.0 != NV_MOD_LINKING_SERVICE_ID.0 {
        return Ok(None);
    }
    if push.event_id != EVENT_URL_RECEIVED || !push.payload.is_empty() {
        return Err(ServiceError::Codec(format!(
            "unknown linking event_id {} ({} payload bytes)",
            push.event_id,
            push.payload.len()
        )));
    }
    Ok(Some(LinkingEvent::UrlReceived))
}

impl ServiceSlot for LinkingService {
    const SLOT: ServiceSlotId = SLOT_LINKING;
}

struct MemoryLinkingState {
    supported_url_schemes: Vec<String>,
    pending: PendingUrlQueue,
    opened_urls: Vec<String>,
    is_app_clip: bool,
    presented_overlays: Vec<AppClipOverlayPosition>,
    dismissed_overlay_count: usize,
}

/// Deterministic in-memory [`LinkingBackend`] for tests and headless environments.
///
/// # Examples
///
/// ```rust
/// use nativeview_linking::{LinkingBackend, MemoryLinking};
///
/// let mem = MemoryLinking::new();
/// assert!(mem.can_open_url("https://nativeview.org").unwrap());
/// mem.open_url("https://nativeview.org").unwrap();
/// assert_eq!(mem.opened_urls(), vec!["https://nativeview.org"]);
/// ```
pub struct MemoryLinking {
    state: Mutex<MemoryLinkingState>,
}

impl Default for MemoryLinking {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryLinking {
    /// Creates an in-memory linking backend supporting `https`, `http`, `mailto`, and `nv` schemes.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryLinkingState {
                supported_url_schemes: vec![
                    "https".into(),
                    "http".into(),
                    "mailto".into(),
                    "nv".into(),
                ],
                pending: PendingUrlQueue::default(),
                opened_urls: Vec::new(),
                is_app_clip: false,
                presented_overlays: Vec::new(),
                dismissed_overlay_count: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryLinkingState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Validates and enqueues an incoming broadcast deep link (contract: drop-oldest at 16).
    pub fn enqueue_url(&self, url: &str) -> Result<(), ServiceError> {
        self.lock().pending.enqueue(BROADCAST_SURFACE, url)
    }

    /// Replays a launch URL: enqueued unless the identical entry is still pending.
    pub fn enqueue_launch_url(&self, url: &str) -> Result<(), ServiceError> {
        self.lock().pending.enqueue_launch(BROADCAST_SURFACE, url)
    }

    /// Replaces the list of URL schemes accepted by `can_open_url` and `open_url`.
    pub fn set_supported_url_schemes(&self, schemes: Vec<String>) {
        self.lock().supported_url_schemes = schemes;
    }

    /// Returns a cloned list of URL schemes accepted by `can_open_url` and `open_url`.
    pub fn supported_url_schemes(&self) -> Vec<String> {
        self.lock().supported_url_schemes.clone()
    }

    /// Returns a cloned history of all URLs successfully opened via [`LinkingBackend::open_url`].
    pub fn opened_urls(&self) -> Vec<String> {
        self.lock().opened_urls.clone()
    }

    /// Configures whether this in-memory backend simulates an iOS App Clip environment.
    pub fn set_app_clip(&self, enabled: bool) {
        self.lock().is_app_clip = enabled;
    }

    /// Returns a cloned history of positions passed to [`LinkingBackend::present_app_clip_overlay`].
    pub fn presented_app_clip_overlays(&self) -> Vec<AppClipOverlayPosition> {
        self.lock().presented_overlays.clone()
    }

    /// Returns how many times [`LinkingBackend::dismiss_app_clip_overlay`] succeeded.
    pub fn app_clip_overlay_dismiss_count(&self) -> usize {
        self.lock().dismissed_overlay_count
    }

    fn supports(st: &MemoryLinkingState, url: &str) -> bool {
        let scheme = url.split(':').next().unwrap_or_default();
        st.supported_url_schemes.iter().any(|s| s.eq_ignore_ascii_case(scheme))
    }
}

impl LinkingBackend for MemoryLinking {
    fn open_url(&self, url: &str) -> Result<(), NvModStatus> {
        let mut st = self.lock();
        if !Self::supports(&st, url) {
            return Err(NvModStatus::Unsupported);
        }
        st.opened_urls.push(url.to_owned());
        Ok(())
    }

    fn can_open_url(&self, url: &str) -> Result<bool, NvModStatus> {
        Ok(Self::supports(&self.lock(), url))
    }

    fn take_pending_url(&self) -> Result<Option<String>, NvModStatus> {
        Ok(self.lock().pending.take(BROADCAST_SURFACE))
    }

    fn is_app_clip(&self) -> Result<bool, NvModStatus> {
        Ok(self.lock().is_app_clip)
    }

    fn present_app_clip_overlay(&self, position: AppClipOverlayPosition) -> Result<(), NvModStatus> {
        let mut st = self.lock();
        if !st.is_app_clip {
            return Err(NvModStatus::Unsupported);
        }
        st.presented_overlays.push(position);
        Ok(())
    }

    fn dismiss_app_clip_overlay(&self) -> Result<(), NvModStatus> {
        let mut st = self.lock();
        if !st.is_app_clip {
            return Err(NvModStatus::Unsupported);
        }
        st.dismissed_overlay_count += 1;
        Ok(())
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/deep-links-and-universal-links.mdx")]
    mod deep_links_and_universal_links {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
