//! Deep linking & external URL opening (`NVE_MOD_LINKING_SERVICE_ID`) backed by
//! `spec/linking.nve.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch
//! (`SLOT_LINKING`), wire-free Direct-First C-ABI ops ([`NveModLinkingHostOps`] /
//! [`DirectLinkingClient`]), generated `url_received` push event framing, deterministic
//! [`MemoryLinking`], and OS [`NativeLinking`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/linking_hybrid.generated.rs"));
}
pub mod contract;
pub mod native;

use std::sync::{Arc, Mutex};

pub use contract::{
    validate_linking_url, PendingUrlQueue, BROADCAST_SURFACE, MAX_PENDING_URLS, MAX_URL_BYTES,
};
pub use generated::{
    box_linking_host_ops, emit_linking_url_received, DirectLinkingClient, NveModLinkingHostOps,
    NVE_MOD_LINKING_SCHEMA_HASH, NVE_MOD_LINKING_SERVICE_ID,
};
use nve_abi::{NveModStatus, OwnedHostOps, SurfaceToken};
use nve_host_services::{
    HostPushEvent, ServiceError, ServiceSlot, ServiceSlotId, SLOT_LINKING,
};

pub use native::{MacOsGetUrlHookGuard, NativeLinking};

pub const METHOD_OPEN_URL: u32 = generated::NVE_MOD_LINKING_METHOD_OPEN_URL;
pub const METHOD_CAN_OPEN_URL: u32 = generated::NVE_MOD_LINKING_METHOD_CAN_OPEN_URL;
pub const METHOD_TAKE_PENDING_URL: u32 = generated::NVE_MOD_LINKING_METHOD_TAKE_PENDING_URL;

/// Payload-free host push event: at least one deep link was queued; drain `take_pending_url()`.
pub const EVENT_URL_RECEIVED: u32 = generated::NVE_MOD_LINKING_EVENT_URL_RECEIVED;

/// Push event emitted by the host when deep links were queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkingEvent {
    UrlReceived,
}

/// Decodes a host push event if it belongs to [`NVE_MOD_LINKING_SERVICE_ID`].
pub fn decode_linking_event(push: &HostPushEvent) -> Result<Option<LinkingEvent>, ServiceError> {
    if push.service_id != NVE_MOD_LINKING_SERVICE_ID.0 {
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

/// Direct typed in-process backend for external URL launching and deep links.
///
/// Rust leaves are single-surface: they enqueue broadcast entries only, so
/// [`Self::take_pending_url`] needs no surface token. The generated thunk receives the caller's
/// surface and drops it; an opt-in host-only surface backend would add it without touching the
/// forwarding Direct/Wire clients.
pub trait LinkingBackend: Send + Sync {
    fn open_url(&self, url: &str) -> Result<(), ServiceError>;
    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError>;
    /// Atomically pops the oldest queued deep link.
    fn take_pending_url(&self) -> Result<Option<String>, ServiceError>;
    /// Atomically pops the oldest queued deep link addressed to `surface` or broadcast.
    fn take_pending_url_for_surface(
        &self,
        _surface: SurfaceToken,
    ) -> Result<Option<String>, ServiceError> {
        self.take_pending_url()
    }
    /// Discards undrained deep links targeted at the torn-down `surface`.
    fn on_surface_teardown(&self, _surface: SurfaceToken) {}
}

impl ServiceSlot for dyn LinkingBackend {
    const SLOT: ServiceSlotId = SLOT_LINKING;
}

struct OwnedBackendAdapter<B: LinkingBackend + ?Sized>(Arc<B>);

impl<B: LinkingBackend + ?Sized> generated::LinkingBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn open_url(&self, _surface: SurfaceToken, url: &str) -> Result<(), NveModStatus> {
        let url = validate_linking_url(url).map_err(NveModStatus::from)?;
        self.0.open_url(url).map_err(NveModStatus::from)
    }

    #[inline]
    fn can_open_url(&self, _surface: SurfaceToken, url: &str) -> Result<bool, NveModStatus> {
        let url = validate_linking_url(url).map_err(NveModStatus::from)?;
        self.0.can_open_url(url).map_err(NveModStatus::from)
    }

    #[inline]
    fn take_pending_url(&self, surface: SurfaceToken) -> Result<Option<String>, NveModStatus> {
        self.0
            .take_pending_url_for_surface(surface)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn on_surface_teardown(&self, surface: SurfaceToken) {
        self.0.on_surface_teardown(surface);
    }
}

/// Boxes any [`LinkingBackend`] into a Direct-First C-ABI [`NveModLinkingHostOps`] table.
pub fn box_linking_backend_host_ops<B: LinkingBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModLinkingHostOps> {
    box_linking_host_ops(Arc::new(OwnedBackendAdapter(backend)))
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
                    "nve".into(),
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

    /// Validates and enqueues an incoming deep link targeted at `surface` (`SurfaceToken::NULL` = broadcast).
    pub fn enqueue_url_for_surface(
        &self,
        surface: SurfaceToken,
        url: &str,
    ) -> Result<(), ServiceError> {
        self.lock()
            .pending
            .enqueue(surface.canonicalize().surface_id.raw(), url)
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
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        let url = validate_linking_url(url)?;
        let mut st = self.lock();
        if !Self::supports(&st, url) {
            return Err(ServiceError::Unsupported);
        }
        st.opened_urls.push(url.to_owned());
        Ok(())
    }

    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
        let url = validate_linking_url(url)?;
        Ok(Self::supports(&self.lock(), url))
    }

    fn take_pending_url(&self) -> Result<Option<String>, ServiceError> {
        Ok(self.lock().pending.take(BROADCAST_SURFACE))
    }

    fn take_pending_url_for_surface(
        &self,
        surface: SurfaceToken,
    ) -> Result<Option<String>, ServiceError> {
        Ok(self
            .lock()
            .pending
            .take(surface.canonicalize().surface_id.raw()))
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        self.lock()
            .pending
            .discard_surface(surface.canonicalize().surface_id.raw());
    }
}
