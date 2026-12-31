//! Zero-allocation coalescing latch for canonical `SERVICE_WINDOW` state push events
//! (`NV_EVENT_WINDOW_KEYBOARD_INSETS`, `NV_EVENT_WINDOW_SAFE_AREA_INSETS`,
//! `NV_EVENT_WINDOW_HOST_ENVIRONMENT`, `NV_EVENT_WINDOW_REDUCED_MOTION`,
//! `NV_EVENT_WINDOW_DISPLAY_CUTOUT`, `NV_EVENT_WINDOW_POINTER_KIND`,
//! `NV_EVENT_WINDOW_DISPLAY_CORNERS`).
//!
//! The window state a host reports is a latest-wins value, not a stream: the latch keeps the
//! last valid record of each kind (bit-identical dedup, latest-wins coalescing under 120 Hz
//! keyboard drags, zero heap allocations on the hot path) and re-arms it for whoever needs the
//! current state again. The runtime re-arms it when an app attaches (cold start or Tier-2
//! `cdylib` hot reload) so tick 0 sees current insets and the host environment (toolkit and
//! realized tables); a paired thin client re-arms it when a pairing session starts, and the
//! paired server when it reloads its app.
//!
//! Every inset a host pushes passes here, so this is also the only place that cleans one (NaN,
//! infinite and negative edges, a visible keyboard of height zero, unknown flags) and the only one
//! that turns an `NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT` into the `DisplayCutout` apps read.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::appearance::ColorScheme;
use crate::display_corners::DisplayCornerRadii;
use crate::display_cutout::{DisplayCutout, NvDisplayCutoutReport};
use crate::keyboard::KeyboardInsets;
use crate::safe_area::SafeAreaInsets;
use super::batch::{NvHostEventBatchBuilder, NvHostEventBatchRef, NvHostEventKind};
use super::{
    HostEnvironmentRef, NV_EVENT_WINDOW_COLOR_SCHEME, NV_EVENT_WINDOW_DISPLAY_CORNERS,
    NV_EVENT_WINDOW_DISPLAY_CUTOUT, NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT,
    NV_EVENT_WINDOW_HIGH_CONTRAST, NV_EVENT_WINDOW_HOST_ENVIRONMENT,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_POINTER_KIND, NV_EVENT_WINDOW_PRINTING,
    NV_EVENT_WINDOW_REDUCED_MOTION, NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_EVENT_WINDOW_TEXT_SCALE,
    NV_HOST_ENVIRONMENT_HEADER_BYTES, NV_HOST_ENVIRONMENT_MAX_TABLES,
    NV_WINDOW_COLOR_SCHEME_BYTES, NV_WINDOW_HIGH_CONTRAST_BYTES, NV_WINDOW_KEYBOARD_INSETS_BYTES,
    NV_WINDOW_POINTER_KIND_BYTES, NV_WINDOW_PRINTING_BYTES, NV_WINDOW_REDUCED_MOTION_BYTES,
    NV_WINDOW_SAFE_AREA_INSETS_BYTES, NV_WINDOW_TEXT_SCALE_BYTES, SERVICE_WINDOW,
};

const KEYBOARD_LEN: usize = NV_WINDOW_KEYBOARD_INSETS_BYTES as usize;
const SAFE_AREA_LEN: usize = NV_WINDOW_SAFE_AREA_INSETS_BYTES as usize;
const REDUCED_MOTION_LEN: usize = NV_WINDOW_REDUCED_MOTION_BYTES as usize;
const POINTER_KIND_LEN: usize = NV_WINDOW_POINTER_KIND_BYTES as usize;
const COLOR_SCHEME_LEN: usize = NV_WINDOW_COLOR_SCHEME_BYTES as usize;
const HIGH_CONTRAST_LEN: usize = NV_WINDOW_HIGH_CONTRAST_BYTES as usize;
const PRINTING_LEN: usize = NV_WINDOW_PRINTING_BYTES as usize;
const TEXT_SCALE_LEN: usize = NV_WINDOW_TEXT_SCALE_BYTES as usize;

