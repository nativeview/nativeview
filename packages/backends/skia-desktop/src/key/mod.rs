//! Keyboard shortcut dispatch (`KeyDown`), `Tab`/`Shift+Tab` traversal, and generic
//! focused-control editing delegation ([`nativeview_backend_skia::SkiaEditHandler`]) for
//! [`DesktopSession`].

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, TimestampUs, ROOT_NODE_ID};
use nativeview_backend_skia::{EditKeyInput, EditKeyOutcome, FocusModality};
use winit::keyboard::{Key, ModifiersState, NamedKey, NativeKeyCode, PhysicalKey};

use nativeview_layout::{FocusMove, FocusTraversalPolicy, FocusTraverseFlags};

use crate::key_code::{
    find_keydown_target_from, has_keydown_listener, winit_key_str, winit_physical_key_code,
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
        for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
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
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: self.surface_id, node: node_id, timestamp: TimestampUs(now_us()), key, code: "", flags: EventFlags::from_modifiers(meta, ctrl, shift, alt, false), key_code: 0 });
        let handled = self.dispatch_app_events(batch.as_validated());
        self.event_batch_scratch = batch;
        if handled {
            self.render_and_rasterize()?;
        }
        Ok(handled)
    }

    /// Dispatches a direct typed `InteractionEvent::KeyDown` event targeting the focused node (or
    /// `NodeId::ROOT` when unfocused, letting `ReactiveSurface` bubble or fall back to global key targets).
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
        self.write_key(&mut batch, false, key, code, flags);
        self.dispatch_key_down(batch)
    }

    /// Dispatches a `KeyUp` to the target a key down would take (the focused node's nearest key
    /// listener, or `ROOT`), so apps see every press end like on the native hosts.
    pub fn handle_keyup(&mut self, key: &str, code: &str, modifiers: ModifiersState) -> Result<bool, DesktopHostError> {
        let flags = EventFlags::from_modifiers(
            modifiers.super_key(),
            modifiers.control_key(),
            modifiers.shift_key(),
            modifiers.alt_key(),
            false,
        );
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        self.write_key(&mut batch, true, key, code, flags);
        self.dispatch_key_down(batch)
    }

    /// [`Self::handle_keyup`] for a `winit` key release.
    pub fn handle_keyboard_release(
        &mut self,
        key: &Key,
        physical: PhysicalKey,
        modifiers: ModifiersState,
    ) -> Result<bool, DesktopHostError> {
        let key_str = winit_key_str(key).unwrap_or("");
        self.handle_keyup(key_str, winit_physical_key_code(physical), modifiers)
    }

    /// Writes one key down (or `up`) targeting the focused node's nearest key listener (or
    /// `ROOT`) into `batch` (cleared first).
    fn write_key(&self, batch: &mut EventBatchBuf, up: bool, key: &str, code: &str, flags: EventFlags) {
        let node_id = match self.replica.backend().focused_node() {
            Some(focused) if self.replica.store().is_connected(focused) => {
                find_keydown_target_from(self.replica.store(), focused)
            }
            _ => ROOT_NODE_ID,
        };
        batch.clear();
        let ts = TimestampUs(now_us());
        if up {
            batch.push_key_up(nativeview_abi::KeyEventInput { surface: self.surface_id, node: node_id, timestamp: ts, key, code, flags, key_code: 0 });
        } else {
            batch.push_key_down(nativeview_abi::KeyEventInput { surface: self.surface_id, node: node_id, timestamp: ts, key, code, flags, key_code: 0 });
        }
    }

    /// Dispatches the key event [`Self::write_key`] wrote (none without a key or code) and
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

    /// Installs a custom [`FocusTraversalPolicy`] on this session's scene.
    pub fn set_focus_traversal_policy(&mut self, policy: Box<dyn FocusTraversalPolicy>) {
        self.replica
            .backend_mut()
            .set_focus_traversal_policy(policy);
    }

    pub(crate) fn handle_tab_focus(&mut self, reverse: bool) -> Result<bool, DesktopHostError> {
        let dir = if reverse {
            FocusMove::Prev
        } else {
            FocusMove::Next
        };
        let current = self.replica.backend().focused_node();
        let outcome = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.traverse_focus(store, current, dir, FocusTraverseFlags::SCROLL_INTO_VIEW)
        };
        let Some(next) = outcome.target else {
            return Ok(outcome.trapped);
        };
        let changed = self.focus_node_with_modality(Some(next), FocusModality::Keyboard)?;
        if outcome.scrolled && !changed {
            self.rasterize_current();
        }
        Ok(changed || outcome.scrolled || outcome.trapped)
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

        let focused_id = self.replica.backend().focused_node();
        let in_text_input = focused_id
            .is_some_and(|fid| self.replica.backend().is_editable_node(self.replica.store(), fid));
        let mut flags = EventFlags::from_modifiers(meta, ctrl, shift, alt, is_repeat);
        if ime_composing {
            flags |= EventFlags::COMPOSING;
        }
        if in_text_input {
            flags |= EventFlags::IN_TEXT_INPUT;
        }
        // One key down: the interceptors read it, and the app gets it when they pass it on and
        // no editable control is focused (one encode, one clock read, as without interceptors).
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        self.write_key(&mut batch, false, key_str, code, flags);
        let routed = batch.as_validated().get(0).and_then(|ev| self.intercept_key_down(&ev));
        if let Some(routed) = routed {
            self.event_batch_scratch = batch;
            return routed;
        }
        // Re-read focus/editability after pass-through interceptors so any focus mutation inside
        // an interceptor is never shadowed by pre-interceptor locals.
        let focused_id = self.replica.backend().focused_node();
        let in_text_input = focused_id
            .is_some_and(|fid| self.replica.backend().is_editable_node(self.replica.store(), fid));
        if !in_text_input {
            return self.dispatch_key_down(batch);
        }
        flags |= EventFlags::IN_TEXT_INPUT;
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
                if visual_changed && let Some(fid) = focused_id { self.mark_a11y_dirty(fid); }
                if !edit_events.is_empty() {
                    self.dispatch_and_redraw(&edit_events)?;
                } else if visual_changed {
                    self.rasterize_current();
                }
                Ok(true)
            }
            EditKeyOutcome::EmitOrFallbackKeydown { key: fallback_key, visual_changed } => {
                if visual_changed && let Some(fid) = focused_id { self.mark_a11y_dirty(fid); }
                if self.dispatch_app_events(edit_events.as_validated()) {
                    self.render_and_rasterize()?;
                    Ok(true)
                } else {
                    let fb = if code.is_empty() { fallback_key } else { code };
                    let handled = self.handle_keydown_ex(fallback_key, fb, meta, ctrl, shift, alt, is_repeat, false, true)?;
                    if !handled && visual_changed { self.rasterize_current(); }
                    Ok(handled || visual_changed)
                }
            }
            EditKeyOutcome::ForwardKeydown => {
                let fb = if code.is_empty() && key_str == nativeview_abi::CLOSE_KEY_ESCAPE { nativeview_abi::CLOSE_KEY_ESCAPE } else { code };
                self.handle_keydown_ex(key_str, fb, meta, ctrl, shift, alt, is_repeat, ime_composing, true)
            }
            EditKeyOutcome::Ignored => Ok(false),
        }
    }
}
