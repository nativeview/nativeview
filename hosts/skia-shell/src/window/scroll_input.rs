//! Wheel, trackpad, `Shift+Wheel`, nested chaining, and `overscroll-behavior` input routing for
//! [`DesktopSession`] and [`DesktopWindowHost`].

use nve_abi::{EventBatchBuf, NodeId, TimestampUs};
use nve_layout::{normalize_shift_wheel, ScrollInputKind, ScrollTouchPhase};
use winit::event::{MouseScrollDelta, TouchPhase};
use winit::keyboard::ModifiersState;
use winit::window::WindowId;

use super::session::{now_us, DesktopSession};
use super::window_host::DesktopWindowHost;
use super::{DesktopApp, DesktopHostError};

#[inline]
pub(crate) fn map_winit_touch_phase(phase: TouchPhase) -> ScrollTouchPhase {
    match phase {
        TouchPhase::Started => ScrollTouchPhase::Started,
        TouchPhase::Moved => ScrollTouchPhase::Moved,
        TouchPhase::Ended => ScrollTouchPhase::Ended,
        TouchPhase::Cancelled => ScrollTouchPhase::Cancelled,
    }
}

impl<A: DesktopApp> DesktopSession<A> {
    /// Routes a `winit` wheel/trackpad event with full `LineDelta`/`PixelDelta`, `TouchPhase`,
    /// and `Shift+Wheel` normalization (zero macOS double-swap).
    pub fn handle_wheel_logical(
        &mut self,
        x: f32,
        y: f32,
        delta: MouseScrollDelta,
        phase: TouchPhase,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        let scale = self.viewport.scale_factor.max(0.001);
        let px_per_line = self
            .replica
            .backend()
            .scroll_physics_profile()
            .px_per_line();
        let (raw_dx, raw_dy, kind) = match delta {
            MouseScrollDelta::LineDelta(lx, ly) => (
                -lx * px_per_line,
                -ly * px_per_line,
                ScrollInputKind::DiscreteLines,
            ),
            MouseScrollDelta::PixelDelta(pos) => (
                -(pos.x as f32) / scale,
                -(pos.y as f32) / scale,
                ScrollInputKind::SmoothPixels {
                    phase: map_winit_touch_phase(phase),
                    timestamp_ms: now_us() / 1000,
                },
            ),
        };
        let (dx, dy) = normalize_shift_wheel(raw_dx, raw_dy, modifiers.shift_key());
        self.handle_scroll_input_logical(x, y, dx, dy, kind)
    }

    /// Applies `(delta_x, delta_y)` with explicit [`ScrollInputKind`] through the full nested
    /// scroll-chaining + `overscroll-behavior` + physics pipeline, dispatching `ScrollEvent::Scroll`
    /// only for containers whose clamped scroll offset changed.
    pub fn handle_scroll_input_logical(
        &mut self,
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
        kind: ScrollInputKind,
    ) -> Result<bool, DesktopHostError> {
        self.cursor_logical = (x, y);
        let hit = self
            .replica
            .backend()
            .hit_test_scroll_container(self.replica.store(), x, y);
        let target = match hit {
            Some(id) => id,
            None => match kind {
                ScrollInputKind::SmoothPixels {
                    phase:
                        ScrollTouchPhase::Moved
                        | ScrollTouchPhase::Ended
                        | ScrollTouchPhase::Cancelled,
                    ..
                } => NodeId::NULL,
                _ => return Ok(false),
            },
        };

        let (outcome, clamped_nodes) = {
            let (store, backend) = self.replica.store_and_backend_mut();
            let outcome = backend.apply_scroll_chain(store, target, delta_x, delta_y, kind);
            let mut changed = Vec::new();
            for &id in backend.last_scroll_chain_clamped_changed() {
                let (nx, ny) = backend.scroll_offset(id);
                let (cw, ch) = backend
                    .scroll_content_size(store, id)
                    .unwrap_or((self.viewport.width, self.viewport.height));
                changed.push((id, nx, ny, cw, ch));
            }
            (outcome, changed)
        };

        let mut handled = false;
        if !clamped_nodes.is_empty() {
            let mut batch = EventBatchBuf::with_capacity(clamped_nodes.len(), 0);
            let ts = TimestampUs(now_us());
            for &(id, nx, ny, cw, ch) in &clamped_nodes {
                self.mark_a11y_dirty(id);
                batch.push_scroll(self.surface_id, id, ts, nx, ny, cw, ch);
            }
            handled = self.app.dispatch_events(batch.as_validated());
        }

        if handled {
            self.render_and_rasterize()?;
        } else if outcome.any_visual_changed {
            self.rasterize_current();
        }
        Ok(handled || outcome.any_visual_changed || outcome.active_physics)
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    pub(super) fn handle_mouse_wheel(
        &mut self,
        window_id: WindowId,
        delta: MouseScrollDelta,
        phase: TouchPhase,
    ) {
        let mut reschedule = false;
        {
            let Some(sw) = self.windows.get_mut(&window_id) else {
                return;
            };
            let (x, y) = sw.session.cursor_logical();
            let mods = sw.modifiers;
            match sw.session.handle_wheel_logical(x, y, delta, phase, mods) {
                Ok(true) => {
                    let (_, exhausted) = Self::pump_window_async(sw, false);
                    reschedule = exhausted;
                    sw.sync_ime_state();
                    sw.sync_a11y_state(false);
                    sw.window.request_redraw();
                }
                Ok(false) => {
                    if sw.session.replica.backend().needs_next_frame() {
                        sw.window.request_redraw();
                    }
                }
                Err(err) => eprintln!("[nve-skia-shell] scroll dispatch error: {err}"),
            }
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }
}
