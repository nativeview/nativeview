//! Zero-allocation coalescing latch for canonical `SERVICE_WINDOW` state push events
//! (`NV_EVENT_WINDOW_KEYBOARD_INSETS`, `NV_EVENT_WINDOW_SAFE_AREA_INSETS`,
//! `NV_EVENT_WINDOW_HOST_ENVIRONMENT`, `NV_EVENT_WINDOW_REDUCED_MOTION`,
//! `NV_EVENT_WINDOW_DISPLAY_CUTOUT`, `NV_EVENT_WINDOW_POINTER_KIND`).
//!
//! The window state a host reports is a latest-wins value, not a stream: the latch keeps the
//! last valid record of each kind (bit-identical dedup, latest-wins coalescing under 120 Hz
//! keyboard drags, zero heap allocations on the hot path) and re-arms it for whoever needs the
//! current state again. The runtime re-arms it when an app attaches (cold start or Tier-2
//! `cdylib` hot reload) so tick 0 sees current insets and the host environment (toolkit and
//! realized tables); a paired thin client re-arms it when a pairing session starts, and the
//! paired server when it reloads its app.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::display_cutout::DisplayCutout;
use super::batch::{NvHostEventBatchBuilder, NvHostEventBatchRef, NvHostEventKind};
use super::{
    HostEnvironmentRef, NV_DISPLAY_CUTOUT_MAX_BYTES, NV_EVENT_WINDOW_DISPLAY_CUTOUT,
    NV_EVENT_WINDOW_HOST_ENVIRONMENT, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_POINTER_KIND, NV_EVENT_WINDOW_REDUCED_MOTION, NV_EVENT_WINDOW_SAFE_AREA_INSETS,
    NV_HOST_ENVIRONMENT_HEADER_BYTES, NV_HOST_ENVIRONMENT_MAX_TABLES,
    NV_KEYBOARD_INSET_FLAG_VISIBLE, NV_WINDOW_KEYBOARD_INSETS_BYTES,
    NV_WINDOW_POINTER_KIND_BYTES, NV_WINDOW_REDUCED_MOTION_BYTES, NV_WINDOW_SAFE_AREA_INSETS_BYTES, SERVICE_WINDOW,
};

const KEYBOARD_LEN: usize = NV_WINDOW_KEYBOARD_INSETS_BYTES as usize;
const SAFE_AREA_LEN: usize = NV_WINDOW_SAFE_AREA_INSETS_BYTES as usize;
const REDUCED_MOTION_LEN: usize = NV_WINDOW_REDUCED_MOTION_BYTES as usize;
const POINTER_KIND_LEN: usize = NV_WINDOW_POINTER_KIND_BYTES as usize;
const CUTOUT_MAX_LEN: usize = NV_DISPLAY_CUTOUT_MAX_BYTES as usize;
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

