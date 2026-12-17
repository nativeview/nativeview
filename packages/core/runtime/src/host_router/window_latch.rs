//! Zero-allocation coalescing latch for canonical `SERVICE_WINDOW` state push events
//! (`NV_EVENT_WINDOW_KEYBOARD_INSETS`, `NV_EVENT_WINDOW_SAFE_AREA_INSETS`,
//! `NV_EVENT_WINDOW_HOST_ENVIRONMENT`).
//!
//! Intercepts inset pushes BEFORE `CompletionSink` (zero heap allocations, bit-identical dedup,
//! latest-wins coalescing under 120 Hz keyboard drags) and re-arms dirty flags whenever a new
//! app attaches (cold start or Tier-2 `cdylib` hot reload) so tick 0 always receives current
//! host insets and the host environment (toolkit and realized tables).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use nativeview_abi::{
    HostEnvironmentRef, NvHostEventBatchBuilder, NV_EVENT_WINDOW_HOST_ENVIRONMENT,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_SAFE_AREA_INSETS,
    NV_HOST_ENVIRONMENT_HEADER_BYTES, NV_HOST_ENVIRONMENT_MAX_TABLES,
    NV_KEYBOARD_INSET_FLAG_VISIBLE, NV_WINDOW_KEYBOARD_INSETS_BYTES,
    NV_WINDOW_SAFE_AREA_INSETS_BYTES, SERVICE_WINDOW,
};

const KEYBOARD_LEN: usize = NV_WINDOW_KEYBOARD_INSETS_BYTES as usize;
const SAFE_AREA_LEN: usize = NV_WINDOW_SAFE_AREA_INSETS_BYTES as usize;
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

/// Result of attempting to intercept a host push event in [`WindowInsetsLatch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LatchIntercept {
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
}

pub(crate) struct WindowInsetsLatch {
    has_dirty: AtomicBool,
    state: Mutex<LatchState>,
}

impl WindowInsetsLatch {
    pub(crate) fn new() -> Self {
        let state = Mutex::new(LatchState {
            keyboard: None,
            keyboard_dirty: false,
            safe_area: None,
            safe_area_dirty: false,
            host_env: None,
            host_env_dirty: false,
        });
        // Prime OS mutex storage eagerly so 120 Hz hot-path pushes never lazily allocate.
        drop(state.lock());
        Self {
            has_dirty: AtomicBool::new(false),
            state,
        }
    }

