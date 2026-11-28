//! Clipboard capability (`SERVICE_CLIPBOARD = 0x0010`) backed by `spec/clipboard.nve.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch
//! (`SLOT_CLIPBOARD`), wire-free Direct-First C-ABI ops ([`NveModClipboardHostOps`] /
//! [`DirectClipboardClient`]), and zero-waste generated wire dispatch over `NVE_IFACE_HOST = 5`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/clipboard_hybrid.generated.rs"));
}
pub mod native;

use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex};

pub use generated::{
    box_clipboard_host_ops, DirectClipboardClient, NveModClipboardHostOps,
    NVE_MOD_CLIPBOARD_SCHEMA_HASH, NVE_MOD_CLIPBOARD_SERVICE_ID,
};
pub use nve_abi::SERVICE_CLIPBOARD;
use nve_abi::{NveModStatus, OwnedHostOps};
use nve_host_services::{
    dispatch_wire_to_reply, pack_typed, resolve_typed, CompletionSink, HandlerReply,
    HostServiceByteTransport, HostServiceHandler, HostServiceProvider, ServiceError, ServiceSlot,
    ServiceSlotId, SLOT_CLIPBOARD,
};

pub use native::NativeClipboard;

pub const METHOD_READ_TEXT: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_READ_TEXT;
pub const METHOD_WRITE_TEXT: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_WRITE_TEXT;
pub const METHOD_HAS_TEXT: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_HAS_TEXT;
pub const METHOD_CLEAR: u32 = generated::NVE_MOD_CLIPBOARD_METHOD_CLEAR;

/// Direct zero-serialization in-process backend trait for [`SERVICE_CLIPBOARD`].
pub trait ClipboardBackend: Send + Sync {
    fn read_text(&self) -> Result<Option<String>, ServiceError>;
    fn write_text(&self, text: &str) -> Result<(), ServiceError>;
    fn has_text(&self) -> Result<bool, ServiceError>;
    fn clear(&self) -> Result<(), ServiceError>;
}

impl ServiceSlot for dyn ClipboardBackend {
    const SLOT: ServiceSlotId = SLOT_CLIPBOARD;
}

struct WireAdapter<'a, B: ClipboardBackend + ?Sized>(&'a B);

impl<B: ClipboardBackend + ?Sized> generated::ClipboardBackend for WireAdapter<'_, B> {
    #[inline]
    fn read_text(&self) -> Result<Option<String>, NveModStatus> {
        self.0.read_text().map_err(NveModStatus::from)
    }

    #[inline]
    fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
        self.0.write_text(text).map_err(NveModStatus::from)
    }

    #[inline]
    fn has_text(&self) -> Result<bool, NveModStatus> {
        self.0.has_text().map_err(NveModStatus::from)
    }

    #[inline]
    fn clear(&self) -> Result<(), NveModStatus> {
        self.0.clear().map_err(NveModStatus::from)
    }
}

struct OwnedBackendAdapter<B: ClipboardBackend + ?Sized>(Arc<B>);

impl<B: ClipboardBackend + ?Sized> generated::ClipboardBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn read_text(&self) -> Result<Option<String>, NveModStatus> {
        self.0.read_text().map_err(NveModStatus::from)
    }

    #[inline]
    fn write_text(&self, text: &str) -> Result<(), NveModStatus> {
        self.0.write_text(text).map_err(NveModStatus::from)
    }

    #[inline]
    fn has_text(&self) -> Result<bool, NveModStatus> {
        self.0.has_text().map_err(NveModStatus::from)
    }

    #[inline]
    fn clear(&self) -> Result<(), NveModStatus> {
        self.0.clear().map_err(NveModStatus::from)
    }
}

/// Boxes any [`ClipboardBackend`] into a Direct-First C-ABI [`NveModClipboardHostOps`] table.
pub fn box_clipboard_backend_host_ops<B: ClipboardBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModClipboardHostOps> {
    box_clipboard_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

/// Dispatches a `SERVICE_CLIPBOARD` binary request via the generated zero-waste wire dispatcher,
/// keeping replies `<= 4096` bytes inline with zero heap allocation.
#[inline]
pub fn dispatch_host_service<B: ClipboardBackend + ?Sized>(
    backend: &B,
    method_id: u32,
    request: &[u8],
) -> Result<HandlerReply, ServiceError> {
    dispatch_wire_to_reply(|on_reply| {
        generated::wire::dispatch_clipboard_wire(&WireAdapter(backend), method_id, request, on_reply)
    })
}

/// Encodes an async `read_text` reply payload using the generated zero-waste wire framing.
pub fn encode_read_text_wire_reply(text: Option<&str>) -> Result<Vec<u8>, ServiceError> {
    struct OneShotRead<'a>(Option<&'a str>);
    impl generated::ClipboardBackend for OneShotRead<'_> {
        fn read_text(&self) -> Result<Option<String>, NveModStatus> {
            Ok(self.0.map(str::to_owned))
        }
        fn write_text(&self, _: &str) -> Result<(), NveModStatus> {
            Err(NveModStatus::Unsupported)
        }
        fn has_text(&self) -> Result<bool, NveModStatus> {
            Err(NveModStatus::Unsupported)
        }
        fn clear(&self) -> Result<(), NveModStatus> {
            Err(NveModStatus::Unsupported)
        }
    }
    let mut out = Vec::new();
    generated::wire::dispatch_clipboard_wire(
        &OneShotRead(text),
        METHOD_READ_TEXT,
        &[],
        |bytes| out.extend_from_slice(bytes),
    )
    .map_err(ServiceError::from)?;
    Ok(out)
}

