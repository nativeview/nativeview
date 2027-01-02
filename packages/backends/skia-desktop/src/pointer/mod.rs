//! Pointer lifecycle (`PointerDown`, `PointerMove`, `PointerUp`, `PointerEnter`, `PointerLeave`,
//! `PointerCancel`), declarative synchronous pointer capture (`OnPrimaryDown`), `Press`-on-release,
//! and OS window blur cancellation for [`DesktopSession`].

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventValidationError, InteractionEvent, NodeId, NvPointerExt,
    NvPointerSample, RawPointerInput, TimestampUs, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_skia::{FocusModality, InteractionState, RetainedEditHost};
use nativeview_engine::tracker::PointerType;
use nativeview_engine::FocusPressSample;
use nativeview_layout::PointerResolution;
use winit::keyboard::ModifiersState;

use crate::input::press_focus_at;
pub(crate) use crate::pointer_helpers::pointer_btn_code;

pub(crate) mod helpers;
pub(crate) mod overlay_scrub;
use overlay_scrub::MOUSE;
pub(crate) mod trackpad;
#[cfg(test)]
mod click_count_tests;
#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod norm_tests;
#[cfg(test)]
mod top_layer_press_tests;
#[cfg(test)]
mod touch_tests;
#[cfg(test)]
mod trackpad_tests;

pub use crate::pointer_helpers::TouchPhase;
use crate::pointer_helpers::{mouse_move_coalesced_ext, pointer_btn_mask, pointer_flags};
use crate::session::{now_us, DesktopSession};
use crate::{DesktopApp, DesktopHostError};

impl<A: DesktopApp> DesktopSession<A> {
    /// Resolves one raw pointer sample through the core pointer stage
    /// (`nativeview_layout::LaidOutScene::apply_pointer` against the Skia hit test): the
    /// top-layer press, hit-test / W3C capture, the `PointerTable`, and the synthesized
    /// enter / leave / capture / `Press` events land in `events`.
    fn resolve_raw_pointer(
        &mut self,
        events: &mut EventBatchBuf,
        input: RawPointerInput,
        ext: Option<NvPointerExt>,
        coalesced: &[NvPointerSample],
    ) -> PointerResolution {
        self.resolve_raw_sample(events, |raw| raw.try_push_pointer_raw_ext(input, ext, coalesced))
    }

    /// Resolves the one raw sample `push` appends (a pointer or scrub through the core pointer
    /// stage, a `Magnify` / `Rotate` through the trackpad stage); a refused sample resolves to nothing. A
    /// sample that moved a scroll container repaints and resyncs its semantics.
    pub(crate) fn resolve_raw_sample(
        &mut self,
        events: &mut EventBatchBuf,
        push: impl FnOnce(&mut EventBatchBuf) -> Result<(), EventValidationError>,
    ) -> PointerResolution {
        let mut raw = std::mem::take(&mut self.raw_pointer_scratch);
        raw.clear();
        let pushed = push(&mut raw);
        let r = match (pushed, raw.as_validated().get(0)) {
            (Ok(()), Some(ev)) => {
                let (store, backend) = self.replica.store_and_backend_mut();
                let r = if ev.is_raw_trackpad() {
                    backend.resolve_trackpad(store, &ev, events)
                } else if ev.is_scrub_pointer() {
                    Some(backend.resolve_scrub_pointer(store, &ev, events))
                } else {
                    backend.resolve_pointer(store, &ev, events)
                };
                if !backend.last_physics_snapped_nodes().is_empty() {
                    let scene = backend.layout_tree().scene();
                    scene.push_scroll_snap_events(store, self.surface_id, ev.timestamp(), scene.last_physics_snapped_nodes(), false, events);
                    backend.clear_physics_snapped_nodes();
                }
                r.unwrap_or_default()
            }
            _ => PointerResolution::default(),
        };
        self.raw_pointer_scratch = raw;
        if r.scrolled {
            for i in 0..self.replica.backend().last_scroll_chain_clamped_changed().len() {
                let id = self.replica.backend().last_scroll_chain_clamped_changed()[i];
                self.mark_a11y_dirty(id);
            }
        }
        r
    }

