//! Deep linking & external URL opening (`SERVICE_LINKING = 0x0013`) backed by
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

use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex};

pub use generated::{
    box_linking_host_ops, decode_linking_url_received, emit_linking_url_received,
    DirectLinkingClient, LinkingUrlReceivedEvent, NveModLinkingHostOps,
    NVE_MOD_LINKING_SCHEMA_HASH, NVE_MOD_LINKING_SERVICE_ID,
};
pub use nve_abi::SERVICE_LINKING;
use nve_abi::{NveModStatus, OwnedHostOps};
pub use nve_host_services::validate_url;
use nve_host_services::{
    dispatch_wire_to_reply, pack_typed, resolve_typed, CompletionSink, HandlerReply, HostPushEvent,
    HostServiceByteTransport, HostServiceHandler, HostServiceProvider, ServiceError, ServiceSlot,
    ServiceSlotId, SLOT_LINKING,
};

pub use native::NativeLinking;

pub const METHOD_OPEN_URL: u32 = generated::NVE_MOD_LINKING_METHOD_OPEN_URL;
pub const METHOD_CAN_OPEN_URL: u32 = generated::NVE_MOD_LINKING_METHOD_CAN_OPEN_URL;
pub const METHOD_INITIAL_URL: u32 = generated::NVE_MOD_LINKING_METHOD_INITIAL_URL;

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

/// Direct typed in-process backend for [`SERVICE_LINKING`].
///
/// In-process Rust callers bypass binary wire encoding completely via
/// [`nve_host_services::resolve_typed`] or [`nve_host_services::ServiceSlots`].
pub trait LinkingBackend: Send + Sync {
    fn open_url(&self, url: &str) -> Result<(), ServiceError>;
    fn can_open_url(&self, url: &str) -> Result<bool, ServiceError>;
    fn initial_url(&self) -> Result<Option<String>, ServiceError>;
}

impl ServiceSlot for dyn LinkingBackend {
    const SLOT: ServiceSlotId = SLOT_LINKING;
}

struct WireAdapter<'a, B: LinkingBackend + ?Sized>(&'a B);

impl<B: LinkingBackend + ?Sized> generated::LinkingBackend for WireAdapter<'_, B> {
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
}

/// Boxes any [`LinkingBackend`] into a Direct-First C-ABI [`NveModLinkingHostOps`] table.
pub fn box_linking_backend_host_ops<B: LinkingBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModLinkingHostOps> {
    box_linking_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

/// Dispatches a `SERVICE_LINKING` binary request via the generated zero-waste wire dispatcher.
#[inline]
pub fn dispatch_host_service<B: LinkingBackend + ?Sized>(
    backend: &B,
    method_id: u32,
    request: &[u8],
) -> Result<HandlerReply, ServiceError> {
    dispatch_wire_to_reply(|on_reply| {
        generated::wire::dispatch_linking_wire(&WireAdapter(backend), method_id, request, on_reply)
    })
}

/// Typed ergonomic client for external URL launching and incoming deep links.
#[derive(Debug, Clone, Copy)]
pub struct LinkingClient<'a, P: HostServiceProvider + ?Sized> {
    provider: &'a P,
}

impl<'a, P: HostServiceProvider + ?Sized> LinkingClient<'a, P> {
    pub const fn new(provider: &'a P) -> Self {
        Self { provider }
    }

    pub fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        use generated::LinkingBackend as _;
        validate_url(url)?;
        if let Some(backend) =
            resolve_typed::<dyn LinkingBackend>(self.provider, SERVICE_LINKING, METHOD_OPEN_URL)
        {
            return backend.open_url(url);
        }
        let wire =
            generated::wire::WireLinkingClient::new(HostServiceByteTransport::new(self.provider));
        let res = wire.open_url(url);
        wire.into_inner().finish(res)
    }

    pub fn can_open_url(&self, url: &str) -> Result<bool, ServiceError> {
        use generated::LinkingBackend as _;
        validate_url(url)?;
        if let Some(backend) =
            resolve_typed::<dyn LinkingBackend>(self.provider, SERVICE_LINKING, METHOD_CAN_OPEN_URL)
        {
            return backend.can_open_url(url);
        }
        let wire =
            generated::wire::WireLinkingClient::new(HostServiceByteTransport::new(self.provider));
        let res = wire.can_open_url(url);
        wire.into_inner().finish(res)
    }

    pub fn initial_url(&self) -> Result<Option<String>, ServiceError> {
        use generated::LinkingBackend as _;
        if let Some(backend) =
            resolve_typed::<dyn LinkingBackend>(self.provider, SERVICE_LINKING, METHOD_INITIAL_URL)
        {
            return backend.initial_url();
        }
        let wire =
            generated::wire::WireLinkingClient::new(HostServiceByteTransport::new(self.provider));
        let res = wire.initial_url();
        wire.into_inner().finish(res)
    }

    /// Decodes a [`HostPushEvent`] if it belongs to [`SERVICE_LINKING`].
    pub fn decode_push_event(event: &HostPushEvent) -> Result<Option<LinkingEvent>, ServiceError> {
        if event.service_id != SERVICE_LINKING {
            return Ok(None);
        }
        match event.event_id {
            EVENT_URL_RECEIVED => Ok(Some(LinkingEvent::UrlReceived {
                url: decode_url_received_payload(&event.payload)?,
            })),
            other => Err(ServiceError::Codec(format!(
                "unknown linking event_id {other}"
            ))),
        }
    }
}

struct MemoryLinkingState {
    supported_url_schemes: Vec<String>,
    initial_url: Option<String>,
    opened_urls: Vec<String>,
}

/// Deterministic in-memory [`HostServiceHandler`] for [`SERVICE_LINKING`].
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
                opened_urls: Vec::new(),
            }),
        }
    }

    pub fn set_initial_url(&self, url: Option<String>) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .initial_url = url;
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
}

impl HostServiceHandler for MemoryLinking {
    fn service_id(&self) -> u32 {
        SERVICE_LINKING
    }

    fn handle(
        &self,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
        _done: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        dispatch_host_service(self, method_id, request)
    }

    fn typed_backend(self: Arc<Self>) -> Option<(TypeId, Arc<dyn Any + Send + Sync>)> {
        Some(pack_typed::<dyn LinkingBackend>(self))
    }
}
