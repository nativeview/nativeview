//! Browser `wasm32` leaf provider for `nve-haptics` (`NVE_MOD_HAPTICS_SERVICE_ID`) via
//! `navigator.vibrate`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_haptics::{HapticsBackend, ImpactStyle, NotificationHaptic};
use nve_host_services::ServiceError;

/// Static vibration pattern (in milliseconds) for selection tick feedback.
pub const SELECTION_PATTERN_MS: &[u32] = &[6];

/// Returns the static vibration duration pattern (in milliseconds) for an [`ImpactStyle`].
#[inline]
pub const fn impact_pattern_ms(style: ImpactStyle) -> &'static [u32] {
    match style {
        ImpactStyle::Soft => &[8],
        ImpactStyle::Light => &[10],
        ImpactStyle::Medium => &[20],
        ImpactStyle::Rigid => &[25],
        ImpactStyle::Heavy => &[35],
    }
}

/// Returns the static vibration duration pattern (in milliseconds) for a [`NotificationHaptic`].
#[inline]
pub const fn notification_pattern_ms(kind: NotificationHaptic) -> &'static [u32] {
    match kind {
        NotificationHaptic::Success => &[12, 40, 18],
        NotificationHaptic::Warning => &[20, 40, 20],
        NotificationHaptic::Error => &[30, 30, 30, 30, 40],
    }
}

/// Browser [`HapticsBackend`] for Direct-FFI and `ServiceSlots`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WebHaptics;

impl WebHaptics {
    pub const fn new() -> Self {
        Self
    }

    fn trigger_pattern(pattern: &[u32]) -> Result<(), ServiceError> {
        #[cfg(target_arch = "wasm32")]
        {
            if wasm_impl::vibrate(pattern) {
                Ok(())
            } else {
                Err(ServiceError::Unsupported)
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = pattern;
            Err(ServiceError::Unsupported)
        }
    }
}

impl HapticsBackend for WebHaptics {
    fn impact(&self, style: ImpactStyle) -> Result<(), ServiceError> {
        Self::trigger_pattern(impact_pattern_ms(style))
    }

    fn notification(&self, kind: NotificationHaptic) -> Result<(), ServiceError> {
        Self::trigger_pattern(notification_pattern_ms(kind))
    }

    fn selection(&self) -> Result<(), ServiceError> {
        Self::trigger_pattern(SELECTION_PATTERN_MS)
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_impl {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = "
export function nve_web_vibrate(pattern) {
  try {
    if (typeof navigator === 'undefined' || typeof navigator.vibrate !== 'function') return false;
    return Boolean(navigator.vibrate(Array.from(pattern)));
  } catch (_) {
    return false;
  }
}
")]
    extern "C" {
        fn nve_web_vibrate(pattern: &[u32]) -> bool;
    }

    pub(super) fn vibrate(pattern: &[u32]) -> bool {
        nve_web_vibrate(pattern)
    }
}