    /// Intercepts `(SERVICE_WINDOW, KEYBOARD_INSETS | SAFE_AREA_INSETS)` inline with 0 allocs.
    pub(crate) fn try_intercept(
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
            _ => LatchIntercept::PassThrough,
        }
    }

    /// Re-arms dirty flags for any previously latched insets so newly attached or hot-reloaded
    /// apps receive current keyboard and safe-area geometry on tick 0.
    pub(crate) fn rearm_for_attach(&self) -> bool {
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
        if any {
            self.has_dirty.store(true, Ordering::Release);
        }
        any
    }

    /// Writes any dirty latched inset records directly into `builder` with zero heap allocations.
    pub(crate) fn drain_into(&self, builder: &mut NvHostEventBatchBuilder) -> usize {
        if !self.has_dirty.load(Ordering::Acquire) {
            return 0;
        }
        let mut written = 0usize;
        let (kb, sa) = {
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
            self.has_dirty.store(false, Ordering::Release);
            (kb, sa)
        };
        if let Some(bytes) = sa
            && builder
                .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &bytes)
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
    pub(crate) fn write_current_into(&self, builder: &mut NvHostEventBatchBuilder) {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(env) = g.host_env.as_ref() {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, env.as_slice());
        }
        if let Some(bytes) = g.safe_area {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &bytes);
        }
        if let Some(bytes) = g.keyboard {
            let _ = builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &bytes);
        }
    }

    /// Clears all latched inset state on runtime shutdown.
    pub(crate) fn clear(&self) {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.keyboard = None;
        g.keyboard_dirty = false;
        g.safe_area = None;
        g.safe_area_dirty = false;
        g.host_env = None;
        g.host_env_dirty = false;
        self.has_dirty.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::{
        encode_host_environment, NvHostEventBatchRef, NV_HOST_TOOLKIT_APPKIT, NV_HOST_TOOLKIT_SKIA,
        NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS,
    };

    fn env(toolkit: u32, keys: &[u64]) -> Vec<u8> {
        let mut out = Vec::new();
        encode_host_environment(toolkit, keys, &mut out);
        out
    }

    /// `(event id, payload)` of every record `drain_into` / `write_current_into` produced.
    fn records(builder: &NvHostEventBatchBuilder) -> Vec<(u32, Vec<u8>)> {
        NvHostEventBatchRef::parse(builder.as_bytes())
            .expect("valid batch")
            .iter()
            .map(|r| (r.method_or_event_or_channel, r.payload.to_vec()))
            .collect()
    }

    #[test]
    fn host_environment_is_latched_deduplicated_and_replayed_first_on_attach() {
        let latch = WindowInsetsLatch::new();
        let appkit = env(NV_HOST_TOOLKIT_APPKIT, &[7, 3]);
        let push = |p: &[u8]| latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_HOST_ENVIRONMENT, p);
        assert_eq!(push(&appkit), LatchIntercept::Updated);
        assert_eq!(push(&appkit), LatchIntercept::Unchanged);

        // Malformed payloads never replace the latched value.
        assert_eq!(push(&appkit[..appkit.len() - 1]), LatchIntercept::IgnoredInvalid);
        assert_eq!(push(&[]), LatchIntercept::IgnoredInvalid);
        let mut too_many = env(NV_HOST_TOOLKIT_APPKIT, &[]);
        too_many[4..8].copy_from_slice(&(NV_HOST_ENVIRONMENT_MAX_TABLES + 1).to_le_bytes());
        assert_eq!(push(&too_many), LatchIntercept::IgnoredInvalid);

        let mut safe = [0u8; SAFE_AREA_LEN];
        safe[0..4].copy_from_slice(&44.0f32.to_le_bytes());
        assert_eq!(
            latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe),
            LatchIntercept::Updated
        );

        let mut b = NvHostEventBatchBuilder::new();
        assert_eq!(latch.drain_into(&mut b), 2);
        let first = records(&b);
        assert_eq!(first[0], (NV_EVENT_WINDOW_HOST_ENVIRONMENT, appkit.clone()));
        assert_eq!(first[1].0, NV_EVENT_WINDOW_SAFE_AREA_INSETS);
        b.clear();
        assert_eq!(latch.drain_into(&mut b), 0, "drained state is not resent");

        // A newly attached app gets the current environment again, still first.
        assert!(latch.rearm_for_attach());
        b.clear();
        assert_eq!(latch.drain_into(&mut b), 2);
        assert_eq!(records(&b)[0], (NV_EVENT_WINDOW_HOST_ENVIRONMENT, appkit));

        // A different environment replaces it in place (the max-size payload fits inline).
        let keys: Vec<u64> = (0..u64::from(NV_HOST_ENVIRONMENT_MAX_TABLES)).collect();
        let skia = env(NV_HOST_TOOLKIT_SKIA, &keys);
        assert_eq!(push(&skia), LatchIntercept::Updated);
        b.clear();
        assert_eq!(latch.drain_into(&mut b), 1);
        assert_eq!(records(&b), vec![(NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia.clone())]);

        // The snapshot for a guest prepared before attach holds everything, dirty or not.
        b.clear();
        latch.write_current_into(&mut b);
        let snapshot = records(&b);
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[0], (NV_EVENT_WINDOW_HOST_ENVIRONMENT, skia));
        b.clear();
        assert_eq!(latch.drain_into(&mut b), 0, "the snapshot leaves dirty flags alone");

        latch.clear();
        b.clear();
        latch.write_current_into(&mut b);
        assert!(b.is_empty());
        assert!(!latch.rearm_for_attach());
    }

    #[test]
    fn empty_frame_keyboard_show_normalizes_to_hide_in_latch() {
        let latch = WindowInsetsLatch::new();
        let mut open = [0u8; KEYBOARD_LEN];
        open[0..4].copy_from_slice(&320.0f32.to_le_bytes());
        open[4..6].copy_from_slice(&250u16.to_le_bytes());
        open[6..8].copy_from_slice(
            &((NV_KEYBOARD_INSET_FLAG_VISIBLE | NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS) as u16)
                .to_le_bytes(),
        );
        assert_eq!(
            latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &open),
            LatchIntercept::Updated
        );

        // Show payload with height=0 and VISIBLE bit set must transition to hide (`VISIBLE` cleared).
        let mut empty_show = [0u8; KEYBOARD_LEN];
        empty_show[0..4].copy_from_slice(&0.0f32.to_le_bytes());
        empty_show[4..6].copy_from_slice(&250u16.to_le_bytes());
        empty_show[6..8].copy_from_slice(
            &((NV_KEYBOARD_INSET_FLAG_VISIBLE | NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS) as u16)
                .to_le_bytes(),
        );
        assert_eq!(
            latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &empty_show),
            LatchIntercept::Updated
        );
        let latched = latch.state.lock().unwrap().keyboard.expect("latched");
        assert_eq!(f32::from_le_bytes(latched[0..4].try_into().unwrap()), 0.0);
        assert_eq!(
            u16::from_le_bytes(latched[6..8].try_into().unwrap()),
            NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS as u16
        );
        // Subsequent explicit hide deduplicates identically.
        let mut explicit_hide = empty_show;
        explicit_hide[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS as u16).to_le_bytes());
        assert_eq!(
            latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &explicit_hide),
            LatchIntercept::Unchanged
        );
        // `DidHide` settle event with animation_duration_ms=0 and identical (height, flags) deduplicates.
        let mut did_hide = explicit_hide;
        did_hide[4..6].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &did_hide),
            LatchIntercept::Unchanged
        );
        // `WillShow(320, 250)` followed by `DidShow(320, 0)` deduplicates cleanly.
        assert_eq!(
            latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &open),
            LatchIntercept::Updated
        );
        let mut did_show = open;
        did_show[4..6].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            latch.try_intercept(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &did_show),
            LatchIntercept::Unchanged
        );
    }
}
