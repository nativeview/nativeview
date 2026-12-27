//! Cross-platform tactile haptic feedback for **Native View Engine**.
//!
//! `nativeview-haptics` provides declarative node haptics (`NodeHapticExt` / [`Haptic`]) that fire
//! pre-dispatch with zero steady-state allocations, imperative playback and batching
//! ([`HapticsBackend`] / [`DirectHapticsClient`] / [`HapticsBatch`]), and deterministic in-memory
//! recording ([`MemoryHaptics`]) for headless tests.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_haptics::{
//!     HapticsBackend, ImpactStyle, MemoryHaptics, NotificationHaptic, RecordedHaptic,
//! };
//!
//! let haptics = MemoryHaptics::new();
//! haptics.impact(ImpactStyle::Medium).expect("impact");
//! haptics.notification(NotificationHaptic::Success).expect("notification");
//! haptics.selection().expect("selection");
//!
//! assert_eq!(
//!     haptics.log(),
//!     vec![
//!         RecordedHaptic::Impact(ImpactStyle::Medium),
//!         RecordedHaptic::Notification(NotificationHaptic::Success),
//!         RecordedHaptic::Selection,
//!     ],
//! );
//! ```
//!
//! ## Platforms
//!
//! - **iOS / macOS / watchOS:** `UIFeedbackGenerator` (iOS), `NSHapticFeedbackManager` (macOS Force Touch), and `WKInterfaceDevice` (watchOS).
//! - **Android & Jetpack Compose:** `LocalHapticFeedback`, `View.performHapticFeedback` (no `VIBRATE` permission required), and `VibratorManager` / `Vibrator` fallback.
//! - **Windows:** `Windows.Devices.Haptics.SimpleHapticsController` (haptic touchpads and Windows Ink pens).
//! - **Web:** `navigator.vibrate` PWM patterns on Android/Chromium, plus a lazy `<input type="checkbox" switch>` trusted-tap overlay on iOS 17.4+ Safari (`nativeview-haptics-web`).
//! - **Linux:** Returns [`NvModStatus::Unsupported`] honestly; declarative triggers swallow it silently.
//! - **Headless / Tests:** [`MemoryHaptics`] records all triggers on every target.
//!
//! ## Feature Flags
//!
//! | Feature | Default | Enables |
//! | :--- | :---: | :--- |
//! | `spec` | Yes | [`HapticsBackend`], [`DirectHapticsClient`], [`HapticsBatch`], [`Haptic`] table, [`MemoryHaptics`] |
//! | `view` | No | `NodeHapticExt` (`.haptic`, `.haptic_on`, `.haptic_down`, `.haptic_long_press`, `.haptic_snap`) and automatic `ReactiveSurface` pre-dispatch |
//! | `runtime` | No | `HapticPressInterceptor` and `install_haptics_runtime` for `SurfaceRuntime` |
//! | `native` | No | `NativeHaptics` OS backend (keep disabled in dynamically loaded app crates) |
//!
//! ## Guides
//!
//! See the colocated guides in `packages/modules/haptics/docs/`:
//! - [Overview](https://nativeview.org/docs/modules/haptics)
//! - [Getting Started](https://nativeview.org/docs/modules/haptics/getting-started)
//! - [Testing & Platform Behavior](https://nativeview.org/docs/modules/haptics/testing-and-platforms)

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
/// Opt-in NativeView DevTools haptics recorder/simulator plugin (`devtools` feature).
#[cfg(feature = "devtools")]
pub mod devtools;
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
pub use view_ext::{
    haptic_modifier, opt_press_haptic_modifier, press_haptic_modifier, use_haptics, HapticModifier,
    NodeHapticExt, ViewHaptics,
};
use nativeview_abi::{BatchError, NvModStatus};
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_HAPTICS};

#[cfg(feature = "native")]
pub use native::NativeHaptics;
#[cfg(feature = "devtools")]
pub use devtools::{HAPTICS_PLUGIN_ID, haptics_devtools_plugin, register_haptics_devtools};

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

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

