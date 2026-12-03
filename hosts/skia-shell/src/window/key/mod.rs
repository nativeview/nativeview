//! Keyboard shortcut dispatch (`KeyDown`/`Submit`/`Escape`), focused `TextInput` UAX #29
//! editing, BiDi visual caret movement, `Shift+Arrow`/`Shift+Home`/`Shift+End` selection,
//! and clipboard (`Ctrl/Cmd+C/X/V`) handling for [`DesktopSession`].

use nve_abi::{EventBatchBuf, EventFlags, NodeId, TextInputEvent, TimestampUs, ROOT_NODE_ID};
use nve_backend_skia::FocusModality;
#[cfg(test)]
use winit::keyboard::NativeKeyCode;
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

mod code;
pub(crate) mod routing;
#[cfg(test)]
mod tab_order_tests;

use code::{
    collect_tab_order, find_keydown_target_from, has_keydown_listener, winit_key_str,
    winit_physical_key_code,
};
use super::input::text_edit::{
    classify_focused_key, delete_backward, delete_forward, insert_text_at,
    sanitize_pasted_multiline, sanitize_pasted_single_line, FocusedKeyAction,
};
use super::session::{now_us, DesktopSession, ShellSkiaBackend};
use super::{DesktopApp, DesktopHostError};

fn move_caret_visual(backend: &ShellSkiaBackend, text: &str, caret: usize, delta: i32) -> usize {
    let shaped = backend.text_engine().shape_single_line(
        text,
        14.0,
        nve_backend_skia::DEFAULT_FONT_WEIGHT,
    );
    shaped.move_caret_visual(text, caret, delta)
}

impl<A: DesktopApp> DesktopSession<A> {
    /// Dispatches a direct typed `InteractionEvent::KeyDown` event targeting `target` (or its
    /// nearest ancestor with a `KeyDown`/`KeyUp` listener; never hijacking an unrelated focused
    /// sibling).
    pub(super) fn handle_keydown_for_target(
        &mut self,
        target: NodeId,
        key: &str,
        meta: bool,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Result<bool, DesktopHostError> {
        if key.is_empty() {
            return Ok(false);
        }
        let store = self.replica.store();
        let mut node_id = target;
        let mut cur = target;
        for _ in 0..nve_layout::MAX_TREE_DEPTH {
            if store.is_live(cur) && has_keydown_listener(store, cur) {
                node_id = cur;
                break;
            }
            let Some(parent) = store.parent(cur) else {
                break;
            };
            if parent == cur {
                break;
            }
            cur = parent;
        }
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        batch.push_key_down(
            self.surface_id,
            node_id,
            TimestampUs(now_us()),
            key,
            "",
            EventFlags::from_modifiers(meta, ctrl, shift, alt, false),
            0,
        );
        let handled = self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        if handled {
            self.render_and_rasterize()?;
        }
        Ok(handled)
    }

    /// Dispatches a direct typed `InteractionEvent::KeyDown` event targeting the focused node (or
    /// `NodeId::ROOT` when unfocused, letting `DioxusSurface` bubble or fall back to `Shortcuts`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_keydown_ex(
        &mut self,
        key: &str,
        code: &str,
        meta: bool,
        ctrl: bool,
        shift: bool,
        alt: bool,
        repeat: bool,
        composing: bool,
        in_text_input: bool,
    ) -> Result<bool, DesktopHostError> {
        let mut flags = EventFlags::from_modifiers(meta, ctrl, shift, alt, repeat);
        if composing {
            flags |= EventFlags::COMPOSING;
        }
        if in_text_input {
            flags |= EventFlags::IN_TEXT_INPUT;
        }
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        self.write_key_down(&mut batch, key, code, flags);
        self.dispatch_key_down(batch)
    }

    /// Writes one key down targeting the focused node's nearest key listener (or `ROOT`) into
    /// `batch` (cleared first).
    fn write_key_down(&self, batch: &mut EventBatchBuf, key: &str, code: &str, flags: EventFlags) {
        let node_id = match self.replica.backend().focused_node() {
            Some(focused) if self.replica.store().is_live(focused) => {
                find_keydown_target_from(self.replica.store(), focused)
            }
            _ => ROOT_NODE_ID,
        };
        batch.clear();
        batch.push_key_down(self.surface_id, node_id, TimestampUs(now_us()), key, code, flags, 0);
    }

    /// Dispatches the key down [`Self::write_key_down`] wrote (none without a key or code) and
    /// renders when it was handled; `batch` becomes the scratch batch again.
    fn dispatch_key_down(&mut self, batch: EventBatchBuf) -> Result<bool, DesktopHostError> {
        let handled = batch
            .as_validated()
            .get(0)
            .is_some_and(|ev| !(ev.key().is_empty() && ev.code().is_empty()))
            && self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        if handled {
            self.render_and_rasterize()?;
        }
        Ok(handled)
    }

