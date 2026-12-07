//! Zero-allocation decoding and dispatch helpers for canonical `SERVICE_WINDOW` inset push
//! events (`KeyboardInsets`, `SafeAreaInsets`).

use nativeview_abi::codec::{ByteReader, NvDecode};
use nativeview_abi::{
    finite_non_neg_f32, NvHostEventBatchRef, NvHostEventKind, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_WINDOW_KEYBOARD_INSETS_BYTES,
    NV_WINDOW_SAFE_AREA_INSETS_BYTES, SERVICE_WINDOW,
};

use super::{KeyboardInsets, SafeAreaInsets};

/// Decodes an 8-byte little-endian `NV_EVENT_WINDOW_KEYBOARD_INSETS` payload into a sanitized
/// [`KeyboardInsets`] value (`None` when `payload.len() != 8`).
#[inline]
pub fn decode_keyboard_insets_payload(payload: &[u8]) -> Option<KeyboardInsets> {
    if payload.len() != NV_WINDOW_KEYBOARD_INSETS_BYTES as usize {
        return None;
    }
    let mut reader = ByteReader::new(payload);
    let raw = KeyboardInsets::decode(&mut reader).ok()?;
    Some(KeyboardInsets::new(
        raw.height,
        raw.animation_duration_ms.0,
        raw.flags,
    ))
}

/// Decodes a 16-byte little-endian `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload into a sanitized
/// [`SafeAreaInsets`] value (`None` when `payload.len() != 16`).
#[inline]
pub fn decode_safe_area_insets_payload(payload: &[u8]) -> Option<SafeAreaInsets> {
    if payload.len() != NV_WINDOW_SAFE_AREA_INSETS_BYTES as usize {
        return None;
    }
    let mut reader = ByteReader::new(payload);
    let top = finite_non_neg_f32(reader.read_f32().ok()?);
    let right = finite_non_neg_f32(reader.read_f32().ok()?);
    let bottom = finite_non_neg_f32(reader.read_f32().ok()?);
    let left = finite_non_neg_f32(reader.read_f32().ok()?);
    Some(SafeAreaInsets::new(top, right, bottom, left))
}

/// Summary of scanning one canonical `NvHostEventBatch` for window-inset trait records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowTraitDispatch {
    /// `true` iff at least one window-inset trait value changed in the target trait store.
    pub any_trait_changed: bool,
    /// `true` iff the batch contained any non-window-inset record requiring host-services routing.
    pub has_other_records: bool,
}

/// Target store receiving decoded `SERVICE_WINDOW` inset updates (`KeyboardInsets`, `SafeAreaInsets`).
pub trait WindowInsetSink {
    /// Applies updated [`KeyboardInsets`], returning `true` if the stored value changed.
    fn set_keyboard_insets(&self, insets: KeyboardInsets) -> bool;
    /// Applies updated [`SafeAreaInsets`], returning `true` if the stored value changed.
    fn set_safe_area_insets(&self, insets: SafeAreaInsets) -> bool;
}

/// Scans `batch` with zero heap allocations, forwarding canonical `SERVICE_WINDOW` inset push
/// records (`KeyboardInsets`, `SafeAreaInsets`) into `sink`.
pub fn dispatch_window_inset_records(
    batch: &[u8],
    sink: &impl WindowInsetSink,
) -> Option<WindowTraitDispatch> {
    let parsed = NvHostEventBatchRef::parse(batch).ok()?;
    let mut out = WindowTraitDispatch::default();
    for rec in parsed.iter() {
        if rec.kind == NvHostEventKind::Push && rec.service_id.raw() == SERVICE_WINDOW {
            match rec.method_or_event_or_channel {
                NV_EVENT_WINDOW_KEYBOARD_INSETS => {
                    if let Some(kb) = decode_keyboard_insets_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_keyboard_insets(kb);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_SAFE_AREA_INSETS => {
                    if let Some(sa) = decode_safe_area_insets_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_safe_area_insets(sa);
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
