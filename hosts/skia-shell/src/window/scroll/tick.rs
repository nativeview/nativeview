//! Per-frame animation & scroll-physics ticking (`SmoothWheel`, `Momentum`, `RubberBand`) for
//! [`DesktopSession`], dispatching `ScrollEvent::Scroll` mid-fling only when clamped offsets move
//! on listening containers and settling to 0% idle CPU when complete.

use nve_abi::{EventBatchBuf, ScrollEvent, TimestampUs};
use nve_tables::tables::Scroll;

use crate::window::session::{now_us, DesktopSession};
use crate::window::DesktopApp;

impl<A: DesktopApp> DesktopSession<A> {
    /// Advances frame-hook and scroll-physics animations by wall-clock delta (clamped to 100 ms).
    #[cfg(test)]
    pub fn tick_animations(&mut self) -> bool {
        self.tick_animations_for_a11y(true)
    }

    /// Whether any backend animation, scroll physics, or inspector paint flash needs another frame.
    #[inline]
    pub fn needs_next_frame(&self) -> bool {
        self.replica.backend().needs_next_frame() || self.inspector.needs_next_frame()
    }

    /// Deterministic fixed-timestep animation & scroll-physics tick for unit/E2E tests.
    #[cfg(test)]
    pub fn tick_animations_dt(&mut self, dt_s: f32) -> bool {
        if !self.needs_next_frame() {
            self.frame_clock.reset();
            return false;
        }
        self.tick_animations_with_dt(dt_s, true)
    }

    pub(crate) fn tick_animations_for_a11y(&mut self, track_a11y: bool) -> bool {
        let Some(dt_s) = self.frame_clock.step(self.needs_next_frame()) else {
            return false;
        };
        self.tick_animations_with_dt(dt_s, track_a11y)
    }

    fn tick_animations_with_dt(&mut self, dt_s: f32, track_a11y: bool) -> bool {
        let (frame_animating, needs_full, scroll_animating, scroll_visual, scroll_events) = {
            let (store, backend) = self.replica.store_and_backend_mut();
            let (frame_animating, needs_full) = backend.advance_animations_tracking(
                store,
                dt_s,
                track_a11y.then_some(&mut self.a11y_dirty_nodes),
            );
            let (scroll_animating, scroll_visual) = backend.step_scroll_physics(store, dt_s);
            let mut events = Vec::new();
            let clamped = backend.last_physics_clamped_changed();
            if !clamped.is_empty() {
                for &id in clamped {
                    if track_a11y && !self.a11y_dirty_nodes.contains(&id) {
                        self.a11y_dirty_nodes.push(id);
                    }
                    if store
                        .try_row::<Scroll>(id)
                        .is_some_and(|s| s.listeners().contains(ScrollEvent::Scroll))
                    {
                        let (nx, ny) = backend.scroll_offset(id);
                        let (cw, ch) = backend
                            .scroll_content_size(store, id)
                            .unwrap_or((self.viewport.width, self.viewport.height));
                        events.push((id, nx, ny, cw, ch));
                    }
                }
            }
            (
                frame_animating,
                needs_full,
                scroll_animating,
                scroll_visual,
                events,
            )
        };

        if track_a11y && needs_full {
            self.a11y_needs_full_sync = true;
        }

        let mut app_rendered = false;
        if !scroll_events.is_empty() {
            let mut batch = EventBatchBuf::with_capacity(scroll_events.len(), 0);
            let ts = TimestampUs(now_us());
            for &(id, nx, ny, cw, ch) in &scroll_events {
                batch.push_scroll(self.surface_id, id, ts, nx, ny, cw, ch);
            }
            if self.dispatch_app_events(batch.as_validated()) {
                let _ = self.render_and_rasterize();
                app_rendered = true;
            }
        }

        let inspector_flashing = self.inspector.advance_frame();
        if !app_rendered
            && (frame_animating || scroll_visual || needs_full || inspector_flashing || dt_s == 0.0)
        {
            self.rasterize_current();
        }

        let still_animating =
            frame_animating || scroll_animating || inspector_flashing || self.needs_next_frame();
        if !still_animating {
            self.frame_clock.reset();
        }
        still_animating
    }
}
