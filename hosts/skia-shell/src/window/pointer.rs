//! Pointer lifecycle (`PointerDown`, `PointerMove`, `PointerUp`, `PointerEnter`, `PointerLeave`,
//! `PointerCancel`), declarative synchronous pointer capture (`OnPrimaryDown`), `Press`-on-release,
//! and OS window blur cancellation for [`DesktopSession`].

use nve_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, TextInputEvent, TimestampUs,
    NVE_POINTER_TYPE_MOUSE,
};
use nve_backend_skia::{FocusModality, InteractionState};
use nve_tables::tables::Overlay;
use winit::keyboard::ModifiersState;

use super::input::hit_test_focusable;
pub(super) use super::pointer_helpers::mouse_button_code;
use super::pointer_helpers::{
    button_mask, find_capture_target, has_ancestor_listener, has_direct_listener, is_node_within,
    is_subtree_disabled, is_within_anchor, pointer_flags,
};
use super::session::{now_us, DesktopSession};
use super::{DesktopApp, DesktopHostError};

const PRIMARY_POINTER_ID: u32 = 1;

impl<A: DesktopApp> DesktopSession<A> {
    /// Pushes a primary-mouse pointer event for `target` with the current button mask. When
    /// `capture_owner` is set, attaches `EventFlags::TARGET_LOCAL_NORM` coordinates normalized to
    /// the capture owner's rect (not the hit node), so captured drags map 1:1 onto e.g. a slider
    /// track even while the pointer is outside it.
    #[allow(clippy::too_many_arguments)]
    fn push_mouse(
        &self,
        events: &mut EventBatchBuf,
        target: NodeId,
        ts: TimestampUs,
        kind: InteractionEvent,
        x: f32,
        y: f32,
        flags: EventFlags,
        capture_owner: Option<NodeId>,
    ) {
        let norm = capture_owner.and_then(|owner| {
            let (store, backend) = (self.replica.store(), self.replica.backend());
            let r = backend
                .visual_rect_of(store, owner)
                .or_else(|| backend.layout_tree().layout_of(owner))?;
            nve_abi::target_local_norm(r.x, r.y, r.width, r.height, x, y)
        });
        events.push_pointer_ex_norm(
            self.surface_id,
            target,
            ts,
            kind,
            x,
            y,
            PRIMARY_POINTER_ID,
            self.pointer_buttons,
            NVE_POINTER_TYPE_MOUSE,
            flags,
            norm,
        );
    }

    fn active_captured_node(&mut self) -> Option<NodeId> {
        let cap = self.replica.backend().captured_node()?;
        let store = self.replica.store();
        if !store.is_live(cap) || is_subtree_disabled(store, cap) {
            let _ = self
                .replica
                .backend_mut()
                .release_pointer_capture(PRIMARY_POINTER_ID);
            return None;
        }
        Some(cap)
    }

    fn push_hover_transitions(
        &self,
        events: &mut EventBatchBuf,
        ts: TimestampUs,
        x: f32,
        y: f32,
        buttons: u16,
        modifiers: ModifiersState,
    ) {
        let store = self.replica.store();
        let tracker = self.replica.backend().interaction_tracker();
        let nb_flags = pointer_flags(modifiers, 0, EventFlags::NO_BUBBLE);
        for &ex_id in tracker.exited() {
            if has_direct_listener(store, ex_id, InteractionEvent::PointerLeave) {
                events.push_pointer_ex(
                    self.surface_id,
                    ex_id,
                    ts,
                    InteractionEvent::PointerLeave,
                    x,
                    y,
                    PRIMARY_POINTER_ID,
                    buttons,
                    NVE_POINTER_TYPE_MOUSE,
                    nb_flags,
                );
            }
        }
        for &en_id in tracker.entered() {
            if has_direct_listener(store, en_id, InteractionEvent::PointerEnter) {
                events.push_pointer_ex(
                    self.surface_id,
                    en_id,
                    ts,
                    InteractionEvent::PointerEnter,
                    x,
                    y,
                    PRIMARY_POINTER_ID,
                    buttons,
                    NVE_POINTER_TYPE_MOUSE,
                    nb_flags,
                );
            }
        }
    }