/// Normalizes an 8-byte LE `NV_EVENT_WINDOW_KEYBOARD_INSETS` payload so empty / zero / non-finite
/// heights are always treated as hide events (`height = 0.0`, `VISIBLE` bit cleared, RN #59559).
#[inline]
fn sanitize_keyboard_payload(mut bytes: [u8; KEYBOARD_LEN]) -> [u8; KEYBOARD_LEN] {
    let h = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if !h.is_finite() || h <= 0.0 {
        bytes[0..4].copy_from_slice(&0.0f32.to_le_bytes());
        let flags = u16::from_le_bytes([bytes[6], bytes[7]]) & !(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16);
        bytes[6..8].copy_from_slice(&flags.to_le_bytes());
    }
    bytes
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
    keyboard: Option<[u8; KEYBOARD_LEN]>,
    keyboard_dirty: bool,
    safe_area: Option<[u8; SAFE_AREA_LEN]>,
    safe_area_dirty: bool,
    host_env: Option<Box<HostEnvPayload>>,
    host_env_dirty: bool,
    reduced_motion: Option<[u8; REDUCED_MOTION_LEN]>,
    reduced_motion_dirty: bool,
    pointer_kind: Option<[u8; POINTER_KIND_LEN]>,
    pointer_kind_dirty: bool,
    display_cutout: Option<([u8; CUTOUT_MAX_LEN], u8)>,
    display_cutout_dirty: bool,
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
                let bytes = sanitize_keyboard_payload(raw);
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(prev) = g.keyboard
                    && (prev == bytes
                        || (bytes[4..6] == [0, 0]
                            && prev[0..4] == bytes[0..4]
                            && prev[6..8] == bytes[6..8]))
                {
                    return LatchIntercept::Unchanged;
                }
                g.keyboard = Some(bytes);
                g.keyboard_dirty = true;
                self.has_dirty.store(true, Ordering::Release);
                LatchIntercept::Updated
            }
            NV_EVENT_WINDOW_SAFE_AREA_INSETS => {
                let Ok(bytes) = <[u8; SAFE_AREA_LEN]>::try_from(payload) else {
                    return LatchIntercept::IgnoredInvalid;
                };
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.safe_area == Some(bytes) {
                    return LatchIntercept::Unchanged;
                }
                g.safe_area = Some(bytes);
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
            NV_EVENT_WINDOW_DISPLAY_CUTOUT => {
                if !DisplayCutout::is_valid_payload_len(payload) {
                    return LatchIntercept::IgnoredInvalid;
                }
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((ref prev, prev_len)) = g.display_cutout
                    && &prev[..prev_len as usize] == payload
                {
                    return LatchIntercept::Unchanged;
                }
                let mut buf = [0u8; CUTOUT_MAX_LEN];
                buf[..payload.len()].copy_from_slice(payload);
                g.display_cutout = Some((buf, payload.len() as u8));
                g.display_cutout_dirty = true;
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
        let (kb, sa, rm, pk, dc) = {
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
            let kb = if g.keyboard_dirty {
                g.keyboard_dirty = false;
                g.keyboard
            } else {
                None
            };
            let sa = if g.safe_area_dirty {
                g.safe_area_dirty = false;
                g.safe_area
            } else {
                None
            };
            let rm = if g.reduced_motion_dirty {
                g.reduced_motion_dirty = false;
                g.reduced_motion
            } else {
                None
            };
            let pk = if g.pointer_kind_dirty {
                g.pointer_kind_dirty = false;
                g.pointer_kind
            } else {
                None
            };
            let dc = if g.display_cutout_dirty {
                g.display_cutout_dirty = false;
                g.display_cutout
            } else {
                None
            };
            self.has_dirty.store(false, Ordering::Release);
            (kb, sa, rm, pk, dc)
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
        if let Some(bytes) = sa
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &bytes)
                .is_ok()
        {
            written += 1;
        }
        if let Some((bytes, len)) = dc
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, &bytes[..len as usize])
                .is_ok()
        {
            written += 1;
        }
        if let Some(bytes) = kb
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &bytes)
                .is_ok()
        {
            written += 1;
        }
        written
    }

    /// Writes every latched record (environment first, dirty or not) into `builder`, leaving the
    /// dirty flags alone: the current window state for an app the runtime has not attached yet.
    pub fn write_current_into(&self, builder: &mut NvHostEventBatchBuilder) {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(env) = g.host_env.as_ref() {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, env.as_slice());
        }
        if let Some(bytes) = g.safe_area {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &bytes);
        }
        if let Some((bytes, len)) = g.display_cutout {
            let _ = builder.push_push(
                SERVICE_WINDOW,
                NV_EVENT_WINDOW_DISPLAY_CUTOUT,
                &bytes[..len as usize],
            );
        }
        if let Some(bytes) = g.keyboard {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &bytes);
        }
        if let Some(bytes) = g.reduced_motion {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_REDUCED_MOTION, &bytes);
        }
        if let Some(bytes) = g.pointer_kind {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_POINTER_KIND, &bytes);
        }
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
        self.has_dirty.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests;
