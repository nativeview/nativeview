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
pub mod native;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub use generated::{
    box_linking_host_ops, decode_linking_url_received, emit_linking_url_received,
    DirectLinkingClient, LinkingUrlReceivedEvent, NveModLinkingHostOps,
    NVE_MOD_LINKING_SCHEMA_HASH, NVE_MOD_LINKING_SERVICE_ID,
};
use nve_abi::{NveModStatus, OwnedHostOps};
pub use nve_host_services::validate_url;
use nve_host_services::{
    HostPushEvent, ServiceError, ServiceSlot, ServiceSlotId, SLOT_LINKING,
};

pub use native::NativeLinking;

pub const METHOD_OPEN_URL: u32 = generated::NVE_MOD_LINKING_METHOD_OPEN_URL;
pub const METHOD_CAN_OPEN_URL: u32 = generated::NVE_MOD_LINKING_METHOD_CAN_OPEN_URL;
pub const METHOD_INITIAL_URL: u32 = generated::NVE_MOD_LINKING_METHOD_INITIAL_URL;
pub const METHOD_TAKE_PENDING_URL: u32 = generated::NVE_MOD_LINKING_METHOD_TAKE_PENDING_URL;

/// Maximum number of queued cold-start / incoming deep-link URLs retained before evicting oldest.
pub const MAX_PENDING_URLS: usize = 16;

/// Host push event ID emitted when the app receives a deep link URL at runtime.
pub const EVENT_URL_RECEIVED: u32 = generated::NVE_MOD_LINKING_EVENT_URL_RECEIVED;

/// Push event emitted by the host when an incoming deep link opens the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkingEvent {
    UrlReceived { url: String },
}

/// Validates and encodes an incoming `EVENT_URL_RECEIVED` payload matching
/// [`emit_linking_url_received`] / [`decode_linking_url_received`] (`RawStr` zero-framing layout).
pub fn encode_url_received_payload(url: &str) -> Result<Vec<u8>, ServiceError> {
    validate_url(url)?;
    Ok(url.as_bytes().to_vec())
}

/// Decodes and validates an incoming `EVENT_URL_RECEIVED` payload via [`decode_linking_url_received`].
pub fn decode_url_received_payload(bytes: &[u8]) -> Result<String, ServiceError> {
    let ev = decode_linking_url_received(bytes)?;
    validate_url(&ev.url)?;
    Ok(ev.url)
}

/// Decodes a host push event if it belongs to [`NVE_MOD_LINKING_SERVICE_ID`].
pub fn decode_linking_event(push: &HostPushEvent) -> Result<Option<LinkingEvent>, ServiceError> {
    if push.service_id != NVE_MOD_LINKING_SERVICE_ID.0 {
        return Ok(None);
    }
    if push.event_id != EVENT_URL_RECEIVED {
        return Err(ServiceError::Codec(format!(
            "unknown linking event_id {}",
            push.event_id
        )));
    }
    Ok(Some(LinkingEvent::UrlReceived {
        url: decode_url_received_payload(&push.payload)?,
    }))
}

/// Direct typed in-process backend for external URL launching and deep links.
pub trait LinkingBackend: Send + Sync {
    fn open_url(&self, url: &str) -> Result<(), ServiceError>;
    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError>;
    fn initial_url(&self) -> Result<Option<String>, ServiceError>;
    /// Atomically pops the oldest queued cold-start or incoming deep-link URL.
    fn take_pending_url(&self) -> Result<Option<String>, ServiceError>;
}

impl ServiceSlot for dyn LinkingBackend {
    const SLOT: ServiceSlotId = SLOT_LINKING;
}

struct OwnedBackendAdapter<B: LinkingBackend + ?Sized>(Arc<B>);

impl<B: LinkingBackend + ?Sized> generated::LinkingBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn open_url(&self, url: &str) -> Result<(), NveModStatus> {
        validate_url(url).map_err(NveModStatus::from)?;
        self.0.open_url(url).map_err(NveModStatus::from)
    }

    #[inline]
    fn can_open_url(&self, url: &str) -> Result<bool, NveModStatus> {
        validate_url(url).map_err(NveModStatus::from)?;
        self.0.can_open_url(url).map_err(NveModStatus::from)
    }

    #[inline]
    fn initial_url(&self) -> Result<Option<String>, NveModStatus> {
        self.0.initial_url().map_err(NveModStatus::from)
    }

    #[inline]
    fn take_pending_url(&self) -> Result<Option<String>, NveModStatus> {
        self.0.take_pending_url().map_err(NveModStatus::from)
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
    initial_url: Option<String>,
    pending_urls: VecDeque<String>,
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
                initial_url: None,
                pending_urls: VecDeque::new(),
                opened_urls: Vec::new(),
            }),
        }
    }

    fn push_pending_locked(st: &mut MemoryLinkingState, url: String) {
        if st.pending_urls.len() >= MAX_PENDING_URLS {
            let _ = st.pending_urls.pop_front();
        }
        st.pending_urls.push_back(url);
    }

    /// Records the launch URL: latches `initial_url` and seeds the pending queue. `None` or an
    /// invalid URL clears the latch without touching already-queued URLs.
    pub fn set_initial_url(&self, url: Option<String>) {
        let valid = url
            .as_deref()
            .map(str::trim)
            .filter(|u| validate_url(u).is_ok())
            .map(str::to_owned);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.initial_url.clone_from(&valid);
        if let Some(u) = valid {
            Self::push_pending_locked(&mut st, u);
        }
    }

    /// Validates and enqueues an incoming deep-link URL onto the bounded FIFO queue (cap 16),
    /// latching `initial_url` if unset.
    pub fn enqueue_pending_url(&self, url: impl AsRef<str>) -> Result<(), ServiceError> {
        let raw = url.as_ref();
        validate_url(raw)?;
        let trimmed = raw.trim().to_owned();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.initial_url.is_none() {
            st.initial_url = Some(trimmed.clone());
        }
        Self::push_pending_locked(&mut st, trimmed);
        Ok(())
    }

    pub fn clear_pending_urls(&self) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_urls
            .clear();
    }

    pub fn set_supported_url_schemes(&self, schemes: Vec<String>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .supported_url_schemes = schemes;
    }

    pub fn opened_urls(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .opened_urls
            .clone()
    }
}

impl LinkingBackend for MemoryLinking {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        validate_url(url)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let scheme = url.split(':').next().unwrap_or_default();
        if !st
            .supported_url_schemes
            .iter()
            .any(|s| s.eq_ignore_ascii_case(scheme))
        {
            return Err(ServiceError::Unsupported);
        }
        st.opened_urls.push(url.to_owned());
        Ok(())
    }

    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
        validate_url(url)?;
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let scheme = url.split(':').next().unwrap_or_default();
        Ok(st
            .supported_url_schemes
            .iter()
            .any(|s| s.eq_ignore_ascii_case(scheme)))
    }

    fn initial_url(&self) -> Result<Option<String>, ServiceError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(st.initial_url.clone())
    }

    fn take_pending_url(&self) -> Result<Option<String>, ServiceError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(st.pending_urls.pop_front())
    }
}

