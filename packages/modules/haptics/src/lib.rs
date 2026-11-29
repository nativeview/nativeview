//! Tactile haptic feedback capability (`NVE_MOD_HAPTICS_SERVICE_ID`) backed by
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

use std::sync::{Arc, Mutex};

pub use generated::{
    box_haptics_host_ops, default_execute_haptics_batch, DirectHapticsClient, HapticsBatch,
    HapticsBatchIter, HapticsBatchOpRef, ImpactStyle, NotificationHaptic, NveModHapticsHostOps,
    NVE_MOD_HAPTICS_SCHEMA_HASH, NVE_MOD_HAPTICS_SERVICE_ID,
};
use nve_abi::{BatchError, NveModStatus, OwnedHostOps};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_HAPTICS};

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

/// Direct typed in-process backend for tactile haptic feedback.
pub trait HapticsBackend: Send + Sync {
    fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError>;
    fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError>;
    fn selection(&self) -> Result<(), ServiceError>;

    /// Executes a framed `HapticsBatch` command buffer fail-fast (override to amortize locks/JNI).
    fn execute_batch(&self, cmds: &[u8]) -> Result<(), BatchError<ServiceError>> {
        let iter = HapticsBatchIter::parse(cmds).map_err(BatchError::protocol)?;
        iter.try_for_each_exact(|_idx, op| match op {
            HapticsBatchOpRef::Impact { style } => self.impact(style),
            HapticsBatchOpRef::Notification { kind } => self.notification(kind),
            HapticsBatchOpRef::Selection => self.selection(),
        })
    }
}

impl ServiceSlot for dyn HapticsBackend {
    const SLOT: ServiceSlotId = SLOT_HAPTICS;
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

    #[inline]
    fn execute_batch(&self, cmds: &[u8]) -> Result<(), BatchError<NveModStatus>> {
        self.0
            .execute_batch(cmds)
            .map_err(|e| e.map_op_err(NveModStatus::from))
    }
}

/// Boxes any [`HapticsBackend`] into a Direct-First C-ABI [`NveModHapticsHostOps`] table.
pub fn box_haptics_backend_host_ops<B: HapticsBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModHapticsHostOps> {
    box_haptics_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

/// Deterministic in-memory [`HapticsBackend`] for tests and headless environments.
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

    fn execute_batch(&self, cmds: &[u8]) -> Result<(), BatchError<ServiceError>> {
        let iter = HapticsBatchIter::parse(cmds).map_err(BatchError::protocol)?;
        if iter.remaining_ops() == 0 {
            return iter.finish().map_err(BatchError::protocol);
        }
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.reserve(iter.remaining_ops() as usize);
        iter.try_for_each_exact(|_idx, op| {
            match op {
                HapticsBatchOpRef::Impact { style } => log.push(RecordedHaptic::Impact(style)),
                HapticsBatchOpRef::Notification { kind } => {
                    log.push(RecordedHaptic::Notification(kind));
                }
                HapticsBatchOpRef::Selection => log.push(RecordedHaptic::Selection),
            }
            Ok(())
        })
    }
}