    /// Handles pointer button press at logical `(x, y)`: emits `PointerDown` (gated on listeners),
    /// activates primary declarative synchronous capture (`button == 0` + `OnPrimaryDown`), moves
    /// pointer-modality focus, and updates `TextInput` caret/multi-click/drag selection. Non-primary
    /// chorded buttons never clobber primary `:active` or primary pointer capture.
    pub fn handle_pointer_down_logical(
        &mut self,
        x: f32,
        y: f32,
        button: u8,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.cursor_logical = (x, y);
        self.modifiers = modifiers;
        self.pointer_buttons |= button_mask(button);

        if self
            .inspector_flags()
            .contains(nve_backend_skia::InspectorFlags::PICKER_MODE)
        {
            if button == 0 {
                let _ = self.inspector_pin_at(x, y);
                self.picker_suppress_up = true;
                return Ok(true);
            }
            return Ok(false);
        }

        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(6, 0);
        let existing_capture = self.active_captured_node();

        if button != 0 {
            if let Some(cap_id) = existing_capture {
                if has_direct_listener(self.replica.store(), cap_id, InteractionEvent::PointerDown) {
                    self.push_mouse(
                        &mut events,
                        cap_id,
                        ts,
                        InteractionEvent::PointerDown,
                        x,
                        y,
                        pointer_flags(modifiers, button, EventFlags::CAPTURE | EventFlags::NO_BUBBLE),
                        Some(cap_id),
                    );
                }
            } else {
                let hit = self
                    .replica
                    .backend()
                    .hit_test_interaction(self.replica.store(), x, y)
                    .or_else(|| self.replica.backend().hit_test(self.replica.store(), x, y));
                if let Some(node_id) = hit
                    && has_ancestor_listener(
                        self.replica.store(),
                        node_id,
                        InteractionEvent::PointerDown,
                    )
                {
                    self.push_mouse(
                        &mut events,
                        node_id,
                        ts,
                        InteractionEvent::PointerDown,
                        x,
                        y,
                        pointer_flags(modifiers, button, EventFlags::EMPTY),
                        None,
                    );
                }
            }
            return self.finalize_input_turn(&events, false);
        }

        let prev_focus = self.replica.backend().focused_node();
        let had_preedit = self.replica.backend().focus_state().ime_preedit.is_some();
        let next_focus = hit_test_focusable(self.replica.store(), self.replica.backend(), x, y);
        let hit = self
            .replica
            .backend()
            .hit_test_interaction(self.replica.store(), x, y)
            .or_else(|| self.replica.backend().hit_test(self.replica.store(), x, y));

        // Top-layer overlay dismissal on primary pointer down outside the topmost open overlay:
        // - Geometric (transform-aware) containment prevents false dismissal on non-interactive
        //   padding/gaps inside a `Modal`, `Popover`, `Menu`, or `Combobox` listbox.
        // - Light-dismissing a `Popover`/`Menu` breaks immediately so an enclosing `Modal` is not
        //   also dismissed on the same pointerdown.
        {
            let store = self.replica.store();
            let backend = self.replica.backend();
            let scene = backend.layout_tree().scene();
            for &ro in scene.open_overlays().iter().rev() {
                let inside_overlay = hit.is_some_and(|h| is_node_within(store, h, ro.node))
                    || backend.overlay_contains_point(store, ro, x, y);
                if inside_overlay {
                    break;
                }
                if ro.is_modal {
                    if ro.light_dismiss {
                        events.push_custom_with_flags(
                            self.surface_id,
                            ro.node,
                            ts,
                            "close",
                            &[],
                            EventFlags::NO_BUBBLE,
                        );
                    }
                    break;
                }
                if ro.light_dismiss {
                    let on_anchor = store.try_row::<Overlay>(ro.node).is_some_and(|ov| {
                        let aid = ov.anchor_id();
                        hit.is_some_and(|h| is_within_anchor(store, h, aid))
                            || backend.anchor_contains_point(store, aid, x, y)
                    });
                    if !on_anchor {
                        events.push_custom_with_flags(
                            self.surface_id,
                            ro.node,
                            ts,
                            "close",
                            &[],
                            EventFlags::NO_BUBBLE,
                        );
                    }
                    break;
                }
            }
        }

        let mut visual_changed = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.pointer_down(store, x, y)
        };
        self.push_hover_transitions(&mut events, ts, x, y, self.pointer_buttons, modifiers);

