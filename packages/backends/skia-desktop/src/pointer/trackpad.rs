//! winit trackpad pinch (`WindowEvent::PinchGesture`) and rotation (`WindowEvent::RotationGesture`)
//! as raw `Magnify` / `Rotate` samples at the cursor through the core trackpad stage
//! (`nativeview_layout::LaidOutScene::apply_trackpad`).

use nativeview_abi::{InteractionEvent, NvTrackpadPhase, RawTrackpadInput, TimestampUs};
use winit::event::TouchPhase;
use winit::keyboard::ModifiersState;
use winit::window::WindowId;

use crate::pointer_helpers::pointer_flags;
use crate::session::{now_us, DesktopSession};
use crate::window::DesktopWindowHost;
use crate::{DesktopApp, DesktopHostError};

/// Smallest multiplier a `Magnify` sample carries (a pinch collapsing to zero stays valid).
const MIN_SCALE: f32 = 1e-4;

/// `Magnify` multiplier of a winit pinch `delta` (AppKit's additive magnification): `1 + delta`,
/// at least [`MIN_SCALE`]; a non-finite or out-of-`f32`-range value becomes NaN (refused at ingress,
/// never clamped or saturated into a valid sample).
#[inline]
pub(crate) fn pinch_scale(delta: f64) -> f32 {
    let s = 1.0 + delta;
    if !s.is_finite() || s.abs() > f64::from(f32::MAX) {
        return f32::NAN;
    }
    (s as f32).max(MIN_SCALE)
}

/// Clockwise radians of a winit rotation `delta` (counter-clockwise degrees).
#[inline]
pub(crate) fn rotation_rad(delta_degrees: f32) -> f32 {
    -delta_degrees.to_radians()
}

/// The trackpad phase of a winit gesture phase.
#[inline]
pub(crate) fn trackpad_phase(phase: TouchPhase) -> NvTrackpadPhase {
    match phase {
        TouchPhase::Started => NvTrackpadPhase::Began,
        TouchPhase::Moved => NvTrackpadPhase::Changed,
        TouchPhase::Ended => NvTrackpadPhase::Ended,
        TouchPhase::Cancelled => NvTrackpadPhase::Cancelled,
    }
}

impl<A: DesktopApp> DesktopSession<A> {
    /// Resolves one OS trackpad sample at the cursor through the core trackpad stage: `kind` is
    /// `Magnify` (`delta`: scale multiplier, `> 0`) or `Rotate` (`delta`: clockwise radians). The
    /// installed gesture engine sees it and a listening hit receives the targeted event, with the
    /// live `modifiers`. A sample ingress would reject is dropped. Zero allocations per sample
    /// (reused batches).
    pub fn handle_trackpad_logical(
        &mut self,
        kind: InteractionEvent,
        delta: f32,
        phase: NvTrackpadPhase,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.modifiers = modifiers;
        if self.debug_overlay.is_pick_mode() {
            return Ok(false);
        }
        let (x, y) = self.cursor_logical;
        let input = RawTrackpadInput {
            surface: self.surface_id,
            timestamp: TimestampUs(now_us()),
            x,
            y,
            delta,
            phase,
            flags: pointer_flags(self.modifiers, 0, nativeview_abi::EventFlags::EMPTY),
        };
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let r = self.resolve_raw_sample(&mut events, |raw| raw.try_push_trackpad_raw(kind, input));
        let res = self.finalize_input_turn(&mut events, r.changed || r.scrolled);
        self.event_batch_scratch = events;
        Ok(res? || r.animating)
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Routes one winit trackpad gesture sample of `window_id` (after any coalesced cursor move,
    /// so the focal point is current).
    pub(crate) fn handle_trackpad_gesture(
        &mut self,
        window_id: WindowId,
        kind: InteractionEvent,
        delta: f32,
        phase: TouchPhase,
    ) {
        self.flush_pending_input(window_id, true);
        let Some(sw) = self.windows.get_mut(&window_id) else {
            return;
        };
        let mods = sw.modifiers;
        let mut reschedule = false;
        match sw.session.handle_trackpad_logical(kind, delta, trackpad_phase(phase), mods) {
            Ok(true) => {
                let (_, exhausted) = Self::pump_window_async(sw, false);
                reschedule = exhausted;
                sw.sync_cursor_state();
                sw.sync_a11y_state(false);
                sw.request_redraw();
            }
            Ok(false) => {}
            Err(err) => eprintln!("[nativeview-backend-skia-desktop] trackpad error: {err}"),
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }
}
