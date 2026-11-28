//! Zero-allocation decoding and surgical [`ReactiveTraitStore`] dispatch for canonical
//! `SERVICE_WINDOW` inset push events (`KeyboardInsets`, `SafeAreaInsets`).

use nve_abi::codec::{ByteReader, NveDecode};
use nve_abi::{
    NveHostEventBatchRef, NveHostEventKind, NVE_EVENT_WINDOW_KEYBOARD_INSETS,
    NVE_EVENT_WINDOW_SAFE_AREA_INSETS, NVE_WINDOW_KEYBOARD_INSETS_BYTES,
    NVE_WINDOW_SAFE_AREA_INSETS_BYTES, SERVICE_WINDOW,
};
use nve_interop::traits::SafeAreaInsets;
use nve_tables::keyboard::KeyboardInsets;

use crate::traits::ReactiveTraitStore;

#[inline]
fn sanitize_inset(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

/// Decodes an 8-byte little-endian `NVE_EVENT_WINDOW_KEYBOARD_INSETS` payload into a sanitized
/// [`KeyboardInsets`] value (`None` when `payload.len() != 8`).
#[inline]
pub fn decode_keyboard_insets_payload(payload: &[u8]) -> Option<KeyboardInsets> {
    if payload.len() != NVE_WINDOW_KEYBOARD_INSETS_BYTES as usize {
        return None;
    }
    let mut reader = ByteReader::new(payload);
    let raw = KeyboardInsets::decode(&mut reader).ok()?;
    Some(KeyboardInsets::new(
        raw.height,
        raw.animation_duration_ms,
        raw.flags,
    ))
}

/// Decodes a 16-byte little-endian `NVE_EVENT_WINDOW_SAFE_AREA_INSETS` payload into a sanitized
/// [`SafeAreaInsets`] value (`None` when `payload.len() != 16`).
#[inline]
pub fn decode_safe_area_insets_payload(payload: &[u8]) -> Option<SafeAreaInsets> {
    if payload.len() != NVE_WINDOW_SAFE_AREA_INSETS_BYTES as usize {
        return None;
    }
    let mut reader = ByteReader::new(payload);
    let top = sanitize_inset(reader.read_f32().ok()?);
    let right = sanitize_inset(reader.read_f32().ok()?);
    let bottom = sanitize_inset(reader.read_f32().ok()?);
    let left = sanitize_inset(reader.read_f32().ok()?);
    Some(SafeAreaInsets::new(top, right, bottom, left))
}

/// Summary of scanning one canonical `NveHostEventBatch` for window-inset trait records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WindowTraitDispatch {
    /// `true` iff at least one window-inset trait value changed in `traits`.
    pub(crate) any_trait_changed: bool,
    /// `true` iff the batch contained any non-window-inset record requiring `FfiHostServices`.
    pub(crate) has_other_records: bool,
}

/// Scans `batch` with zero heap allocations, updating `traits` directly for canonical
/// `SERVICE_WINDOW` inset push records. Caller must execute inside `ScopeId::ROOT`.
pub(crate) fn apply_window_inset_records(
    batch: &[u8],
    traits: &ReactiveTraitStore,
) -> Option<WindowTraitDispatch> {
    let parsed = NveHostEventBatchRef::parse(batch).ok()?;
    let mut out = WindowTraitDispatch::default();
    for rec in parsed.iter() {
        if rec.kind == NveHostEventKind::Push && rec.service_id.raw() == SERVICE_WINDOW {
            match rec.method_or_event_or_channel {
                NVE_EVENT_WINDOW_KEYBOARD_INSETS => {
                    if let Some(kb) = decode_keyboard_insets_payload(rec.payload) {
                        out.any_trait_changed |= traits.set::<KeyboardInsets>(kb);
                    }
                    continue;
                }
                NVE_EVENT_WINDOW_SAFE_AREA_INSETS => {
                    if let Some(sa) = decode_safe_area_insets_payload(rec.payload) {
                        out.any_trait_changed |= traits.set::<SafeAreaInsets>(sa);
                    }
                    continue;
                }
                _ => {}
            }
        }
        out.has_other_records = true;
    }
    Some(out)
}
