//! winit trackpad pinch (`WindowEvent::PinchGesture`) and rotation (`WindowEvent::RotationGesture`)
//! as raw `Magnify` / `Rotate` samples at the cursor through the core trackpad stage
//! (`nativeview_layout::LaidOutScene::apply_trackpad`).

use nativeview_abi::{InteractionEvent, NvTrackpadPhase, RawTrackpadInput, TimestampUs};
use winit::event::TouchPhase;
use winit::window::WindowId;

use crate::pointer_helpers::pointer_flags;
use crate::session::{now_us, DesktopSession};
use crate::window::DesktopWindowHost;
use crate::{DesktopApp, DesktopHostError};

/// Smallest multiplier a `Magnify` sample carries (a pinch collapsing to zero stays valid).
const MIN_SCALE: f32 = 1e-4;

/// `Magnify` multiplier of a winit pinch `delta` (AppKit's additive magnification): `1 + delta`,
/// at least [`MIN_SCALE`]; NaN stays NaN and is refused at ingress.
#[inline]
pub(crate) fn pinch_scale(delta: f64) -> f32 {
    let s = (1.0 + delta) as f32;
    if s.is_nan() { s } else { s.max(MIN_SCALE) }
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
    /// installed gesture engine sees it and a listening hit receives the targeted event. A sample
    /// ingress would reject is dropped. Zero allocations per sample (reused batches).
    pub fn handle_trackpad_logical(
        &mut self,
        kind: InteractionEvent,
        delta: f32,
        phase: NvTrackpadPhase,
    ) -> Result<bool, DesktopHostError> {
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
        match sw.session.handle_trackpad_logical(kind, delta, trackpad_phase(phase)) {
            Ok(true) => {
                sw.sync_cursor_state();
                sw.sync_a11y_state(false);
                sw.request_redraw();
            }
            Ok(false) => {}
            Err(err) => eprintln!("[nativeview-backend-skia-desktop] trackpad error: {err}"),
        }
    }
}
