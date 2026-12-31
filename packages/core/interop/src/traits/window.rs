//! Decoding and dispatch of canonical `SERVICE_WINDOW` push events: insets (`KeyboardInsets`,
//! `SafeAreaInsets`, zero allocations), the host environment (`HostToolkit`,
//! `RealizedTables`), the OS reduced-motion preference (`ReducedMotion`) and the primary pointer
//! (`PointerKind`).

use nativeview_abi::codec::{ByteReader, NvDecode};
use nativeview_abi::{
    finite_non_neg_f32, ColorScheme, DisplayCornerRadii, DisplayCutout, HostEnvironmentRef,
    NvHostEventBatchRef, NvHostEventKind, NV_EVENT_WINDOW_COLOR_SCHEME,
    NV_EVENT_WINDOW_DISPLAY_CORNERS, NV_EVENT_WINDOW_DISPLAY_CUTOUT, NV_EVENT_WINDOW_HIGH_CONTRAST,
    NV_EVENT_WINDOW_HOST_ENVIRONMENT, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_POINTER_KIND, NV_EVENT_WINDOW_PRINTING, NV_EVENT_WINDOW_REDUCED_MOTION,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_EVENT_WINDOW_TEXT_SCALE, NV_WINDOW_COLOR_SCHEME_BYTES,
    NV_WINDOW_HIGH_CONTRAST_BYTES, NV_WINDOW_KEYBOARD_INSETS_BYTES, NV_WINDOW_POINTER_KIND_BYTES,
    NV_WINDOW_PRINTING_BYTES, NV_WINDOW_REDUCED_MOTION_BYTES, NV_WINDOW_SAFE_AREA_INSETS_BYTES,
    NV_WINDOW_TEXT_SCALE_BYTES, SERVICE_WINDOW,
};

use super::{HostToolkit, KeyboardInsets, PointerKind, RealizedTables, SafeAreaInsets, TextScale};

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

/// Decodes an `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload (`None` when malformed or the toolkit
/// is unknown).
pub fn decode_host_environment_payload(payload: &[u8]) -> Option<(HostToolkit, RealizedTables)> {
    let env = HostEnvironmentRef::parse(payload)?;
    let toolkit = u8::try_from(env.host_toolkit).ok().and_then(HostToolkit::try_from_u8)?;
    Some((toolkit, RealizedTables::from_keys(env.table_keys())))
}

/// Decodes a 4-byte little-endian `NV_EVENT_WINDOW_REDUCED_MOTION` payload (`None` when
/// `payload.len() != 4`).
#[inline]
pub fn decode_reduced_motion_payload(payload: &[u8]) -> Option<bool> {
    let bytes = <[u8; NV_WINDOW_REDUCED_MOTION_BYTES as usize]>::try_from(payload).ok()?;
    Some(u32::from_le_bytes(bytes) != 0)
}

/// Decodes a 4-byte little-endian `NV_EVENT_WINDOW_POINTER_KIND` payload (`None` when malformed or
/// the kind is unknown).
#[inline]
pub fn decode_pointer_kind_payload(payload: &[u8]) -> Option<PointerKind> {
    let bytes = <[u8; NV_WINDOW_POINTER_KIND_BYTES as usize]>::try_from(payload).ok()?;
    PointerKind::try_from_u8(u8::try_from(u32::from_le_bytes(bytes)).ok()?)
}

/// Decodes a canonical `NV_EVENT_WINDOW_DISPLAY_CUTOUT` payload (`20 + rect_count * 24` bytes,
/// zero heap allocations) into a sanitized [`DisplayCutout`].
#[inline]
pub fn decode_display_cutout_payload(payload: &[u8]) -> Option<DisplayCutout> {
    DisplayCutout::decode_le(payload)
}

/// Decodes a canonical 20-byte little-endian `NV_EVENT_WINDOW_DISPLAY_CORNERS` payload
/// (`None` when `payload.len() != 20` or `continuous > 1`) into a sanitized
/// [`DisplayCornerRadii`].
#[inline]
pub fn decode_display_corners_payload(payload: &[u8]) -> Option<DisplayCornerRadii> {
    DisplayCornerRadii::try_from_le_bytes(payload)
}

/// Decodes a 4-byte little-endian `NV_EVENT_WINDOW_COLOR_SCHEME` payload (`1 = Light`, `2 = Dark`;
/// `None` when malformed or unknown).
#[inline]
pub fn decode_color_scheme_payload(payload: &[u8]) -> Option<ColorScheme> {
    let bytes = <[u8; NV_WINDOW_COLOR_SCHEME_BYTES as usize]>::try_from(payload).ok()?;
    ColorScheme::try_from_u8(u8::try_from(u32::from_le_bytes(bytes)).ok()?)
}

/// Decodes a 4-byte little-endian `NV_EVENT_WINDOW_HIGH_CONTRAST` payload (`None` when
/// `payload.len() != 4`).
#[inline]
pub fn decode_high_contrast_payload(payload: &[u8]) -> Option<bool> {
    let bytes = <[u8; NV_WINDOW_HIGH_CONTRAST_BYTES as usize]>::try_from(payload).ok()?;
    Some(u32::from_le_bytes(bytes) != 0)
}

