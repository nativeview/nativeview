//! Tactile haptic feedback capability (`SERVICE_HAPTICS = 0x0016`) backed by
//! `spec/haptics.nve.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch
//! (`SLOT_HAPTICS`), wire-free Direct-First C-ABI ops ([`NveModHapticsHostOps`] /
//! [`DirectHapticsClient`]), deterministic [`MemoryHaptics`], and OS [`NativeHaptics`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/haptics_hybrid.generated.rs"));
}
pub mod native;

use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex};

pub use generated::{
    box_haptics_host_ops, DirectHapticsClient, ImpactStyle, NotificationHaptic,
    NveModHapticsHostOps, NVE_MOD_HAPTICS_SCHEMA_HASH, NVE_MOD_HAPTICS_SERVICE_ID,
};
pub use nve_abi::SERVICE_HAPTICS;
use nve_abi::{NveModStatus, OwnedHostOps};
use nve_host_services::{
    dispatch_wire_to_reply, pack_typed, resolve_typed, CompletionSink, HandlerReply,
    HostServiceByteTransport, HostServiceHandler, HostServiceProvider, ServiceError, ServiceSlot,
    ServiceSlotId, SLOT_HAPTICS,
};

pub use native::NativeHaptics;

pub const METHOD_IMPACT: u32 = generated::NVE_MOD_HAPTICS_METHOD_IMPACT;
pub const METHOD_NOTIFICATION: u32 = generated::NVE_MOD_HAPTICS_METHOD_NOTIFICATION;
pub const METHOD_SELECTION: u32 = generated::NVE_MOD_HAPTICS_METHOD_SELECTION;

/// Recorded haptic trigger captured by [`MemoryHaptics`] for test assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedHaptic {
    Impact(ImpactStyle),
    Notification(NotificationHaptic),
    Selection,
}

/// Direct typed in-process backend for [`SERVICE_HAPTICS`].
///
/// In-process Rust callers bypass binary wire encoding completely via
/// [`nve_host_services::resolve_typed`] or [`nve_host_services::ServiceSlots`].
pub trait HapticsBackend: Send + Sync {
    fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError>;
    fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError>;
    fn selection(&self) -> Result<(), ServiceError>;
}

impl ServiceSlot for dyn HapticsBackend {
    const SLOT: ServiceSlotId = SLOT_HAPTICS;
}

struct WireAdapter<'a, B: HapticsBackend + ?Sized>(&'a B);

impl<B: HapticsBackend + ?Sized> generated::HapticsBackend for WireAdapter<'_, B> {
    #[inline]
    fn impact(&self, style: ImpactStyle) -> Result<(), NveModStatus> {
        self.0.impact(style).map_err(NveModStatus::from)
    }

    #[inline]
    fn notification(&self, kind: NotificationHaptic) -> Result<(), NveModStatus> {
        self.0.notification(kind).map_err(NveModStatus::from)
    }

    #[inline]
    fn selection(&self) -> Result<(), NveModStatus> {
        self.0.selection().map_err(NveModStatus::from)
    }
}

struct OwnedBackendAdapter<B: HapticsBackend + ?Sized>(Arc<B>);

impl<B: HapticsBackend + ?Sized> generated::HapticsBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn impact(&self, style: ImpactStyle) -> Result<(), NveModStatus> {
        self.0.impact(style).map_err(NveModStatus::from)
    }

    #[inline]
    fn notification(&self, kind: NotificationHaptic) -> Result<(), NveModStatus> {
        self.0.notification(kind).map_err(NveModStatus::from)
    }

    #[inline]
    fn selection(&self) -> Result<(), NveModStatus> {
        self.0.selection().map_err(NveModStatus::from)
    }
}

/// Boxes any [`HapticsBackend`] into a Direct-First C-ABI [`NveModHapticsHostOps`] table.
pub fn box_haptics_backend_host_ops<B: HapticsBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModHapticsHostOps> {
    box_haptics_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

/// Dispatches a `SERVICE_HAPTICS` binary request via the generated zero-waste wire dispatcher.
#[inline]
pub fn dispatch_host_service<B: HapticsBackend + ?Sized>(
    backend: &B,
    method_id: u32,
    request: &[u8],
) -> Result<HandlerReply, ServiceError> {
    dispatch_wire_to_reply(|on_reply| {
        generated::wire::dispatch_haptics_wire(&WireAdapter(backend), method_id, request, on_reply)
    })
}

/// Typed ergonomic client for platform haptic feedback.
#[derive(Debug, Clone, Copy)]
pub struct HapticsClient<'a, P: HostServiceProvider + ?Sized> {
    provider: &'a P,
}

impl<'a, P: HostServiceProvider + ?Sized> HapticsClient<'a, P> {
    pub const fn new(provider: &'a P) -> Self {
        Self { provider }
    }

    pub fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError> {
        use generated::HapticsBackend as _;
        if let Some(backend) =
            resolve_typed::<dyn HapticsBackend>(self.provider, SERVICE_HAPTICS, METHOD_IMPACT)
        {
            return backend.impact(style);
        }
        let wire =
            generated::wire::WireHapticsClient::new(HostServiceByteTransport::new(self.provider));
        let res = wire.impact(style);
        wire.into_inner().finish(res)
    }

    pub fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError> {
        use generated::HapticsBackend as _;
        if let Some(backend) =
            resolve_typed::<dyn HapticsBackend>(self.provider, SERVICE_HAPTICS, METHOD_NOTIFICATION)
        {
            return backend.notification(kind);
        }
        let wire =
            generated::wire::WireHapticsClient::new(HostServiceByteTransport::new(self.provider));
        let res = wire.notification(kind);
        wire.into_inner().finish(res)
    }

    pub fn selection(&self) -> Result<(), ServiceError> {
        use generated::HapticsBackend as _;
        if let Some(backend) =
            resolve_typed::<dyn HapticsBackend>(self.provider, SERVICE_HAPTICS, METHOD_SELECTION)
        {
            return backend.selection();
        }
        let wire =
            generated::wire::WireHapticsClient::new(HostServiceByteTransport::new(self.provider));
        let res = wire.selection();
        wire.into_inner().finish(res)
    }
}

/// Deterministic in-memory [`HostServiceHandler`] for [`SERVICE_HAPTICS`].
#[derive(Debug, Default)]
pub struct MemoryHaptics {
    log: Mutex<Vec<RecordedHaptic>>,
}

impl MemoryHaptics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn log(&self) -> Vec<RecordedHaptic> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl HapticsBackend for MemoryHaptics {
    fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedHaptic::Impact(style));
        Ok(())
    }

    fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedHaptic::Notification(kind));
        Ok(())
    }

    fn selection(&self) -> Result<(), ServiceError> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedHaptic::Selection);
        Ok(())
    }
}

impl HostServiceHandler for MemoryHaptics {
    fn service_id(&self) -> u32 {
        SERVICE_HAPTICS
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
        Some(pack_typed::<dyn HapticsBackend>(self))
    }
}