/// Canonicalizes a host-reported text scale multiplier into `[0.5, 3.5]`, rejecting non-finite or
/// non-positive readings so an uninitialized host sample never overwrites a valid scale.
#[inline]
const fn sanitize_text_scale(scale: f32) -> Option<f32> {
    if !scale.is_finite() || scale <= 0.0 {
        None
    } else if scale < 0.5 {
        Some(0.5)
    } else if scale > 3.5 {
        Some(3.5)
    } else {
        Some(scale)
    }
}
const HOST_ENV_MAX_LEN: usize =
    NV_HOST_ENVIRONMENT_HEADER_BYTES as usize + NV_HOST_ENVIRONMENT_MAX_TABLES as usize * 8;

/// Inline copy of the latest valid `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload.
/// Boxed on the first push only; later pushes overwrite it in place.
struct HostEnvPayload {
    bytes: [u8; HOST_ENV_MAX_LEN],
    len: usize,
}

impl HostEnvPayload {
    #[inline]
    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

fn write_safe_area(builder: &mut NvHostEventBatchBuilder, v: SafeAreaInsets) -> bool {
    builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &v.to_le_bytes()).is_ok()
}

fn write_keyboard(builder: &mut NvHostEventBatchBuilder, v: KeyboardInsets) -> bool {
    builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &v.to_le_bytes()).is_ok()
}

fn write_display_cutout(builder: &mut NvHostEventBatchBuilder, v: DisplayCutout) -> bool {
    let (bytes, len) = v.to_le_bytes();
    builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, &bytes[..len]).is_ok()
}

fn write_display_corners(builder: &mut NvHostEventBatchBuilder, v: DisplayCornerRadii) -> bool {
    builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CORNERS, &v.to_le_bytes()).is_ok()
}

/// Result of offering a host push event to [`WindowStateLatch::try_intercept`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatchIntercept {
    /// Not a latched window inset event; caller must enqueue normally in `CompletionSink`.
    PassThrough,
    /// Latched value changed; caller must mark `has_queued` and wake `WakeBridge`.
    Updated,
    /// Bit-identical to the currently latched value (no-op, no wake).
    Unchanged,
    /// Reserved window inset event ID with an invalid payload length (dropped without allocating).
    IgnoredInvalid,
}

struct LatchState {
    keyboard: Option<KeyboardInsets>,
    keyboard_dirty: bool,
    safe_area: Option<SafeAreaInsets>,
    safe_area_dirty: bool,
    host_env: Option<Box<HostEnvPayload>>,
    host_env_dirty: bool,
    reduced_motion: Option<[u8; REDUCED_MOTION_LEN]>,
    reduced_motion_dirty: bool,
    pointer_kind: Option<[u8; POINTER_KIND_LEN]>,
    pointer_kind_dirty: bool,
    display_cutout: Option<DisplayCutout>,
    display_cutout_dirty: bool,
    display_corners: Option<DisplayCornerRadii>,
    display_corners_dirty: bool,
    color_scheme: Option<[u8; COLOR_SCHEME_LEN]>,
    color_scheme_dirty: bool,
    high_contrast: Option<[u8; HIGH_CONTRAST_LEN]>,
    high_contrast_dirty: bool,
    printing: Option<[u8; PRINTING_LEN]>,
    printing_dirty: bool,
    text_scale: Option<[u8; TEXT_SCALE_LEN]>,
    text_scale_dirty: bool,
}

/// Latest-wins latch of the `SERVICE_WINDOW` state a host reported (see the module docs).
/// Thread-safe: hosts push from any thread, the owner drains on its own.
pub struct WindowStateLatch {
    has_dirty: AtomicBool,
    state: Mutex<LatchState>,
}

impl Default for WindowStateLatch {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowStateLatch {
    /// An empty latch (its mutex storage primed so hot-path pushes never allocate it lazily).
    pub fn new() -> Self {
        let state = Mutex::new(LatchState {
            keyboard: None,
            keyboard_dirty: false,
            safe_area: None,
            safe_area_dirty: false,
            host_env: None,
            host_env_dirty: false,
            reduced_motion: None,
            reduced_motion_dirty: false,
            pointer_kind: None,
            pointer_kind_dirty: false,
            display_cutout: None,
            display_cutout_dirty: false,
            display_corners: None,
            display_corners_dirty: false,
            color_scheme: None,
            color_scheme_dirty: false,
            high_contrast: None,
            high_contrast_dirty: false,
            printing: None,
            printing_dirty: false,
            text_scale: None,
            text_scale_dirty: false,
        });
        // Prime OS mutex storage eagerly so 120 Hz hot-path pushes never lazily allocate.
        drop(state.lock());
        Self {
            has_dirty: AtomicBool::new(false),
            state,
        }
    }

