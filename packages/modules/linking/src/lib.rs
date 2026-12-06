//! Deep linking & external URL opening (`NV_MOD_LINKING_SERVICE_ID`) backed by
//! `src/spec.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nativeview_host_services::ServiceSlots) dispatch
//! (`SLOT_LINKING`), wire-free Direct-First C-ABI ops ([`NvModLinkingHostOps`] /
//! [`DirectLinkingClient`]), generated `url_received` push event framing, deterministic
//! [`MemoryLinking`], and opt-in OS `NativeLinking` (behind feature `native`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod spec;
pub mod contract;
pub mod table;
#[cfg(feature = "native")]
pub mod native;

use std::sync::Mutex;

pub use contract::{
    is_safe_external_link_url, validate_external_link_url, validate_linking_url, LinkingRules,
    PendingUrlQueue, BROADCAST_SURFACE, MAX_PENDING_URLS, MAX_URL_BYTES,
};
pub use spec::{
    box_linking_host_ops, emit_linking_url_received, DirectLinkingClient, LinkingBackend,
    LinkingContract, LinkingProvider, LinkingService, NvModLinkingHostOps,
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
pub use native::{MacOsGetUrlHookGuard, NativeLinking};

pub const METHOD_OPEN_URL: u32 = spec::NV_MOD_LINKING_METHOD_OPEN_URL;
pub const METHOD_CAN_OPEN_URL: u32 = spec::NV_MOD_LINKING_METHOD_CAN_OPEN_URL;
pub const METHOD_TAKE_PENDING_URL: u32 = spec::NV_MOD_LINKING_METHOD_TAKE_PENDING_URL;

/// Payload-free host push event: at least one deep link was queued; drain `take_pending_url()`.
pub const EVENT_URL_RECEIVED: u32 = spec::NV_MOD_LINKING_EVENT_URL_RECEIVED;

/// Push event emitted by the host when deep links were queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkingEvent {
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
}

/// Deterministic in-memory [`LinkingBackend`] for tests and headless environments.
pub struct MemoryLinking {
    state: Mutex<MemoryLinkingState>,
}

impl Default for MemoryLinking {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryLinking {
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

    pub fn set_supported_url_schemes(&self, schemes: Vec<String>) {
        self.lock().supported_url_schemes = schemes;
    }

    pub fn opened_urls(&self) -> Vec<String> {
        self.lock().opened_urls.clone()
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
}
