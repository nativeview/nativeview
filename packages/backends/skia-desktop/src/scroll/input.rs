//! Wheel, trackpad, `Shift+Wheel`, nested chaining, and `overscroll-behavior` input routing for
//! [`DesktopSession`] and [`DesktopWindowHost`].

use nativeview_abi::{NodeId, NvPointerSample, TimestampUs, NV_POINTER_MAX_COALESCED};
use nativeview_layout::{normalize_shift_wheel, ScrollInputKind, ScrollPhysicsEngine, ScrollTouchPhase};
use winit::event::{MouseScrollDelta, TouchPhase};
use winit::keyboard::ModifiersState;
use winit::window::WindowId;

use crate::session::{now_us, DesktopSession};
use crate::window::DesktopWindowHost;
use crate::{DesktopApp, DesktopHostError};

/// Discriminant for coalescing consecutive wheel/trackpad events of the same kind/phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoalescedWheelKind {
    DiscreteLines,
    SmoothPixels(TouchPhase),
}

/// One coalesced logical scroll delta queued before `RedrawRequested`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CoalescedWheel {
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    pub kind: CoalescedWheelKind,
    pub modifiers: ModifiersState,
}

/// Per-window coalesced high-frequency input (`CursorMoved` + `MouseWheel`) drained once per frame
/// on `RedrawRequested` (or immediately before any non-coalescable input event to preserve order).
#[derive(Debug, Default)]
pub(crate) struct PendingWindowInput {
    pending_cursor: Option<(f32, f32, ModifiersState, TimestampUs)>,
    pending_cursor_coalesced: Vec<NvPointerSample>,
    pending_wheels: Vec<CoalescedWheel>,
}