    /// Latches one `SERVICE_WINDOW` state record (`KEYBOARD_INSETS`, `SAFE_AREA_INSETS`,
    /// `HOST_ENVIRONMENT`, `REDUCED_MOTION`, `DISPLAY_CUTOUT`, `POINTER_KIND`) with 0 allocs after the first host environment;
    /// [`LatchIntercept::PassThrough`] for every other record.
    pub fn try_intercept(
        &self,
        service_id: u32,
        event_id: u32,
        payload: &[u8],
    ) -> LatchIntercept {
        if service_id != SERVICE_WINDOW {
            return LatchIntercept::PassThrough;
        }
        match event_id {
            NV_EVENT_WINDOW_KEYBOARD_INSETS => {
                let Ok(raw) = <[u8; KEYBOARD_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let next = KeyboardInsets::from_le_bytes(raw);
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.keyboard.is_some_and(|prev| prev.settles_into(next)) {
                    return LatchIntercept::Unchanged;
                }
                g.keyboard = Some(next);
                g.keyboard_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_SAFE_AREA_INSETS => {
                let Ok(bytes) = <[u8; SAFE_AREA_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let next = SafeAreaInsets::from_le_bytes(bytes);
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.safe_area == Some(next) {
                    return LatchIntercept::Unchanged;
                }
                g.safe_area = Some(next);
                g.safe_area_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_HOST_ENVIRONMENT => {
                if HostEnvironmentRef::parse(payload).is_none() {
                    return LatchIntercept::IgnoredInvalid;
                }
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.host_env.as_ref().is_some_and(|p| p.as_slice() == payload) {
                    return LatchIntercept::Unchanged;
                }
                let slot = g.host_env.get_or_insert_with(|| {
                    Box::new(HostEnvPayload { bytes: [0; HOST_ENV_MAX_LEN], len: 0 })
                });
                slot.bytes[..payload.len()].copy_from_slice(payload);
                slot.len = payload.len();
                g.host_env_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_REDUCED_MOTION => {
                let Ok(bytes) = <[u8; REDUCED_MOTION_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let bytes = u32::from(u32::from_le_bytes(bytes) != 0).to_le_bytes();
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.reduced_motion == Some(bytes) {
                    return LatchIntercept::Unchanged;
                }
                g.reduced_motion = Some(bytes);
                g.reduced_motion_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_POINTER_KIND => {
                let Ok(bytes) = <[u8; POINTER_KIND_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.pointer_kind == Some(bytes) {
                    return LatchIntercept::Unchanged;
                }
                g.pointer_kind = Some(bytes);
                g.pointer_kind_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_DISPLAY_CUTOUT | NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT => {
                let next = if event_id == NV_EVENT_WINDOW_DISPLAY_CUTOUT {
                    DisplayCutout::decode_le(payload)
                } else {
                    NvDisplayCutoutReport::decode_le(payload).map(|r| DisplayCutout::from_report(&r))
                };
                let Some(next) = next else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.display_cutout == Some(next) {
                    return LatchIntercept::Unchanged;
                }
                g.display_cutout = Some(next);
                g.display_cutout_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_DISPLAY_CORNERS => {
                let Some(next) = DisplayCornerRadii::try_from_le_bytes(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.display_corners == Some(next) {
                    return LatchIntercept::Unchanged;
                }
                g.display_corners = Some(next);
                g.display_corners_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_COLOR_SCHEME => {
                let Ok(raw) = <[u8; COLOR_SCHEME_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let Some(scheme) = u8::try_from(u32::from_le_bytes(raw))
                    .ok()
                    .and_then(ColorScheme::try_from_u8)
                else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let bytes = u32::from(scheme as u8).to_le_bytes();
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.color_scheme == Some(bytes) {
                    return LatchIntercept::Unchanged;
                }
                g.color_scheme = Some(bytes);
                g.color_scheme_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_HIGH_CONTRAST => {
                let Ok(raw) = <[u8; HIGH_CONTRAST_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let bytes = u32::from(u32::from_le_bytes(raw) != 0).to_le_bytes();
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.high_contrast == Some(bytes) {
                    return LatchIntercept::Unchanged;
                }
                g.high_contrast = Some(bytes);
                g.high_contrast_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_PRINTING => {
                let Ok(raw) = <[u8; PRINTING_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let bytes = u32::from(u32::from_le_bytes(raw) != 0).to_le_bytes();
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.printing == Some(bytes) {
                    return LatchIntercept::Unchanged;
                }
                g.printing = Some(bytes);
                g.printing_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_TEXT_SCALE => {
                let Ok(raw) = <[u8; TEXT_SCALE_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let Some(clean) = sanitize_text_scale(f32::from_le_bytes(raw)) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let bytes = clean.to_le_bytes();
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.text_scale == Some(bytes) {
                    return LatchIntercept::Unchanged;
                }
                g.text_scale = Some(bytes);
                g.text_scale_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            _ => LatchIntercept::PassThrough,
        }
    }

    /// Latches every `SERVICE_WINDOW` state push of an `NvHostEventBatch` (other records and a
    /// malformed batch are ignored). `true` when any latched value changed.
    pub fn ingest_batch(&self, batch: &[u8]) -> bool {
        let Ok(parsed) = NvHostEventBatchRef::parse(batch) else {
            return false;
        };
        let mut updated = false;
        for rec in parsed.iter() {
            if rec.kind == NvHostEventKind::Push {
                updated |= self.try_intercept(
                    rec.service_id.raw(),
                    rec.method_or_event_or_channel,
                    rec.payload,
                ) == LatchIntercept::Updated;
            }
        }
        updated
    }

    /// Marks every latched value dirty again so the next [`Self::drain_into`] resends the
    /// current state (a newly attached or hot-reloaded app, a new pairing session).
    /// `false` when nothing is latched.
    pub fn rearm(&self) -> bool {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut any = false;
        if g.keyboard.is_some() {
            g.keyboard_dirty = true;
            any = true;
        }
        if g.safe_area.is_some() {
            g.safe_area_dirty = true;
            any = true;
        }
        if g.host_env.is_some() {
            g.host_env_dirty = true;
            any = true;
        }
        if g.reduced_motion.is_some() {
            g.reduced_motion_dirty = true;
            any = true;
        }
        if g.pointer_kind.is_some() {
            g.pointer_kind_dirty = true;
            any = true;
        }
        if g.display_cutout.is_some() {
            g.display_cutout_dirty = true;
            any = true;
        }
        if g.display_corners.is_some() {
            g.display_corners_dirty = true;
            any = true;
        }
        if g.color_scheme.is_some() {
            g.color_scheme_dirty = true;
            any = true;
        }
        if g.high_contrast.is_some() {
            g.high_contrast_dirty = true;
            any = true;
        }
        if g.printing.is_some() {
            g.printing_dirty = true;
            any = true;
        }
        if g.text_scale.is_some() {
            g.text_scale_dirty = true;
            any = true;
        }
        if any {
            self.has_dirty.store(true, Ordering::Release);
        }
        any
    }

    /// Writes the dirty latched records into `builder` (environment first) and clears their dirty
    /// flags, with zero heap allocations. Returns the number of records written.
    pub fn drain_into(&self, builder: &mut NvHostEventBatchBuilder) -> usize {
        if !self.has_dirty.load(Ordering::Acquire) {
            return 0;
        }
        let mut written = 0usize;
        let (kb, sa, rm, pk, dc, dcorners, cs, hc, pr, ts) = {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // The environment goes first: controls mounted by the same batch's re-render must
            // already see the host's toolkit and tables.
            if g.host_env_dirty {
                g.host_env_dirty = false;
                if let Some(env) = g.host_env.as_ref()
                    && builder
                        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, env.as_slice())
                        .is_ok()
                {
                    written += 1;
                }
            }
            let kb = if g.keyboard_dirty { g.keyboard_dirty = false; g.keyboard } else { None };
            let sa = if g.safe_area_dirty { g.safe_area_dirty = false; g.safe_area } else { None };
            let rm = if g.reduced_motion_dirty { g.reduced_motion_dirty = false; g.reduced_motion } else { None };
            let pk = if g.pointer_kind_dirty { g.pointer_kind_dirty = false; g.pointer_kind } else { None };
            let dc = if g.display_cutout_dirty { g.display_cutout_dirty = false; g.display_cutout } else { None };
            let dcorners = if g.display_corners_dirty { g.display_corners_dirty = false; g.display_corners } else { None };
            let cs = if g.color_scheme_dirty { g.color_scheme_dirty = false; g.color_scheme } else { None };
            let hc = if g.high_contrast_dirty { g.high_contrast_dirty = false; g.high_contrast } else { None };
            let pr = if g.printing_dirty { g.printing_dirty = false; g.printing } else { None };
            let ts = if g.text_scale_dirty { g.text_scale_dirty = false; g.text_scale } else { None };
            self.has_dirty.store(false, Ordering::Release);
            (kb, sa, rm, pk, dc, dcorners, cs, hc, pr, ts)
        };
        if let Some(bytes) = rm
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_REDUCED_MOTION, &bytes)
                .is_ok()
        {
            written += 1;
        }
        if let Some(bytes) = pk
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_POINTER_KIND, &bytes)
                .is_ok()
        {
            written += 1;
        }
        if let Some(bytes) = cs
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_COLOR_SCHEME, &bytes)
                .is_ok()
        {
            written += 1;
        }
        if let Some(bytes) = hc
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HIGH_CONTRAST, &bytes)
                .is_ok()
        {
            written += 1;
        }
        if let Some(bytes) = pr
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_PRINTING, &bytes)
                .is_ok()
        {
            written += 1;
        }
        if let Some(bytes) = ts
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_TEXT_SCALE, &bytes)
                .is_ok()
        {
            written += 1;
        }
        written += usize::from(sa.is_some_and(|v| write_safe_area(builder, v)));
        written += usize::from(dc.is_some_and(|v| write_display_cutout(builder, v)));
        written += usize::from(dcorners.is_some_and(|v| write_display_corners(builder, v)));
        written += usize::from(kb.is_some_and(|v| write_keyboard(builder, v)));
        written
    }

    /// Writes every latched record (environment first, dirty or not) into `builder`, leaving the
    /// dirty flags alone: the current window state for an app the runtime has not attached yet.
    pub fn write_current_into(&self, builder: &mut NvHostEventBatchBuilder) {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(env) = g.host_env.as_ref() {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, env.as_slice());
        }
        let _ = g.safe_area.is_some_and(|v| write_safe_area(builder, v));
        let _ = g.display_cutout.is_some_and(|v| write_display_cutout(builder, v));
        let _ = g.display_corners.is_some_and(|v| write_display_corners(builder, v));
        let _ = g.keyboard.is_some_and(|v| write_keyboard(builder, v));
        if let Some(bytes) = g.reduced_motion {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_REDUCED_MOTION, &bytes);
        }
        if let Some(bytes) = g.pointer_kind {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_POINTER_KIND, &bytes);
        }
        if let Some(bytes) = g.color_scheme {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_COLOR_SCHEME, &bytes);
        }
        if let Some(bytes) = g.high_contrast {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HIGH_CONTRAST, &bytes);
        }
        if let Some(bytes) = g.printing {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_PRINTING, &bytes);
        }
        if let Some(bytes) = g.text_scale {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_TEXT_SCALE, &bytes);
        }
    }

    /// Returns the most recently latched hardware display corner radii (`ZERO` before any report).
    #[inline]
    pub fn display_corners(&self) -> DisplayCornerRadii {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.display_corners.unwrap_or(DisplayCornerRadii::ZERO)
    }

    /// Forgets all latched state (runtime shutdown).
    pub fn clear(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.keyboard = None;
        g.keyboard_dirty = false;
        g.safe_area = None;
        g.safe_area_dirty = false;
        g.host_env = None;
        g.host_env_dirty = false;
        g.reduced_motion = None;
        g.reduced_motion_dirty = false;
        g.pointer_kind = None;
        g.pointer_kind_dirty = false;
        g.display_cutout = None;
        g.display_cutout_dirty = false;
        g.display_corners = None;
        g.display_corners_dirty = false;
        g.color_scheme = None;
        g.color_scheme_dirty = false;
        g.high_contrast = None;
        g.high_contrast_dirty = false;
        g.printing = None;
        g.printing_dirty = false;
        g.text_scale = None;
        g.text_scale_dirty = false;
        self.has_dirty.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests;