    /// Dispatches a direct typed `InteractionEvent::KeyDown` event.
    #[cfg(test)]
    pub fn handle_keydown(
        &mut self,
        key: &str,
        meta: bool,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Result<bool, DesktopHostError> {
        self.handle_keydown_ex(key, "", meta, ctrl, shift, alt, false, false, false)
    }

    pub(super) fn handle_tab_focus(&mut self, reverse: bool) -> Result<bool, DesktopHostError> {
        // The scene's topmost modal (what the runtime publishes as the `topmost_modal` fact).
        let backend = self.replica.backend();
        let store = self.replica.store();
        let scene = backend.layout_tree().scene();
        let modal = scene.topmost_modal();
        let order = if let Some(modal_id) = modal {
            let overlays = scene.open_overlays();
            if let Some(first) = overlays.iter().position(|o| o.node == modal_id) {
                let mut combined = Vec::new();
                for ov in &overlays[first..] {
                    for id in collect_tab_order(backend, store, ov.node) {
                        if !combined.contains(&id) {
                            combined.push(id);
                        }
                    }
                }
                combined
            } else {
                collect_tab_order(backend, store, modal_id)
            }
        } else {
            collect_tab_order(backend, store, NodeId::ROOT)
        };
        if order.is_empty() {
            // Active modal traps Tab even when it has zero focusable descendants.
            return Ok(modal.is_some());
        }
        let cur = backend.focused_node();
        let next = match cur.and_then(|id| order.iter().position(|&n| n == id)) {
            Some(idx) if reverse => order[(idx + order.len() - 1) % order.len()],
            Some(idx) => order[(idx + 1) % order.len()],
            None if reverse => order[order.len() - 1],
            None => order[0],
        };
        self.focus_node_with_modality(Some(next), FocusModality::Keyboard)
    }

    /// Test helper forwarding a non-repeat `winit` keyboard press to
    /// [`Self::handle_keyboard_input_with_repeat`].
    #[cfg(test)]
    pub fn handle_keyboard_input(
        &mut self,
        key: &Key,
        text: Option<&str>,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.handle_keyboard_input_with_repeat(key, text, modifiers, false)
    }

    /// Handles a `winit` keyboard press without an explicit physical key code.
    #[cfg(test)]
    pub fn handle_keyboard_input_with_repeat(
        &mut self,
        key: &Key,
        text: Option<&str>,
        modifiers: ModifiersState,
        is_repeat: bool,
    ) -> Result<bool, DesktopHostError> {
        self.handle_keyboard_input_ex(
            key,
            PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
            text,
            modifiers,
            is_repeat,
        )
    }

    /// Handles a `winit` keyboard press with full logical + physical W3C key forwarding,
    /// `Tab`/`Shift+Tab` keyboard-modality focus traversal, focused `TextInput` UAX #29 editing,
    /// clipboard (`Ctrl/Cmd+C/X/V`), `Cmd/Ctrl+A`, `Enter` -> `"submit"`, and non-blurring `Escape`.
    pub fn handle_keyboard_input_ex(
        &mut self,
        key: &Key,
        physical: PhysicalKey,
        text: Option<&str>,
        modifiers: ModifiersState,
        is_repeat: bool,
    ) -> Result<bool, DesktopHostError> {
        self.reset_multi_click();
        let is_modifier_only = matches!(
            key,
            Key::Named(
                NamedKey::Shift
                    | NamedKey::Control
                    | NamedKey::Alt
                    | NamedKey::AltGraph
                    | NamedKey::Super
                    | NamedKey::Meta
                    | NamedKey::CapsLock
                    | NamedKey::NumLock
                    | NamedKey::ScrollLock
                    | NamedKey::Fn
                    | NamedKey::FnLock
                    | NamedKey::Symbol
                    | NamedKey::SymbolLock
            )
        );
        if !is_modifier_only {
            self.replica
                .backend_mut()
                .record_input_modality(FocusModality::Keyboard);
        }
        let meta = modifiers.super_key();
        let ctrl = modifiers.control_key();
        let shift = modifiers.shift_key();
        let alt = modifiers.alt_key();
        let code = winit_physical_key_code(physical);
        let ime_composing = self.replica.backend().focus_state().ime_preedit.is_some();

        let mut flags = EventFlags::from_modifiers(meta, ctrl, shift, alt, is_repeat);
        if ime_composing {
            flags |= EventFlags::COMPOSING;
        }
        // One key down: the interceptors read it, and the app gets it when they pass it on and
        // no text control is focused (one encode, one clock read, as without interceptors).
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        self.write_key_down(&mut batch, winit_key_str(key).unwrap_or(""), code, flags);
        let routed = batch.as_validated().get(0).and_then(|ev| self.intercept_key_down(&ev));
        let focused_text = self
            .replica
            .backend()
            .focused_node()
            .filter(|&id| self.replica.backend().is_text_input(self.replica.store(), id));
        let Some(focused_id) = focused_text.filter(|_| routed.is_none()) else {
            return match routed {
                Some(routed) => {
                    self.event_batch_scratch = batch;
                    routed
                }
                None => self.dispatch_key_down(batch),
            };
        };
        self.event_batch_scratch = batch;

        let sid = focused_id;
        let current = self
            .replica
            .backend()
            .text_input_value(self.replica.store(), sid)
            .unwrap_or_default();
        let caret = self.replica.backend().focus_state().caret_byte_index;
        let anchor = self.replica.backend().focus_state().selection_anchor;
        let selection = self.replica.backend().focus_state().selection_range();
        let selected_slice = selection
            .and_then(|(s, e)| current.get(s..e))
            .map(str::to_owned);

        match classify_focused_key(key, physical, text, modifiers) {
            FocusedKeyAction::Insert(inserted) => {
                let comp_end = self
                    .replica
                    .backend()
                    .focus_state()
                    .ime_preedit
                    .is_some()
                    .then(String::new);
                let (next_val, next_caret) = insert_text_at(&current, caret, selection, &inserted);
                self.emit_text_change(focused_id, next_val, next_caret, comp_end)
            }
            FocusedKeyAction::Backspace => {
                if self.replica.backend().focus_state().ime_preedit.is_some() {
                    {
                        let (store, backend) = self.replica.store_and_backend_mut();
                        backend.set_ime_preedit(store, None, None);
                    }
                    let mut events = EventBatchBuf::with_capacity(1, 0);
                    self.push_composition_event(
                        &mut events,
                        focused_id,
                        TimestampUs(now_us()),
                        TextInputEvent::CompositionEnd,
                        "",
                    );
                    self.dispatch_and_redraw(&events)?;
                    return Ok(true);
                }
                let Some((next_val, next_caret)) = delete_backward(&current, caret, selection)
                else {
                    return Ok(false);
                };
                self.emit_text_change(focused_id, next_val, next_caret, None)
            }
            FocusedKeyAction::Delete => {
                let Some((next_val, next_caret)) = delete_forward(&current, caret, selection)
                else {
                    return Ok(false);
                };
                self.emit_text_change(focused_id, next_val, next_caret, None)
            }
            FocusedKeyAction::MoveLeft => {
                if self.replica.backend().focus_state().ime_preedit.is_some() {
                    return Ok(false);
                }
                let next_caret = match selection {
                    Some((s, _)) => s,
                    None => move_caret_visual(self.replica.backend(), &current, caret, -1),
                };
                let changed = next_caret != caret || selection.is_some();
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, next_caret, next_caret);
                }
                if changed {
                    self.mark_a11y_dirty(focused_id);
                    self.rasterize_current();
                }
                Ok(changed)
            }
            FocusedKeyAction::MoveRight => {
                if self.replica.backend().focus_state().ime_preedit.is_some() {
                    return Ok(false);
                }
                let next_caret = match selection {
                    Some((_, e)) => e,
                    None => move_caret_visual(self.replica.backend(), &current, caret, 1),
                };
                let changed = next_caret != caret || selection.is_some();
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, next_caret, next_caret);
                }
                if changed {
                    self.mark_a11y_dirty(focused_id);
                    self.rasterize_current();
                }
                Ok(changed)
            }
            FocusedKeyAction::MoveHome => {
                let changed = caret != 0 || selection.is_some();
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, 0, 0);
                }
                if changed {
                    self.mark_a11y_dirty(focused_id);
                    self.rasterize_current();
                }
                Ok(changed)
            }
            FocusedKeyAction::MoveEnd => {
                let end = current.len();
                let changed = caret != end || selection.is_some();
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, end, end);
                }
                if changed {
                    self.mark_a11y_dirty(focused_id);
                    self.rasterize_current();
                }
                Ok(changed)
            }
            FocusedKeyAction::SelectLeft => {
                if self.replica.backend().focus_state().ime_preedit.is_some() {
                    return Ok(false);
                }
                let next_caret = move_caret_visual(self.replica.backend(), &current, caret, -1);
                if next_caret == caret {
                    return Ok(false);
                }
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, next_caret, anchor);
                }
                self.mark_a11y_dirty(focused_id);
                self.rasterize_current();
                Ok(true)
            }
            FocusedKeyAction::SelectRight => {
                if self.replica.backend().focus_state().ime_preedit.is_some() {
                    return Ok(false);
                }
                let next_caret = move_caret_visual(self.replica.backend(), &current, caret, 1);
                if next_caret == caret {
                    return Ok(false);
                }
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, next_caret, anchor);
                }
                self.mark_a11y_dirty(focused_id);
                self.rasterize_current();
                Ok(true)
            }
            FocusedKeyAction::SelectHome => {
                if caret == 0 {
                    return Ok(false);
                }
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, 0, anchor);
                }
                self.mark_a11y_dirty(focused_id);
                self.rasterize_current();
                Ok(true)
            }
            FocusedKeyAction::SelectEnd => {
                let end = current.len();
                if caret == end {
                    return Ok(false);
                }
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, end, anchor);
                }
                self.mark_a11y_dirty(focused_id);
                self.rasterize_current();
                Ok(true)
            }
            FocusedKeyAction::SelectAll => {
                let end = current.len();
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_caret_and_selection(store, end, 0);
                }
                self.mark_a11y_dirty(focused_id);
                self.rasterize_current();
                Ok(true)
            }
            FocusedKeyAction::Copy => {
                if self
                    .replica
                    .backend()
                    .is_secure_text_input(self.replica.store(), sid)
                {
                    return Ok(false);
                }
                if let Some(selected) = selected_slice {
                    self.clipboard.set_text(&selected);
                    return Ok(true);
                }
                Ok(false)
            }
            FocusedKeyAction::Cut => {
                let Some((s, e)) = selection else {
                    return Ok(false);
                };
                if !self
                    .replica
                    .backend()
                    .is_secure_text_input(self.replica.store(), sid)
                    && let Some(selected) = selected_slice
                {
                    self.clipboard.set_text(&selected);
                }
                let Some((next_val, next_caret)) = delete_backward(&current, caret, Some((s, e)))
                else {
                    return Ok(false);
                };
                self.emit_text_change(focused_id, next_val, next_caret, None)
            }
            FocusedKeyAction::Paste => {
                let Some(raw_clip) = self.clipboard.get_text() else {
                    return Ok(false);
                };
                let sanitized = if self
                    .replica
                    .backend()
                    .is_multiline_text_input(self.replica.store(), sid)
                {
                    sanitize_pasted_multiline(&raw_clip)
                } else {
                    sanitize_pasted_single_line(&raw_clip)
                };
                if sanitized.is_empty() {
                    return Ok(false);
                }
                let comp_end = self
                    .replica
                    .backend()
                    .focus_state()
                    .ime_preedit
                    .is_some()
                    .then(String::new);
                let (next_val, next_caret) =
                    insert_text_at(&current, caret, selection, &sanitized);
                self.emit_text_change(focused_id, next_val, next_caret, comp_end)
            }
            FocusedKeyAction::Submit => {
                let had_preedit = self.replica.backend().focus_state().ime_preedit.is_some();
                {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.set_ime_preedit(store, None, None);
                }
                let ts = TimestampUs(now_us());
                let mut events = EventBatchBuf::with_capacity(2, current.len());
                if had_preedit {
                    self.push_composition_event(
                        &mut events,
                        focused_id,
                        ts,
                        TextInputEvent::CompositionEnd,
                        "",
                    );
                }
                events.push_submit(self.surface_id, focused_id, ts, &current);
                if self.dispatch_app_events(events.as_validated()) {
                    self.render_and_rasterize()?;
                    Ok(true)
                } else {
                    self.handle_keydown_ex(
                        "Enter",
                        if code.is_empty() { "Enter" } else { code },
                        meta,
                        ctrl,
                        shift,
                        alt,
                        is_repeat,
                        false,
                        true,
                    )
                }
            }
            FocusedKeyAction::Escape => {
                if self.replica.backend().focus_state().ime_preedit.is_some() {
                    {
                        let (store, backend) = self.replica.store_and_backend_mut();
                        backend.set_ime_preedit(store, None, None);
                    }
                    let mut events = EventBatchBuf::with_capacity(1, 0);
                    self.push_composition_event(
                        &mut events,
                        focused_id,
                        TimestampUs(now_us()),
                        TextInputEvent::CompositionEnd,
                        "",
                    );
                    self.dispatch_and_redraw(&events)?;
                    return Ok(true);
                }
                self.handle_keydown_ex(
                    nve_abi::CLOSE_KEY_ESCAPE,
                    if code.is_empty() { winit_physical_key_code(PhysicalKey::Code(KeyCode::Escape)) } else { code },
                    meta,
                    ctrl,
                    shift,
                    alt,
                    is_repeat,
                    false,
                    true,
                )
            }
            FocusedKeyAction::ForwardKeydown => {
                let key_str = winit_key_str(key).unwrap_or("");
                self.handle_keydown_ex(
                    key_str,
                    code,
                    meta,
                    ctrl,
                    shift,
                    alt,
                    is_repeat,
                    ime_composing,
                    true,
                )
            }
            FocusedKeyAction::None => Ok(false),
        }
    }
}