impl PendingWindowInput {
    #[inline]
    pub(crate) fn queue_cursor_move_at(
        &mut self,
        x: f32,
        y: f32,
        modifiers: ModifiersState,
        ts: TimestampUs,
    ) {
        let mut next_ts = ts;
        if let Some((px, py, _, pts)) = self.pending_cursor {
            next_ts = TimestampUs(ts.0.max(pts.0));
            if px.is_finite() && py.is_finite() {
                if self.pending_cursor_coalesced.len() >= NV_POINTER_MAX_COALESCED as usize {
                    self.pending_cursor_coalesced.remove(0);
                }
                self.pending_cursor_coalesced.push(NvPointerSample {
                    timestamp: pts,
                    x: px,
                    y: py,
                    pressure: 0.0,
                    _pad: 0,
                });
            }
        }
        self.pending_cursor = Some((x, y, modifiers, next_ts));
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn queue_cursor_move(&mut self, x: f32, y: f32, modifiers: ModifiersState) {
        self.queue_cursor_move_at(x, y, modifiers, TimestampUs(now_us()));
    }

    pub(crate) fn queue_wheel(
        &mut self,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        kind: CoalescedWheelKind,
        modifiers: ModifiersState,
    ) {
        let can_merge = matches!(
            kind,
            CoalescedWheelKind::DiscreteLines | CoalescedWheelKind::SmoothPixels(TouchPhase::Moved)
        );
        if can_merge
            && let Some(last) = self.pending_wheels.last_mut()
            && last.kind == kind
            && last.modifiers == modifiers
            && (kind != CoalescedWheelKind::DiscreteLines || (last.x == x && last.y == y))
        {
            last.dx += dx;
            last.dy += dy;
            last.x = x;
            last.y = y;
            return;
        }
        self.pending_wheels.push(CoalescedWheel {
            x,
            y,
            dx,
            dy,
            kind,
            modifiers,
        });
    }

    #[inline]
    pub(crate) fn take_cursor_into(
        &mut self,
        coalesced_scratch: &mut Vec<NvPointerSample>,
    ) -> Option<(f32, f32, ModifiersState, TimestampUs)> {
        coalesced_scratch.clear();
        std::mem::swap(&mut self.pending_cursor_coalesced, coalesced_scratch);
        self.pending_cursor.take()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn take_cursor(&mut self) -> Option<(f32, f32, ModifiersState, TimestampUs)> {
        self.pending_cursor_coalesced.clear();
        self.pending_cursor.take()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn pending_cursor_coalesced(&self) -> &[NvPointerSample] {
        &self.pending_cursor_coalesced
    }

    #[inline]
    pub(crate) fn swap_wheels(&mut self, scratch: &mut Vec<CoalescedWheel>) {
        scratch.clear();
        std::mem::swap(&mut self.pending_wheels, scratch);
    }

    #[inline]
    pub(crate) fn has_pending(&self) -> bool {
        self.pending_cursor.is_some() || !self.pending_wheels.is_empty()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn take_wheels(&mut self) -> Vec<CoalescedWheel> {
        std::mem::take(&mut self.pending_wheels)
    }

    #[cfg(test)]
    pub(crate) fn pending_wheels(&self) -> &[CoalescedWheel] {
        &self.pending_wheels
    }

    #[cfg(test)]
    pub(crate) fn pending_cursor(&self) -> Option<(f32, f32, ModifiersState)> {
        self.pending_cursor.map(|(x, y, mods, _)| (x, y, mods))
    }
}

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
    fn normalize_wheel_delta(
        &self,
        delta: MouseScrollDelta,
        phase: TouchPhase,
        modifiers: ModifiersState,
    ) -> (f32, f32, CoalescedWheelKind) {
        let scale = self.viewport.scale_factor.max(0.001);
        let px_per_line = self.replica.backend().scroll_px_per_line();
        match delta {
            MouseScrollDelta::LineDelta(lx, ly) => {
                let (dx, dy) = normalize_shift_wheel(
                    -lx * px_per_line,
                    -ly * px_per_line,
                    modifiers.shift_key(),
                );
                (dx, dy, CoalescedWheelKind::DiscreteLines)
            }
            // Never swap `PixelDelta` trackpad frames under `Shift` — trackpads already carry 2D
            // axes and swapping `dx == 0` frames causes erratic axis jumping.
            MouseScrollDelta::PixelDelta(pos) => (
                -(pos.x as f32) / scale,
                -(pos.y as f32) / scale,
                CoalescedWheelKind::SmoothPixels(phase),
            ),
        }
    }

    fn resolve_scroll_target(&mut self, x: f32, y: f32, kind: ScrollInputKind) -> Option<NodeId> {
        let is_live_scroll = |id: NodeId| {
            let store = self.replica.store();
            store.is_live(id) && self.replica.backend().layout_tree().scene().is_scroll_container(store, id)
        };
        match kind {
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                ..
            } => {
                let hit = self
                    .replica
                    .backend()
                    .hit_test_scroll_container(self.replica.store(), x, y);
                self.latched_scroll_target = hit;
                hit
            }
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                ..
            } => {
                if let Some(id) = self.latched_scroll_target
                    && is_live_scroll(id)
                {
                    return Some(id);
                }
                let hit = self
                    .replica
                    .backend()
                    .hit_test_scroll_container(self.replica.store(), x, y);
                self.latched_scroll_target = hit;
                Some(hit.unwrap_or(NodeId::NULL))
            }
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended | ScrollTouchPhase::Cancelled,
                ..
            } => {
                if let Some(id) = self.latched_scroll_target.take()
                    && is_live_scroll(id)
                {
                    return Some(id);
                }
                let hit = self
                    .replica
                    .backend()
                    .hit_test_scroll_container(self.replica.store(), x, y);
                Some(hit.unwrap_or(NodeId::NULL))
            }
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::None,
                ..
            }
            | ScrollInputKind::DiscreteLines
            | ScrollInputKind::Instant => {
                self.latched_scroll_target = None;
                self.replica
                    .backend()
                    .hit_test_scroll_container(self.replica.store(), x, y)
            }
        }
    }

    /// Applies a sequence of `(x, y, dx, dy, kind)` scroll steps and dispatches at most one
    /// `ScrollEvent::Scroll` / `ScrollEvent::Snap` per container using reusable scratch buffers
    /// (zero steady-state heap allocations).
    fn apply_scroll_steps(
        &mut self,
        steps: impl IntoIterator<Item = (f32, f32, f32, f32, ScrollInputKind)>,
    ) -> Result<bool, DesktopHostError> {
        let mut changed_ids = std::mem::take(&mut self.scroll_changed_scratch);
        changed_ids.clear();
        let mut any_visual = false;
        let mut active_physics = false;

        for (x, y, dx, dy, kind) in steps {
            let Some(target) = self.resolve_scroll_target(x, y, kind) else {
                continue;
            };
            let (store, backend) = self.replica.store_and_backend_mut();
            let outcome = backend.apply_scroll_chain(store, target, dx, dy, kind);
            any_visual |= outcome.any_visual_changed;
            active_physics |= outcome.active_physics;
            for &id in backend.last_scroll_chain_clamped_changed() {
                if !self.a11y_dirty_nodes.contains(&id) {
                    self.a11y_dirty_nodes.push(id);
                }
                if !changed_ids.contains(&id) {
                    changed_ids.push(id);
                }
            }
        }

        let handled = self.dispatch_scroll_listener_events(&changed_ids);
        self.scroll_changed_scratch = changed_ids;
        if handled {
            self.render_and_rasterize()?;
        } else if any_visual {
            self.rasterize_current();
        }
        Ok(handled || any_visual || active_physics)
    }

    /// Applies a frame's coalesced wheel batch without clobbering `self.cursor_logical`,
    /// dispatching at most one `ScrollEvent::Scroll` per scrolled container to the app.
    pub(crate) fn handle_coalesced_wheels(
        &mut self,
        wheels: &[CoalescedWheel],
    ) -> Result<bool, DesktopHostError> {
        if wheels.is_empty() {
            return Ok(false);
        }
        let ts_ms = now_us() / 1000;
        self.apply_scroll_steps(wheels.iter().map(|w| {
            let kind = match w.kind {
                CoalescedWheelKind::DiscreteLines => ScrollInputKind::DiscreteLines,
                CoalescedWheelKind::SmoothPixels(p) => ScrollInputKind::SmoothPixels {
                    phase: map_winit_touch_phase(p),
                    timestamp_ms: ts_ms,
                },
            };
            (w.x, w.y, w.dx, w.dy, kind)
        }))
    }

    fn dispatch_scroll_listener_events(&mut self, changed_ids: &[NodeId]) -> bool {
        let has_snapped = !self.replica.backend().last_physics_snapped_nodes().is_empty();
        if changed_ids.is_empty() && !has_snapped {
            return false;
        }
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        let ts = TimestampUs(now_us());
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            if !changed_ids.is_empty() {
                backend.layout_tree_mut().scene_mut().push_scroll_events(store, self.surface_id, ts, changed_ids, &mut batch);
                backend.push_visibility_events(store, self.surface_id, ts, &mut batch);
            }
            if has_snapped {
                let scene = backend.layout_tree_mut().scene_mut();
                scene.push_scroll_snap_events(
                    store,
                    self.surface_id,
                    ts,
                    scene.last_physics_snapped_nodes(),
                    false,
                    &mut batch,
                );
                backend.clear_physics_snapped_nodes();
            }
        }
        let handled = if !batch.is_empty() {
            self.dispatch_app_events(batch.as_validated())
        } else {
            false
        };
        self.event_batch_scratch = batch;
        handled
    }

    /// Installs a custom [`ScrollPhysicsEngine`] onto this session's `SkiaBackend`.
    #[inline]
    pub fn set_scroll_physics(&mut self, engine: Box<dyn ScrollPhysicsEngine>) {
        self.replica.backend_mut().set_scroll_physics(engine);
    }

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
        let (dx, dy, kind) = self.normalize_wheel_delta(delta, phase, modifiers);
        let input_kind = match kind {
            CoalescedWheelKind::DiscreteLines => ScrollInputKind::DiscreteLines,
            CoalescedWheelKind::SmoothPixels(p) => ScrollInputKind::SmoothPixels {
                phase: map_winit_touch_phase(p),
                timestamp_ms: now_us() / 1000,
            },
        };
        self.handle_scroll_input_logical(x, y, dx, dy, input_kind)
    }

    /// Applies `(delta_x, delta_y)` with explicit [`ScrollInputKind`] through the full nested
    /// scroll-chaining + `overscroll-behavior` + physics pipeline, latching trackpad `SmoothPixels`
    /// targets across `Started -> Moved -> Ended/Cancelled` and dispatching `ScrollEvent::Scroll`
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
        self.apply_scroll_steps([(x, y, delta_x, delta_y, kind)])
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    pub(crate) fn handle_mouse_wheel(
        &mut self,
        window_id: WindowId,
        delta: MouseScrollDelta,
        phase: TouchPhase,
    ) {
        let Some(sw) = self.windows.get_mut(&window_id) else {
            return;
        };
        let (x, y) = sw
            .pending_input
            .pending_cursor
            .map(|(cx, cy, _, _)| (cx, cy))
            .unwrap_or_else(|| sw.session.cursor_logical());
        let mods = sw.modifiers;
        let (dx, dy, kind) = sw.session.normalize_wheel_delta(delta, phase, mods);
        sw.pending_input.queue_wheel(x, y, dx, dy, kind, mods);
    }

    /// Flushes any coalesced `CursorMoved` and `MouseWheel` events for `window_id`. When
    /// `allow_redraw` is `true` (e.g. `about_to_wait` or before non-coalescable input), requests a
    /// redraw only if visual/app state actually changed; when `false` (at the start of
    /// `RedrawRequested`), applies late input for the current present without queuing a second one.
    pub(crate) fn flush_pending_input(&mut self, window_id: WindowId, allow_redraw: bool) {
        let mut reschedule = false;
        let mut wheel_scratch = std::mem::take(&mut self.wheel_scratch);
        let mut cursor_coalesced = std::mem::take(&mut self.cursor_coalesced_scratch);
        {
            if let Some(sw) = self.windows.get_mut(&window_id) {
                if let Some((cx, cy, mods, ts)) = sw.pending_input.take_cursor_into(&mut cursor_coalesced) {
                    match sw.session.handle_pointer_move_logical_with_mods_coalesced_at(
                        cx,
                        cy,
                        mods,
                        ts,
                        &cursor_coalesced,
                    ) {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule |= exhausted;
                            sw.sync_ime_state();
                            sw.sync_cursor_state();
                            if sw.session.has_pending_a11y_dirty() {
                                sw.sync_a11y_state(false);
                            }
                            if allow_redraw {
                                sw.request_redraw();
                            }
                        }
                        Ok(false) => {
                            sw.sync_cursor_state();
                            let demand = sw.session.next_tick_demand();
                            if demand != nativeview_engine::TickDemand::Idle {
                                sw.set_tick_demand(demand, std::time::Instant::now());
                            }
                        }
                        Err(err) => eprintln!("[nativeview-backend-skia-desktop] pointer move error: {err}"),
                    }
                }
                sw.pending_input.swap_wheels(&mut wheel_scratch);
                if !wheel_scratch.is_empty() {
                    match sw.session.handle_coalesced_wheels(&wheel_scratch) {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule |= exhausted;
                            sw.sync_ime_state();
                            sw.sync_a11y_state(false);
                            if allow_redraw {
                                sw.request_redraw();
                            }
                        }
                        Ok(false) => {
                            if allow_redraw && sw.session.needs_next_frame() {
                                sw.request_redraw();
                            }
                        }
                        Err(err) => eprintln!("[nativeview-backend-skia-desktop] scroll dispatch error: {err}"),
                    }
                    wheel_scratch.clear();
                }
            }
        }
        cursor_coalesced.clear();
        self.cursor_coalesced_scratch = cursor_coalesced;
        self.wheel_scratch = wheel_scratch;
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }

    /// Flushes coalesced `CursorMoved` and `MouseWheel` events across all open windows once per
    /// event-loop turn in `about_to_wait`, requesting redraws only for windows that actually changed.
    pub(crate) fn flush_all_pending_input(&mut self) {
        let pending_ids: Vec<WindowId> = self
            .windows
            .iter()
            .filter_map(|(&wid, sw)| sw.pending_input.has_pending().then_some(wid))
            .collect();
        for wid in pending_ids {
            self.flush_pending_input(wid, true);
        }
    }
}