/// Decodes a `read_text` reply payload using the generated zero-waste wire client.
pub fn decode_read_text_wire_reply(bytes: &[u8]) -> Result<Option<String>, ServiceError> {
    use generated::ClipboardBackend as _;

    struct SliceReply<'a>(&'a [u8]);
    impl nve_abi::codec::ByteTransport for SliceReply<'_> {
        fn call_sync(
            &self,
            _service_id: u32,
            _method_id: u32,
            _req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), nve_abi::codec::TransportError> {
            on_reply(self.0);
            Ok(())
        }
        fn call_async(
            &self,
            _service_id: u32,
            _method_id: u32,
            _req: &[u8],
            on_done: nve_abi::codec::TransportDoneFn,
        ) {
            on_done(Ok(self.0));
        }
    }
    generated::wire::WireClipboardClient::new(SliceReply(bytes))
        .read_text()
        .map_err(ServiceError::from)
}

/// Typed ergonomic client for system clipboard operations.
///
/// Uses zero-serialization direct [`ClipboardBackend`] calls for in-process Rust providers
/// (`MemoryHostServices`, `HostServiceRegistry`, `SkiaHostServices`) and falls back seamlessly
/// to the generated zero-waste wire client on `FfiHostServices`.
#[derive(Debug, Clone, Copy)]
pub struct ClipboardClient<'a, P: HostServiceProvider + ?Sized> {
    provider: &'a P,
}

impl<'a, P: HostServiceProvider + ?Sized> ClipboardClient<'a, P> {
    pub const fn new(provider: &'a P) -> Self {
        Self { provider }
    }

    pub fn read_text(&self) -> Result<Option<String>, ServiceError> {
        use generated::ClipboardBackend as _;
        if let Some(b) =
            resolve_typed::<dyn ClipboardBackend>(self.provider, SERVICE_CLIPBOARD, METHOD_READ_TEXT)
        {
            return b.read_text();
        }
        generated::wire::WireClipboardClient::new(HostServiceByteTransport::new(self.provider))
            .read_text()
            .map_err(ServiceError::from)
    }

    pub fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        use generated::ClipboardBackend as _;
        if let Some(b) = resolve_typed::<dyn ClipboardBackend>(
            self.provider,
            SERVICE_CLIPBOARD,
            METHOD_WRITE_TEXT,
        ) {
            return b.write_text(text);
        }
        generated::wire::WireClipboardClient::new(HostServiceByteTransport::new(self.provider))
            .write_text(text)
            .map_err(ServiceError::from)
    }

    pub fn has_text(&self) -> Result<bool, ServiceError> {
        use generated::ClipboardBackend as _;
        if let Some(b) =
            resolve_typed::<dyn ClipboardBackend>(self.provider, SERVICE_CLIPBOARD, METHOD_HAS_TEXT)
        {
            return b.has_text();
        }
        generated::wire::WireClipboardClient::new(HostServiceByteTransport::new(self.provider))
            .has_text()
            .map_err(ServiceError::from)
    }

    pub fn clear(&self) -> Result<(), ServiceError> {
        use generated::ClipboardBackend as _;
        if let Some(b) =
            resolve_typed::<dyn ClipboardBackend>(self.provider, SERVICE_CLIPBOARD, METHOD_CLEAR)
        {
            return b.clear();
        }
        generated::wire::WireClipboardClient::new(HostServiceByteTransport::new(self.provider))
            .clear()
            .map_err(ServiceError::from)
    }
}

/// Deterministic in-memory [`ClipboardBackend`] & [`HostServiceHandler`] for [`SERVICE_CLIPBOARD`].
#[derive(Debug, Default)]
pub struct MemoryClipboard {
    text: Mutex<Option<String>>,
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> Option<String> {
        self.text.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_text(&self, text: Option<String>) {
        *self.text.lock().unwrap_or_else(|e| e.into_inner()) = text;
    }
}

impl ClipboardBackend for MemoryClipboard {
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        Ok(self.text.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        *self.text.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.to_owned());
        Ok(())
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        Ok(self
            .text
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|s| !s.is_empty()))
    }

    fn clear(&self) -> Result<(), ServiceError> {
        *self.text.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

impl HostServiceHandler for MemoryClipboard {
    fn service_id(&self) -> u32 {
        SERVICE_CLIPBOARD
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
        Some(pack_typed::<dyn ClipboardBackend>(self))
    }
}