        let mut captured_id = None;
        if let Some(hit_id) = hit
            && let Some(cap_id) = find_capture_target(self.replica.store(), hit_id)
        {
            self.replica
                .backend_mut()
                .set_pointer_capture(PRIMARY_POINTER_ID, cap_id);
            captured_id = Some(cap_id);
        }

        if let Some(node_id) = hit
            && has_ancestor_listener(self.replica.store(), node_id, InteractionEvent::PointerDown)
        {
            let extra = if captured_id.is_some() {
                EventFlags::CAPTURE
            } else {
                EventFlags::EMPTY
            };
            self.push_mouse(
                &mut events,
                node_id,
                ts,
                InteractionEvent::PointerDown,
                x,
                y,
                pointer_flags(modifiers, button, extra),
                captured_id,
            );
        }

        if prev_focus != next_focus
            || (next_focus.is_some()
                && self.replica.backend().interaction_tracker().focus_modality()
                    != FocusModality::Pointer)
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.set_focused_node_with_modality(store, next_focus, FocusModality::Pointer);
            visual_changed = true;
        }
        let resolved_next = self.replica.backend().focused_node();
        if resolved_next != prev_focus {
            visual_changed = true;
            if let Some(old_id) = prev_focus {
                if had_preedit {
                    self.push_composition_event(
                        &mut events,
                        old_id,
                        ts,
                        TextInputEvent::CompositionEnd,
                        "",
                    );
                }
                events.push_blur(self.surface_id, old_id, ts);
            }
            if let Some(new_id) = resolved_next {
                let fv = self
                    .replica
                    .backend()
                    .interaction_state(new_id)
                    .contains(InteractionState::FOCUS_VISIBLE);
                events.push_focus_with_flags(
                    self.surface_id,
                    new_id,
                    ts,
                    if fv {
                        EventFlags::FOCUS_VISIBLE
                    } else {
                        EventFlags::EMPTY
                    },
                );
            }
        }
        if self.update_text_click_selection(x, y, next_focus) {
            visual_changed = true;
        }
        if captured_id.is_none() && self.dragging_text_node.is_none() {
            self.maybe_begin_pending_drag(x, y);
        }

        self.finalize_input_turn(&events, visual_changed)
    }

    /// Performs a complete primary click (`PointerDown` followed by `PointerUp` + `Press`).
    #[cfg(test)]
    pub fn handle_click_logical(&mut self, x: f32, y: f32) -> Result<bool, DesktopHostError> {
        let mods = self.modifiers;
        let down = self.handle_pointer_down_logical(x, y, 0, mods)?;
        let up = self.handle_pointer_up_logical_ex(x, y, 0, mods)?;
        Ok(down || up)
    }

    /// Updates hover/drag state at logical `(x, y)`, emitting non-bubbling `PointerLeave` /
    /// `PointerEnter` transitions and captured or listened `PointerMove` events. While pointer
    /// capture is active, background hit-testing is bypassed so hover never leaks mid-drag.
    pub fn handle_pointer_move_logical_with_mods(
        &mut self,
        x: f32,
        y: f32,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.cursor_logical = (x, y);
        self.modifiers = modifiers;
        if self
            .inspector_flags()
            .contains(nve_backend_skia::InspectorFlags::PICKER_MODE)
        {
            let prev = self
                .replica
                .backend()
                .inspector_state()
                .and_then(|s| s.hovered_node);
            let next = self.inspector_pick_at(x, y);
            return Ok(next != prev);
        }
        if let Some(changed) = self.handle_drag_pointer_move(x, y, modifiers)? {
            return Ok(changed);
        }
        let captured = self.active_captured_node();
        let mut visual_changed = if captured.is_some() {
            false
        } else {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.pointer_move(store, x, y)
        };

        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(8, 0);
        if let Some(cap_id) = captured {
            if has_direct_listener(self.replica.store(), cap_id, InteractionEvent::PointerMove) {
                self.push_mouse(
                    &mut events,
                    cap_id,
                    ts,
                    InteractionEvent::PointerMove,
                    x,
                    y,
                    pointer_flags(modifiers, 0, EventFlags::CAPTURE | EventFlags::NO_BUBBLE),
                    Some(cap_id),
                );
            }
        } else {
            self.push_hover_transitions(&mut events, ts, x, y, self.pointer_buttons, modifiers);
            let store = self.replica.store();
            if let Some(hit_id) = self.replica.backend().interaction_tracker().hovered()
                && has_ancestor_listener(store, hit_id, InteractionEvent::PointerMove)
            {
                self.push_mouse(
                    &mut events,
                    hit_id,
                    ts,
                    InteractionEvent::PointerMove,
                    x,
                    y,
                    pointer_flags(modifiers, 0, EventFlags::EMPTY),
                    None,
                );
            }
        }

        if let Some(node_id) = self.dragging_text_node {
            let is_valid = self.replica.backend().focused_node() == Some(node_id)
                && self
                    .replica
                    .backend()
                    .is_text_input(self.replica.store(), node_id);
            if !is_valid {
                self.dragging_text_node = None;
            } else if let Some(next_caret) = self
                .replica
                .backend()
                .cursor_index_at_x(self.replica.store(), node_id, x)
                && next_caret != self.replica.backend().focus_state().caret_byte_index
            {
                let anchor = self.replica.backend().focus_state().selection_anchor;
                let (store, backend) = self.replica.store_and_backend_mut();
                backend.set_caret_and_selection(store, next_caret, anchor);
                self.mark_a11y_dirty(node_id);
                visual_changed = true;
            }
        }

        self.finalize_input_turn(&events, visual_changed)
    }

    #[cfg(test)]
    pub fn handle_pointer_move_logical(&mut self, x: f32, y: f32) -> Result<bool, DesktopHostError> {
        let mods = self.modifiers;
        self.handle_pointer_move_logical_with_mods(x, y, mods)
    }

    /// Clears hover when the cursor leaves the window (preserving active pointer capture).
    pub fn handle_pointer_leave(&mut self) -> bool {
        let insp_changed = self.inspector_clear_hover();
        let (x, y) = self.cursor_logical;
        let visual_changed = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.pointer_leave(store)
        };
        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(4, 0);
        self.push_hover_transitions(&mut events, ts, x, y, self.pointer_buttons, self.modifiers);
        self.finalize_input_turn(&events, visual_changed)
            .unwrap_or(visual_changed)
            || insp_changed
    }

    /// Aborts any active pointer capture, drag, or `:active` state when entering `PICKER_MODE`.
    pub(super) fn cancel_active_pointer_for_picker(&mut self) -> Result<bool, DesktopHostError> {
        self.picker_suppress_up = false;
        let drag_cancelled = self.cancel_active_drag()?;
        let (x, y) = self.cursor_logical;
        self.dragging_text_node = None;
        self.pointer_buttons = 0;
        let captured = self.active_captured_node();
        let visual_changed = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.pointer_cancel(store)
        };
        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(4, 0);
        if let Some(cap_id) = captured
            && has_direct_listener(self.replica.store(), cap_id, InteractionEvent::PointerCancel)
        {
            events.push_pointer_cancel(
                self.surface_id,
                cap_id,
                ts,
                x,
                y,
                PRIMARY_POINTER_ID,
                pointer_flags(
                    self.modifiers,
                    0,
                    EventFlags::CAPTURE | EventFlags::NO_BUBBLE,
                ),
            );
        }
        self.push_hover_transitions(&mut events, ts, x, y, 0, self.modifiers);
        Ok(self.finalize_input_turn(&events, visual_changed)? || drag_cancelled)
    }

    /// Cancels active pointer capture and hover on OS window blur (`WindowEvent::Focused(false)`),
    /// emitting `PointerCancel` (`CAPTURE | NO_BUBBLE`) to the captured node when subscribed.
    pub fn handle_window_blur(&mut self) -> Result<bool, DesktopHostError> {
        let insp_changed = self.inspector_clear_hover();
        Ok(self.cancel_active_pointer_for_picker()? || insp_changed)
    }

    /// Releases a pointer button, emitting `PointerUp` (routed to the captured node if captured
    /// and gated on listeners) and `Press` on primary button release when `pointer_up_clicked`
    /// resolves a target. Non-primary releases never abort primary `:active` or primary capture.
    pub fn handle_pointer_up_logical_ex(
        &mut self,
        x: f32,
        y: f32,
        button: u8,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.cursor_logical = (x, y);
        self.modifiers = modifiers;
        self.pointer_buttons &= !button_mask(button);

        if button == 0 && self.picker_suppress_up {
            self.picker_suppress_up = false;
            return Ok(false);
        }
        if self
            .inspector_flags()
            .contains(nve_backend_skia::InspectorFlags::PICKER_MODE)
        {
            return Ok(false);
        }

        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(6, 0);
        let captured = self.active_captured_node();

        if button != 0 {
            if let Some(cap_id) = captured {
                if has_direct_listener(self.replica.store(), cap_id, InteractionEvent::PointerUp) {
                    self.push_mouse(
                        &mut events,
                        cap_id,
                        ts,
                        InteractionEvent::PointerUp,
                        x,
                        y,
                        pointer_flags(modifiers, button, EventFlags::CAPTURE | EventFlags::NO_BUBBLE),
                        Some(cap_id),
                    );
                }
            } else {
                let hit = self
                    .replica
                    .backend()
                    .hit_test_interaction(self.replica.store(), x, y)
                    .or_else(|| self.replica.backend().hit_test(self.replica.store(), x, y));
                if let Some(target_id) = hit
                    && has_ancestor_listener(
                        self.replica.store(),
                        target_id,
                        InteractionEvent::PointerUp,
                    )
                {
                    self.push_mouse(
                        &mut events,
                        target_id,
                        ts,
                        InteractionEvent::PointerUp,
                        x,
                        y,
                        pointer_flags(modifiers, button, EventFlags::EMPTY),
                        None,
                    );
                }
            }
            return self.finalize_input_turn(&events, false);
        }

        self.dragging_text_node = None;
        if let Some(changed) = self.handle_drag_pointer_up(x, y, modifiers)? {
            return Ok(changed);
        }
        let hit = self
            .replica
            .backend()
            .hit_test_interaction(self.replica.store(), x, y)
            .or_else(|| self.replica.backend().hit_test(self.replica.store(), x, y));
        let (clicked, visual_changed) = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.pointer_up_clicked(store, x, y)
        };
        self.push_hover_transitions(&mut events, ts, x, y, self.pointer_buttons, modifiers);

        if let Some(cap_id) = captured {
            if has_direct_listener(self.replica.store(), cap_id, InteractionEvent::PointerUp) {
                self.push_mouse(
                    &mut events,
                    cap_id,
                    ts,
                    InteractionEvent::PointerUp,
                    x,
                    y,
                    pointer_flags(modifiers, button, EventFlags::CAPTURE | EventFlags::NO_BUBBLE),
                    Some(cap_id),
                );
            }
        } else if let Some(target_id) = hit
            && has_ancestor_listener(self.replica.store(), target_id, InteractionEvent::PointerUp)
        {
            self.push_mouse(
                &mut events,
                target_id,
                ts,
                InteractionEvent::PointerUp,
                x,
                y,
                pointer_flags(modifiers, button, EventFlags::EMPTY),
                None,
            );
        }
        if let Some(clicked_id) = clicked {
            events.push_press(self.surface_id, clicked_id, ts, x, y);
        }
        self.finalize_input_turn(&events, visual_changed)
    }

    /// Finishes any in-progress mouse drag selection and releases primary press state.
    #[cfg(test)]
    pub fn handle_pointer_up_with_redraw(&mut self) -> bool {
        let (x, y) = self.cursor_logical;
        let mods = self.modifiers;
        self.handle_pointer_up_logical_ex(x, y, 0, mods)
            .unwrap_or(false)
    }

    /// Finishes any in-progress mouse drag selection and releases active press state.
    #[cfg(test)]
    pub fn handle_pointer_up_logical(&mut self) {
        let _ = self.handle_pointer_up_with_redraw();
    }
}
