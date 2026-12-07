//! Cross-platform tactile haptic feedback capability for **Native View Engine**.
//!
//! `nativeview-haptics` provides both **imperative** haptic playback (lock-free
//! [`ServiceSlots`](nativeview_host_services::ServiceSlots) dispatch, wire-free Direct-FFI C-ABI
//! [`DirectHapticsClient`] / [`NvModHapticsHostOps`], deterministic [`MemoryHaptics`], and opt-in
//! OS `NativeHaptics`) and **declarative** node haptics via a compact 1-word sparse [`Haptic`]
//! (`nv.haptic`) table dispatched pre-event with zero heap allocations.
//!
//! Most applications access haptics through the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate (`features = ["ui"]`), or depend on `nativeview-haptics` directly when building
//! custom hosts or platform adapters.
//!
//! ![Platform Host Capability Architecture](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Record and assert haptic triggers deterministically with [`MemoryHaptics`], or pack multi-trigger
//! declarative haptics into a single 4-byte [`HapticValue`]:
//!
//! ```rust
//! use nativeview_haptics::{
//!     HapticTrigger, HapticValue, HapticsBackend, ImpactStyle, MemoryHaptics, PressHaptic,
//!     RecordedHaptic,
//! };
//!
//! let haptics = MemoryHaptics::new();
//! PressHaptic::Impact(ImpactStyle::Medium).play_on(&haptics).expect("impact");
//! haptics.selection().expect("selection");
//!
//! assert_eq!(
//!     haptics.log(),
//!     vec![
//!         RecordedHaptic::Impact(ImpactStyle::Medium),
//!         RecordedHaptic::Selection,
//!     ],
//! );
//!
//! // Pack up to four interaction triggers into one 4-byte `nv.haptic` word:
//! let row = HapticValue::single(HapticTrigger::PressActivate, PressHaptic::Selection)
//!     .with_trigger(HapticTrigger::LongPress, Some(PressHaptic::LongPress));
//! assert_eq!(row.trigger(HapticTrigger::PressActivate), Some(PressHaptic::Selection));
//! assert_eq!(row.trigger(HapticTrigger::LongPress), Some(PressHaptic::LongPress));
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Enables |
//! | :--- | :---: | :--- |
//! | `spec` | Yes | C-ABI spec types, [`HapticsBackend`], [`DirectHapticsClient`], [`Haptic`] table, [`MemoryHaptics`] |
//! | `native` | No | OS-native `native::NativeHaptics` (macOS/iOS Core Haptics / AppKit, Windows `SimpleHapticsController`) |
//! | `runtime` | No | `press::HapticPressInterceptor` and `press::install_haptics_runtime` for `SurfaceRuntime` |
//! | `view` | No | Declarative `view_ext::NodeHapticExt` (`.haptic(...)`, `.haptic_on(...)`) for `nativeview-view` |
//!
//! ## Key Types
//!
//! - [`HapticsBackend`] / [`DirectHapticsClient`] — Core playback trait and Direct-FFI client (`NV_MOD_HAPTICS_SERVICE_ID`).
//! - [`MemoryHaptics`] / [`RecordedHaptic`] — Deterministic in-memory backend for headless tests.
//! - [`Haptic`] / [`HapticValue`] / [`PressHaptic`] / [`HapticTrigger`] — 1-word sparse declarative haptics table.
//! - [`dispatch_haptic_event`] — Zero-allocation pre-dispatch rule shared across all platform hosts.
//! - [`policy`] — Single-source web PWM vibration timing patterns (`HAPTICS_WEB_POLICY`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Single-source Android/Chromium web PWM vibration timing policy.
pub mod policy;
/// Zero-allocation declarative press haptic dispatch and optional runtime interceptor.
pub mod press;
/// Generated Direct-FFI hybrid specification (`NV_MOD_HAPTICS_SERVICE_ID = 0x0016`).
pub mod spec;
/// Declarative 1-word `nv.haptic` sparse node table and trigger bit-packing helpers.
pub mod table;
/// Native OS haptics backend (macOS/iOS AppKit/UIKit, Windows `SimpleHapticsController`).
#[cfg(feature = "native")]
pub mod native;
/// Ergonomic `nativeview-view` `.haptic(...)` modifiers and automatic surface interceptor.
#[cfg(feature = "view")]
pub mod view_ext;

use std::sync::Mutex;

pub use press::{dispatch_haptic_event, HAPTICS_INPUT_KINDS, HAPTICS_SCROLL_KINDS};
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

/// Wire method ID for [`HapticsBackend::impact`].
pub const METHOD_IMPACT: u32 = spec::NV_MOD_HAPTICS_METHOD_IMPACT;
/// Wire method ID for [`HapticsBackend::notification`].
pub const METHOD_NOTIFICATION: u32 = spec::NV_MOD_HAPTICS_METHOD_NOTIFICATION;
/// Wire method ID for [`HapticsBackend::selection`].
pub const METHOD_SELECTION: u32 = spec::NV_MOD_HAPTICS_METHOD_SELECTION;
/// Wire method ID for [`HapticsBackend::interaction`].
pub const METHOD_INTERACTION: u32 = spec::NV_MOD_HAPTICS_METHOD_INTERACTION;
/// Wire method ID for [`HapticsBackend::prepare`].
pub const METHOD_PREPARE: u32 = spec::NV_MOD_HAPTICS_METHOD_PREPARE;

/// Recorded haptic trigger captured by [`MemoryHaptics`] for test assertions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedHaptic {
    /// Impact pulse recorded by [`HapticsBackend::impact`].
    Impact(ImpactStyle),
    /// Notification pattern recorded by [`HapticsBackend::notification`].
    Notification(NotificationHaptic),
    /// Selection tick recorded by [`HapticsBackend::selection`].
    Selection,
    /// Semantic interaction pulse recorded by [`HapticsBackend::interaction`].
    Interaction(InteractionHaptic),
    /// Generator pre-warm recorded by [`HapticsBackend::prepare`].
    Prepare(HapticStyle),
}

impl ServiceSlot for HapticsService {
    const SLOT: ServiceSlotId = SLOT_HAPTICS;
}

/// Deterministic in-memory [`HapticsBackend`] for tests and headless environments.
///
/// # Examples
///
/// ```rust
/// use nativeview_haptics::{HapticsBackend, ImpactStyle, MemoryHaptics, RecordedHaptic};
///
/// let mem = MemoryHaptics::new();
/// mem.impact(ImpactStyle::Light).unwrap();
/// assert_eq!(mem.log(), vec![RecordedHaptic::Impact(ImpactStyle::Light)]);
/// mem.clear();
/// assert!(mem.log().is_empty());
/// ```
#[derive(Debug, Default)]
pub struct MemoryHaptics {
    log: Mutex<Vec<RecordedHaptic>>,
}

impl MemoryHaptics {
    /// Creates an empty in-memory haptics recorder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a cloned snapshot of all recorded haptic calls in invocation order.
    pub fn log(&self) -> Vec<RecordedHaptic> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Clears the recorded haptic history.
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