/// Decodes a 4-byte little-endian `NV_EVENT_WINDOW_PRINTING` payload (`None` when
/// `payload.len() != 4`).
#[inline]
pub fn decode_printing_payload(payload: &[u8]) -> Option<bool> {
    let bytes = <[u8; NV_WINDOW_PRINTING_BYTES as usize]>::try_from(payload).ok()?;
    Some(u32::from_le_bytes(bytes) != 0)
}

/// Decodes a 4-byte little-endian `NV_EVENT_WINDOW_TEXT_SCALE` payload into a sanitized `[0.5, 3.5]`
/// multiplier (`None` when `payload.len() != 4` or non-finite / non-positive).
#[inline]
pub fn decode_text_scale_payload(payload: &[u8]) -> Option<f32> {
    let bytes = <[u8; NV_WINDOW_TEXT_SCALE_BYTES as usize]>::try_from(payload).ok()?;
    let raw = f32::from_le_bytes(bytes);
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    Some(TextScale::sanitize(raw))
}

/// Summary of scanning one canonical `NvHostEventBatch` for window trait records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowTraitDispatch {
    /// `true` iff at least one window trait value changed in the target trait store.
    pub any_trait_changed: bool,
    /// `true` iff the batch contained any non-window record requiring host-services routing.
    pub has_other_records: bool,
}

/// Target store receiving decoded `SERVICE_WINDOW` updates.
pub trait WindowEventSink {
    /// Applies updated [`KeyboardInsets`], returning `true` if the stored value changed.
    fn set_keyboard_insets(&self, insets: KeyboardInsets) -> bool;
    /// Applies updated [`SafeAreaInsets`], returning `true` if the stored value changed.
    fn set_safe_area_insets(&self, insets: SafeAreaInsets) -> bool;
    /// Applies the host's toolkit and realized tables together, returning `true` if either changed.
    fn set_host_environment(&self, toolkit: HostToolkit, tables: RealizedTables) -> bool;
    /// Applies the OS reduced-motion preference, returning `true` if the stored value changed.
    fn set_reduced_motion(&self, reduced: bool) -> bool;
    /// Applies the kind of the primary pointer, returning `true` if the stored value changed.
    fn set_pointer_kind(&self, kind: PointerKind) -> bool;
    /// Applies updated hardware [`DisplayCutout`] geometry, returning `true` if it changed.
    fn set_display_cutout(&self, cutout: DisplayCutout) -> bool;
    /// Applies updated hardware [`DisplayCornerRadii`], returning `true` if it changed.
    fn set_display_corners(&self, corners: DisplayCornerRadii) -> bool;
    /// Applies the host [`ColorScheme`] (`Light` / `Dark`), returning `true` if it changed.
    fn set_color_scheme(&self, _scheme: ColorScheme) -> bool {
        false
    }
    /// Applies the host high-contrast preference, returning `true` if it changed.
    fn set_high_contrast(&self, _high_contrast: bool) -> bool {
        false
    }
    /// Applies whether the host is rendering for print, returning `true` if it changed.
    fn set_printing(&self, _printing: bool) -> bool {
        false
    }
    /// Applies the host OS dynamic text scale factor, returning `true` if it changed.
    fn set_text_scale(&self, _scale: f32) -> bool {
        false
    }
}

/// Scans `batch`, forwarding canonical `SERVICE_WINDOW` push records into `sink` (zero heap
/// allocations except the realized-table set of a host-environment record).
pub fn dispatch_window_records(
    batch: &[u8],
    sink: &impl WindowEventSink,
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
                NV_EVENT_WINDOW_HOST_ENVIRONMENT => {
                    if let Some((toolkit, tables)) = decode_host_environment_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_host_environment(toolkit, tables);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_REDUCED_MOTION => {
                    if let Some(reduced) = decode_reduced_motion_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_reduced_motion(reduced);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_POINTER_KIND => {
                    if let Some(kind) = decode_pointer_kind_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_pointer_kind(kind);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_DISPLAY_CUTOUT => {
                    if let Some(cutout) = decode_display_cutout_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_display_cutout(cutout);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_DISPLAY_CORNERS => {
                    if let Some(corners) = decode_display_corners_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_display_corners(corners);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_COLOR_SCHEME => {
                    if let Some(scheme) = decode_color_scheme_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_color_scheme(scheme);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_HIGH_CONTRAST => {
                    if let Some(high_contrast) = decode_high_contrast_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_high_contrast(high_contrast);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_PRINTING => {
                    if let Some(printing) = decode_printing_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_printing(printing);
                    }
                    continue;
                }
                NV_EVENT_WINDOW_TEXT_SCALE => {
                    if let Some(scale) = decode_text_scale_payload(rec.payload) {
                        out.any_trait_changed |= sink.set_text_scale(scale);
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