    /// Resolves one mouse sample (pointer id 1) at `timestamp` with optional coalesced samples.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_mouse_coalesced_at(
        &mut self, events: &mut EventBatchBuf, kind: InteractionEvent, x: f32, y: f32,
        button: u8, modifiers: ModifiersState, timestamp: TimestampUs, coalesced: &[NvPointerSample],
    ) -> PointerResolution {
        let input = RawPointerInput {
            surface: self.surface_id, timestamp, event: kind, x, y, pointer_id: 1,
            buttons: self.pointer_buttons, pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: pointer_flags(modifiers, button, EventFlags::EMPTY),
        };
        let (ext, samples) = mouse_move_coalesced_ext(kind, coalesced);
        self.resolve_raw_pointer(events, input, ext, samples)
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_mouse_at(
        &mut self, events: &mut EventBatchBuf, kind: InteractionEvent, x: f32, y: f32,
        button: u8, modifiers: ModifiersState, timestamp: TimestampUs,
    ) -> PointerResolution {
        self.resolve_mouse_coalesced_at(events, kind, x, y, button, modifiers, timestamp, &[])
    }

    /// Resolves one mouse sample (pointer id 1) through the core pointer stage.
    #[inline]
    pub(crate) fn resolve_mouse(
        &mut self,
        events: &mut EventBatchBuf,
        kind: InteractionEvent,
        x: f32,
        y: f32,
        button: u8,
        modifiers: ModifiersState,
    ) -> PointerResolution {
        self.resolve_mouse_at(events, kind, x, y, button, modifiers, TimestampUs(now_us()))
    }

    /// Moves pointer-modality focus for a press on the deepest painted node `hit` (cancelling the old
    /// focus's composition, emitting `Blur` / `Focus`) and updates editable-control caret /
    /// selection; returns whether anything visual changed.
    fn apply_press_focus(
        &mut self,
        events: &mut EventBatchBuf,
        hit: Option<NodeId>,
        click_count: u32,
        x: f32,
        y: f32,
        ts: TimestampUs,
    ) -> bool {
        let mut visual_changed = false;
        let prev_focus = self.replica.backend().focused_node();
        let next_focus = press_focus_at(self.replica.store(), self.replica.backend(), hit);
        if let Some(old_id) = prev_focus
            && prev_focus != next_focus
        {
            self.replica.backend().cancel_focused_composition(old_id, self.surface_id, ts, events);
        }
        if prev_focus != next_focus
            || (next_focus.is_some()
                && self.replica.backend().interaction_tracker().focus_modality() != FocusModality::Pointer)
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.set_focused_node_with_modality(store, next_focus, FocusModality::Pointer);
            visual_changed = true;
        }
        let resolved_next = self.replica.backend().focused_node();
        if resolved_next != prev_focus {
            visual_changed = true;
            if let Some(old_id) = prev_focus {
                events.push_blur(self.surface_id, old_id, ts);
            }
            if let Some(new_id) = resolved_next {
                let fv = self.replica.backend().interaction_state(new_id).contains(InteractionState::FOCUS_VISIBLE);
                events.push_focus_with_flags(
                    self.surface_id,
                    new_id,
                    ts,
                    if fv { EventFlags::FOCUS_VISIBLE } else { EventFlags::EMPTY },
                );
            }
        }
        let sel_changed = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.handle_focused_pointer_down(
                store,
                self.surface_id,
                ts,
                next_focus,
                x,
                y,
                click_count,
                events,
            )
        };
        if sel_changed {
            if let Some(fid) = resolved_next {
                self.mark_a11y_dirty(fid);
            }
            visual_changed = true;
        }
        visual_changed
    }

    /// Handles pointer button press at logical `(x, y)` using current wall-clock time.
    pub fn handle_pointer_down_logical(
        &mut self,
        x: f32,
        y: f32,
        button: u8,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.handle_pointer_down_logical_at(x, y, button, modifiers, TimestampUs(now_us()))
    }

    /// Handles pointer button press at logical `(x, y)` with explicit arrival timestamp `ts`.
    pub fn handle_pointer_down_logical_at(
        &mut self,
        x: f32,
        y: f32,
        button: u8,
        modifiers: ModifiersState,
        ts: TimestampUs,
    ) -> Result<bool, DesktopHostError> {
        self.cursor_logical = (x, y);
        self.modifiers = modifiers;
        self.pointer_buttons |= pointer_btn_mask(button);

        if self.debug_overlay.is_pick_mode() {
            if button == 0 {
                let _ = self.debug_overlay_pin_at(x, y);
                self.picker_suppress_up = true;
                return Ok(true);
            }
            return Ok(false);
        }

        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let mut visual_changed = false;

        if self.is_scrubbing_overlay() {
            visual_changed |= self.cancel_overlay_scrub(&mut events);
        }
        if self.transient_overlay.as_ref().is_some_and(|o| o.is_open()) {
            if button == 2 {
                if let Some(ov) = self.transient_overlay.as_mut() {
                    visual_changed |= ov.dismiss(self.surface_id, ts, Some(&mut events));
                }
            } else if let Some(ov) = self.transient_overlay.as_mut() {
                let outcome = ov.handle_pointer_down_in_backend(
                    self.replica.backend(),
                    self.replica.store(),
                    x,
                    y,
                    button,
                    self.surface_id,
                    ts,
                    &mut events,
                );
                if outcome.consumed {
                    self.transient_overlay_mouse.mark_consumed_down(button);
                    let res = self.finalize_input_turn(&mut events, visual_changed || outcome.visual_changed);
                    self.event_batch_scratch = events;
                    return res;
                }
                visual_changed |= outcome.visual_changed;
            }
        }

        let r = self.resolve_mouse_at(&mut events, InteractionEvent::PointerDown, x, y, button, modifiers, ts);
        visual_changed |= r.changed || r.scrolled;
        let blocked_context = r.outcome.intersects(
            nativeview_layout::PointerOutcomeFlags::CONSUMED
                | nativeview_layout::PointerOutcomeFlags::MODAL_BARRIER
                | nativeview_layout::PointerOutcomeFlags::REFUSED,
        );
        if button == 2
            && !blocked_context
            && !events.as_validated().iter().any(|ev| ev.interaction() == Some(InteractionEvent::ContextMenu))
            && let Some(hit) = self.replica.backend().hit_test_any(self.replica.store(), x, y)
            && let Some(ov) = self.transient_overlay.as_mut()
            && ov.try_open_in_backend(
                self.replica.backend(),
                self.replica.store(),
                hit,
                x,
                y,
                self.viewport.width,
                self.viewport.height,
                self.surface_id,
                ts,
                &mut events,
                false,
            )
        {
            self.transient_overlay_mouse.mark_scrub_owner(button);
            let _ = self.scrub_overlay(&mut events, InteractionEvent::PointerDown, MOUSE, x, y);
            visual_changed = true;
        } else if button == 0 && !r.outcome.contains(nativeview_layout::PointerOutcomeFlags::CONSUMED) {
            // The press hit of the top-layer walk (deepest painted node) also decides press focus.
            visual_changed |= self.apply_press_focus(&mut events, r.painted, r.click_count, x, y, ts);
            if r.capture.is_none() && !self.replica.backend().is_dragging_selection() {
                if self.scene_selection_pointer_down(x, y, false, modifiers.shift_key()) {
                    visual_changed = true;
                } else {
                    self.maybe_begin_pending_drag(x, y);
                }
            }
        }
        let res = self.finalize_input_turn(&mut events, visual_changed);
        self.event_batch_scratch = events;
        res
    }

    /// Performs a complete primary click (`PointerDown` followed by `PointerUp` + `Press`).
    pub fn handle_click_logical(&mut self, x: f32, y: f32) -> Result<bool, DesktopHostError> {
        let mods = self.modifiers;
        let down = self.handle_pointer_down_logical(x, y, 0, mods)?;
        let up = self.handle_pointer_up_logical_ex(x, y, 0, mods)?;
        Ok(down || up)
    }

    /// Updates hover / drag state at logical `(x, y)` using current wall-clock time.
    pub fn handle_pointer_move_logical_with_mods(
        &mut self,
        x: f32,
        y: f32,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.handle_pointer_move_logical_with_mods_at(x, y, modifiers, TimestampUs(now_us()))
    }

    /// Updates hover / drag state at logical `(x, y)` with explicit arrival timestamp `ts`.
    pub fn handle_pointer_move_logical_with_mods_at(
        &mut self, x: f32, y: f32, modifiers: ModifiersState, ts: TimestampUs,
    ) -> Result<bool, DesktopHostError> {
        self.handle_pointer_move_logical_with_mods_coalesced_at(x, y, modifiers, ts, &[])
    }

    /// Updates hover / drag state at logical `(x, y)` with arrival timestamp `ts` and coalesced
    /// intermediate cursor samples queued since the previous flush.
    pub fn handle_pointer_move_logical_with_mods_coalesced_at(
        &mut self, x: f32, y: f32, modifiers: ModifiersState, ts: TimestampUs, coalesced: &[NvPointerSample],
    ) -> Result<bool, DesktopHostError> {
        self.cursor_logical = (x, y);
        self.modifiers = modifiers;
        if self.debug_overlay.is_pick_mode() {
            let prev = self.debug_overlay.hovered_node();
            let next = self.debug_overlay_pick_at(x, y);
            return Ok(next != prev);
        }
        let now_ms = self.monotonic_now_ms();
        if let Some(ov) = self.transient_overlay.as_mut()
            && ov.is_open()
        {
            let mut outcome = ov.handle_pointer_move_at(x, y, now_ms);
            if self.is_scrubbing_overlay() {
                outcome.visual_changed |= self.move_overlay_scrub(x, y)?;
            }
            if outcome.visual_changed {
                self.pixel_buffer_dirty = true;
                self.rasterize_current();
            }
            if outcome.consumed {
                return Ok(outcome.visual_changed);
            }
        }
        if let Some(changed) = self.handle_drag_pointer_move(x, y, modifiers)? {
            return Ok(changed);
        }
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let r = self.resolve_mouse_coalesced_at(&mut events, InteractionEvent::PointerMove, x, y, 0, modifiers, ts, coalesced);
        let mut visual_changed = r.changed || r.scrolled;
        if !r.outcome.contains(nativeview_layout::PointerOutcomeFlags::CONSUMED) {
            if self.canvas_selection.is_dragging() && (self.pointer_buttons & 1) != 0 {
                visual_changed |= self.scene_selection_pointer_move(x, y);
            }
            let drag_changed = {
                let (store, backend) = self.replica.store_and_backend_mut();
                backend.handle_focused_pointer_move(store, self.surface_id, ts, x, y, &mut events)
            };
            if let Some(node_id) = drag_changed {
                self.mark_a11y_dirty(node_id);
                visual_changed = true;
            }
        }

        let res = self.finalize_input_turn(&mut events, visual_changed);
        self.event_batch_scratch = events;
        res
    }

    /// Updates hover/drag/capture state at logical `(x, y)` using the session's last modifier state.
    pub fn handle_pointer_move_logical(&mut self, x: f32, y: f32) -> Result<bool, DesktopHostError> {
        let mods = self.modifiers;
        self.handle_pointer_move_logical_with_mods(x, y, mods)
    }

    /// Clears hover when the cursor leaves the window (preserving active pointer capture).
    pub fn handle_pointer_leave(&mut self) -> bool {
        let overlay_changed = self.debug_overlay_clear_hover();
        let (x, y) = self.cursor_logical;
        let mut events = EventBatchBuf::with_capacity(4, 0);
        let mods = self.modifiers;
        let visual_changed = self
            .resolve_mouse(&mut events, InteractionEvent::PointerLeave, x, y, 0, mods)
            .changed;
        self.finalize_input_turn(&mut events, visual_changed)
            .unwrap_or(visual_changed)
            || overlay_changed
    }

    /// Cancels every active pointer (W3C `pointercancel` + `lostpointercapture` per pointer),
    /// drag, and `:active` / `:hover` when entering pick mode.
    pub(crate) fn cancel_active_pointer_for_picker(&mut self) -> Result<bool, DesktopHostError> {
        self.picker_suppress_up = false;
        self.transient_overlay_mouse.clear();
        self.transient_overlay_touch = None;
        let drag_cancelled = self.cancel_active_drag()?;
        let (x, y) = self.cursor_logical;
        self.replica.backend().clear_focused_pointer_drag();
        self.focus_press.clear();
        self.scene_selection_pointer_up();
        self.pointer_buttons = 0;
        let mut events = EventBatchBuf::with_capacity(4, 0);
        let input = RawPointerInput {
            surface: self.surface_id,
            timestamp: TimestampUs(now_us()),
            event: InteractionEvent::PointerCancel,
            x,
            y,
            pointer_id: NV_POINTER_ID_ALL,
            buttons: 0,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: pointer_flags(self.modifiers, 0, EventFlags::EMPTY),
        };
        let r = self.resolve_raw_pointer(&mut events, input, None, &[]);
        Ok(self.finalize_input_turn(&mut events, r.changed)? || drag_cancelled)
    }

    /// Cancels every active pointer and hover on OS window unfocus (`WindowEvent::Focused(false)`).
    pub fn handle_window_unfocus(&mut self) -> Result<bool, DesktopHostError> {
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let transient_closed = self.transient_overlay.as_mut().is_some_and(|ov| {
            ov.dismiss(self.surface_id, TimestampUs(now_us()), Some(&mut events))
        });
        let transient_changed = if transient_closed {
            self.finalize_input_turn(&mut events, true)?
        } else {
            false
        };
        self.event_batch_scratch = events;
        let overlay_changed = self.debug_overlay_clear_hover();
        Ok(self.cancel_active_pointer_for_picker()? || overlay_changed || transient_changed)
    }

    /// Releases a pointer button using current wall-clock time.
    pub fn handle_pointer_up_logical_ex(
        &mut self,
        x: f32,
        y: f32,
        button: u8,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.handle_pointer_up_logical_ex_at(x, y, button, modifiers, TimestampUs(now_us()))
    }

    /// Releases a pointer button with explicit arrival timestamp `ts` so velocity trackers never
    /// count synchronous frame-render duration as a pointer pause before release.
    pub fn handle_pointer_up_logical_ex_at(
        &mut self,
        x: f32,
        y: f32,
        button: u8,
        modifiers: ModifiersState,
        ts: TimestampUs,
    ) -> Result<bool, DesktopHostError> {
        self.cursor_logical = (x, y);
        self.modifiers = modifiers;
        self.pointer_buttons &= !pointer_btn_mask(button);

        if let Some(is_scrub_owner) = self.transient_overlay_mouse.take_up(button) {
            if is_scrub_owner && self.is_scrubbing_overlay() {
                return self.release_overlay_scrub(x, y, button);
            }
            return Ok(false);
        }
        if button == 0 && self.picker_suppress_up {
            self.picker_suppress_up = false;
            return Ok(false);
        }
        if self.debug_overlay.is_pick_mode() {
            return Ok(false);
        }
        if button == 0 {
            self.replica.backend().clear_focused_pointer_drag();
            self.scene_selection_pointer_up();
            if let Some(changed) = self.handle_drag_pointer_up(x, y, modifiers)? {
                return Ok(changed);
            }
        }
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let r = self.resolve_mouse_at(&mut events, InteractionEvent::PointerUp, x, y, button, modifiers, ts);
        let res = self.finalize_input_turn(&mut events, r.changed);
        self.event_batch_scratch = events;
        res
    }

    /// Routes one winit touch contact (`WindowEvent::Touch`) at logical `(x, y)` through the core
    /// pointer stage: implicit capture, multi-touch `PointerTable` slots, primary-only `:active`
    /// and `Press`, and press focus when a finger lifts as a tap (`FocusPress`). A contact reports W3C
    /// `buttons = 1` while down. `pressure` (`0..=1`, when the device reports force) travels as
    /// `NvPointerExt`. Zero allocations per sample (reused batches).
    pub fn handle_touch_logical(
        &mut self,
        phase: TouchPhase,
        id: u64,
        x: f32,
        y: f32,
        pressure: Option<f32>,
    ) -> Result<bool, DesktopHostError> {
        self.handle_touch_logical_at(phase, id, x, y, pressure, TimestampUs(now_us()))
    }

    /// Touch sample with an explicit arrival timestamp captured before any synchronous flush.
    pub fn handle_touch_logical_at(
        &mut self,
        phase: TouchPhase,
        id: u64,
        x: f32,
        y: f32,
        pressure: Option<f32>,
        ts: TimestampUs,
    ) -> Result<bool, DesktopHostError> {
        if self.debug_overlay.is_pick_mode() {
            return Ok(false);
        }
        let kind = match phase {
            TouchPhase::Started => InteractionEvent::PointerDown,
            TouchPhase::Moved => InteractionEvent::PointerMove,
            TouchPhase::Ended => InteractionEvent::PointerUp,
            TouchPhase::Cancelled => InteractionEvent::PointerCancel,
        };
        // winit ids are per-contact and small; fold them into the 32-bit ABI id space, keeping
        // `NV_POINTER_ID_ALL` reserved.
        let pid = (id as u32 ^ (id >> 32) as u32).min(NV_POINTER_ID_ALL - 1);
        let sample = FocusPressSample { event: kind, id: pid, kind: PointerType::Touch, button: 0, at: [x, y], timestamp: ts };
        let is_press = self.focus_press.before(&sample, &self.replica.backend().gesture_settings());
        if let Some(res) = self.touch_overlay(kind, pid, x, y) {
            return res;
        }
        let ext = pressure
            .filter(|p| p.is_finite())
            .map(|p| NvPointerExt { pressure: p.clamp(0.0, 1.0), ..NvPointerExt::default() });
        let buttons = u16::from(matches!(phase, TouchPhase::Started | TouchPhase::Moved));
        let mut events = std::mem::take(&mut self.event_batch_scratch);
        events.clear();
        let input = RawPointerInput {
            surface: self.surface_id,
            timestamp: ts,
            event: kind,
            x,
            y,
            pointer_id: pid,
            buttons,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            flags: pointer_flags(self.modifiers, 0, EventFlags::EMPTY),
        };
        let mut visual_changed = false;
        if is_press {
            // The app hears where the focus goes before it hears of the release.
            let backend = self.replica.backend();
            let hit = backend.hit_test_any(self.replica.store(), x, y);
            let clicks = backend.interaction_tracker().click_count();
            visual_changed = self.apply_press_focus(&mut events, hit, clicks, x, y, ts);
            self.replica.backend().clear_focused_pointer_drag();
        }
        let r = self.resolve_raw_pointer(&mut events, input, ext, &[]);
        self.focus_press.after(&sample, r.outcome);
        // A core scroll drag (the gesture arena took the contact over) moved containers: their
        // `Scroll` events are already in `events`; repaint.
        visual_changed |= r.changed || r.scrolled;
        if kind == InteractionEvent::PointerDown
            && r.painted.is_some()
            && r.capture.is_none()
            && !r.outcome.contains(nativeview_layout::PointerOutcomeFlags::CONSUMED)
        {
            visual_changed |= self.scene_selection_pointer_down(x, y, true, false);
        } else if kind == InteractionEvent::PointerMove
            && self.canvas_selection.is_dragging()
            && !r.scrolled
            && !r.outcome.contains(nativeview_layout::PointerOutcomeFlags::CONSUMED)
        {
            visual_changed |= self.scene_selection_pointer_move(x, y);
        } else if matches!(kind, InteractionEvent::PointerUp | InteractionEvent::PointerCancel)
            && self.canvas_selection.is_dragging()
        {
            self.scene_selection_pointer_up();
        }
        let res = self.finalize_input_turn(&mut events, visual_changed);
        self.event_batch_scratch = events;
        Ok(res? || r.animating)
    }

    /// Finishes any in-progress mouse drag selection and releases primary press state.
    pub fn handle_pointer_up_with_redraw(&mut self) -> bool {
        let (x, y) = self.cursor_logical;
        let mods = self.modifiers;
        self.handle_pointer_up_logical_ex(x, y, 0, mods)
            .unwrap_or(false)
    }

    /// Finishes any in-progress mouse drag selection and releases active press state.
    pub fn handle_pointer_up_logical(&mut self) {
        let _ = self.handle_pointer_up_with_redraw();
    }
}
