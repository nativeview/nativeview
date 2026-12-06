//! Tactile haptic feedback capability (`NV_MOD_HAPTICS_SERVICE_ID`) backed by
//! `src/spec.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nativeview_host_services::ServiceSlots) dispatch
//! (`SLOT_HAPTICS`), wire-free Direct-First C-ABI ops ([`NvModHapticsHostOps`] /
//! [`DirectHapticsClient`]), deterministic [`MemoryHaptics`], and opt-in OS `NativeHaptics`
//! (behind feature `native`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod policy;
pub mod press;
pub mod spec;
pub mod table;
#[cfg(feature = "native")]
pub mod native;
#[cfg(feature = "view")]
pub mod view_ext;

use std::sync::Mutex;

pub use press::{dispatch_haptic_event, HAPTICS_INPUT_KINDS};
#[cfg(feature = "runtime")]
pub use press::{install_haptics_runtime, HapticPressInterceptor};
pub use spec::{
    box_haptics_host_ops, default_execute_haptics_batch, DirectHapticsClient, HapticStyle,
    HapticsBackend, HapticsBatch, HapticsBatchIter, HapticsBatchOpRef, HapticsContract,
    HapticsProvider, HapticsService, ImpactStyle, InteractionHaptic, NotificationHaptic,
    NvModHapticsHostOps, NV_MOD_HAPTICS_SCHEMA_HASH, NV_MOD_HAPTICS_SERVICE_ID,
};
pub use table::{
    node_haptic_for, node_haptic_packed, pack_haptic_trigger, unpack_haptic_trigger, Haptic,
    HapticMut, HapticRef, HapticTrigger, HapticValue, PressHaptic, PressPhase,
};
#[cfg(feature = "view")]
pub use view_ext::{haptic_modifier, press_haptic_modifier, HapticModifier, NodeHapticExt};
use nativeview_abi::{BatchError, NvModStatus};
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_HAPTICS};

#[cfg(feature = "native")]
pub use native::NativeHaptics;

pub const METHOD_IMPACT: u32 = spec::NV_MOD_HAPTICS_METHOD_IMPACT;
pub const METHOD_NOTIFICATION: u32 = spec::NV_MOD_HAPTICS_METHOD_NOTIFICATION;
pub const METHOD_SELECTION: u32 = spec::NV_MOD_HAPTICS_METHOD_SELECTION;
pub const METHOD_INTERACTION: u32 = spec::NV_MOD_HAPTICS_METHOD_INTERACTION;
pub const METHOD_PREPARE: u32 = spec::NV_MOD_HAPTICS_METHOD_PREPARE;

/// Recorded haptic trigger captured by [`MemoryHaptics`] for test assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedHaptic {
    Impact(ImpactStyle),
    Notification(NotificationHaptic),
    Selection,
    Interaction(InteractionHaptic),
    Prepare(HapticStyle),
}

impl ServiceSlot for HapticsService {
    const SLOT: ServiceSlotId = SLOT_HAPTICS;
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

    pub fn clear(&self) {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl HapticsBackend for MemoryHaptics {
    fn impact(&self, style: ImpactStyle) -> Result<(), NvModStatus> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedHaptic::Impact(style));
        Ok(())
    }

    fn notification(&self, kind: NotificationHaptic) -> Result<(), NvModStatus> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedHaptic::Notification(kind));
        Ok(())
    }

    fn selection(&self) -> Result<(), NvModStatus> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedHaptic::Selection);
        Ok(())
    }

    fn interaction(&self, kind: InteractionHaptic) -> Result<(), NvModStatus> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedHaptic::Interaction(kind));
        Ok(())
    }

    fn prepare(&self, style: HapticStyle) -> Result<(), NvModStatus> {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedHaptic::Prepare(style));
        Ok(())
    }

    fn execute_batch(&self, cmds: &[u8]) -> Result<(), BatchError<NvModStatus>> {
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
                HapticsBatchOpRef::Interaction { kind } => {
                    log.push(RecordedHaptic::Interaction(kind));
                }
                HapticsBatchOpRef::Prepare { style } => log.push(RecordedHaptic::Prepare(style)),
            }
            Ok(())
        })
    }
}

