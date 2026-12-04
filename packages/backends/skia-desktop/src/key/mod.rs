//! Keyboard shortcut dispatch (`KeyDown`), `Tab`/`Shift+Tab` traversal, and generic
//! focused-control editing delegation ([`nve_backend_skia::SkiaEditHandler`]) for
//! [`DesktopSession`].

use nve_abi::{EventBatchBuf, EventFlags, NodeId, TimestampUs, ROOT_NODE_ID};
use nve_backend_skia::{EditKeyInput, EditKeyOutcome, FocusModality};
use winit::keyboard::{Key, ModifiersState, NamedKey, NativeKeyCode, PhysicalKey};

use crate::key_code::{
    collect_tab_order, find_keydown_target_from, has_keydown_listener, winit_key_str,
    winit_physical_key_code,
};
use crate::session::{now_us, DesktopSession};
use crate::{DesktopApp, DesktopHostError};

pub(crate) mod code;
pub(crate) mod routing;
#[cfg(test)]
mod tab_order_tests;

impl<A: DesktopApp> DesktopSession<A> {
    /// Dispatches a direct typed `InteractionEvent::KeyDown` event targeting `target` (or its
    /// nearest ancestor with a `KeyDown`/`KeyUp` listener; never hijacking an unrelated focused
    /// sibling).
    pub(crate) fn handle_keydown_for_target(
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
    /// `NodeId::ROOT` when unfocused, letting `DioxusSurface` bubble or fall back to global key targets).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_keydown_ex(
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

    pub(crate) fn handle_tab_focus(&mut self, reverse: bool) -> Result<bool, DesktopHostError> {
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

    /// Helper forwarding a non-repeat `winit` keyboard press to
    /// [`Self::handle_keyboard_input_with_repeat`].
    pub fn handle_keyboard_input(
        &mut self,
        key: &Key,
        text: Option<&str>,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        self.handle_keyboard_input_with_repeat(key, text, modifiers, false)
    }

    /// Handles a `winit` keyboard press without an explicit physical key code.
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
    /// `Tab`/`Shift+Tab` keyboard-modality focus traversal, and focused editable-node dispatch
    /// through registered `SkiaEditHandler` leaves.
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
        let key_str = winit_key_str(key).unwrap_or("");
        let ime_composing = self.replica.backend().is_composing();

        let mut flags = EventFlags::from_modifiers(meta, ctrl, shift, alt, is_repeat);
        if ime_composing {
            flags |= EventFlags::COMPOSING;
        }
        // One key down: the interceptors read it, and the app gets it when they pass it on and
        // no editable control is focused (one encode, one clock read, as without interceptors).
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        self.write_key_down(&mut batch, key_str, code, flags);
        let routed = batch.as_validated().get(0).and_then(|ev| self.intercept_key_down(&ev));
        if let Some(routed) = routed {
            self.event_batch_scratch = batch;
            return routed;
        }
        let focused_id = self.replica.backend().focused_node();
        if focused_id.is_none_or(|fid| !self.replica.backend().is_editable_node(self.replica.store(), fid)) {
            return self.dispatch_key_down(batch);
        }
        let ts = TimestampUs(now_us());
        let surface_id = self.surface_id;
        let mut edit_events = EventBatchBuf::new();
        let edit_outcome = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.handle_focused_key(
                store,
                surface_id,
                ts,
                EditKeyInput {
                    key: key_str,
                    code,
                    text,
                    flags,
                },
                &mut self.text_exchange,
                &mut edit_events,
            )
        };
        let Some(outcome) = edit_outcome else {
            return self.dispatch_key_down(batch);
        };
        self.event_batch_scratch = batch;
        match outcome {
            EditKeyOutcome::Consumed { visual_changed } => {
                if visual_changed
                    && let Some(fid) = focused_id
                {
                    self.mark_a11y_dirty(fid);
                }
                if !edit_events.is_empty() {
                    self.dispatch_and_redraw(&edit_events)?;
                } else if visual_changed {
                    self.rasterize_current();
                }
                Ok(true)
            }
            EditKeyOutcome::EmitOrFallbackKeydown { key: fallback_key } => {
                if self.dispatch_app_events(edit_events.as_validated()) {
                    self.render_and_rasterize()?;
                    Ok(true)
                } else {
                    self.handle_keydown_ex(
                        fallback_key,
                        if code.is_empty() { fallback_key } else { code },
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
            EditKeyOutcome::ForwardKeydown => {
                let fallback_code = if code.is_empty() && key_str == nve_abi::CLOSE_KEY_ESCAPE {
                    "Escape"
                } else {
                    code
                };
                self.handle_keydown_ex(
                    key_str,
                    fallback_code,
                    meta,
                    ctrl,
                    shift,
                    alt,
                    is_repeat,
                    ime_composing,
                    true,
                )
            }
            EditKeyOutcome::Ignored => Ok(false),
        }
    }
}
