//! Keyboard shortcut dispatch (`KeyDown`), `Tab`/`Shift+Tab` traversal, and generic
//! focused-control editing delegation ([`nativeview_backend_skia::EditHandler`]) for
//! [`DesktopSession`].

use nativeview_abi::{EventBatchBuf, EventFlags, KeyOutcome, NodeId, TimestampUs, ROOT_NODE_ID};
use nativeview_backend_skia::{EditKeyInput, EditKeyOutcome, FocusModality, RetainedEditHost};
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
        if !key.is_empty() && let Some(res) = self.route_transient_overlay_key(key)? {
            return Ok(res);
        }
        let mut flags = EventFlags::from_modifiers(meta, ctrl, shift, alt, repeat);
        if composing {
            flags |= EventFlags::COMPOSING;
        }
        if in_text_input {
            flags |= EventFlags::IN_TEXT_INPUT;
        }
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        self.write_key(&mut batch, false, key, code, flags);
        self.dispatch_key(batch).map(|(handled, _)| handled)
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
        self.dispatch_key(batch).map(|(handled, _)| handled)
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

    /// Dispatches the key event [`Self::write_key`] wrote (none without a key or code:
    /// [`KeyOutcome::Unconsumed`]) and renders when it was handled; `batch` becomes the scratch
    /// batch again. The [`KeyOutcome`] is the app's own, captured before the render's post-commit
    /// dispatches (`Focus` / `Blur`, `LayoutEvent::Layout`) reach the app.
    fn dispatch_key(&mut self, batch: EventBatchBuf) -> Result<(bool, KeyOutcome), DesktopHostError> {
        let (handled, key_outcome) = match batch.as_validated().get(0) {
            Some(ev) if !(ev.key().is_empty() && ev.code().is_empty()) => self.dispatch_app_events_keyed(batch.as_validated()),
            _ => (false, KeyOutcome::Unconsumed),
        };
        self.event_batch_scratch = batch;
        if handled {
            self.render_and_rasterize()?;
        }
        Ok((handled, key_outcome))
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

    /// Handles a `winit` keyboard press in W3C `keydown` order: key interceptors, the app's
    /// `KeyDown` (full logical + physical W3C key), then, unless a listener called
    /// `prevent_default()`, the default action: focused editable-node editing through registered
    /// `EditHandler` leaves, else `Tab` / `Shift+Tab` keyboard-modality focus traversal.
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
        // One key down: the interceptors read it, then the app gets it (one encode, one clock
        // read, as without interceptors).
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        self.write_key(&mut batch, false, key_str, code, flags);
        let routed = batch.as_validated().get(0).and_then(|ev| self.intercept_key_down(&ev));
        if let Some(routed) = routed {
            self.event_batch_scratch = batch;
            return routed;
        }
        if !is_modifier_only && !key_str.is_empty() && let Some(changed) = self.route_transient_overlay_key(key_str)? {
            self.event_batch_scratch = batch;
            return Ok(changed);
        }
        let key = FocusedKey { key: key_str, code, text, flags, meta, ctrl, shift, alt, is_repeat };
        // An IME composition owns its keys (browsers flag them `isComposing` and the web host
        // never dispatches them): the focused editor sees them before the app.
        if ime_composing && self.focused_editable().is_some() {
            self.event_batch_scratch = batch;
            return self.run_key_default(&key, false);
        }
        // W3C `keydown` order: the app's `KeyDown` first, then the engine default (text edit,
        // `Tab` focus traversal) unless a listener called `prevent_default()`.
        let (app_handled, key_outcome) = self.dispatch_key(batch)?;
        if key_outcome.prevents_default() {
            return Ok(true);
        }
        Ok(self.run_key_default(&key, true)? || app_handled)
    }

    /// Routes a key press to an open [`TransientOverlayHost`], returning `Some(changed)` when
    /// consumed by the active overlay.
    fn route_transient_overlay_key(&mut self, key_str: &str) -> Result<Option<bool>, DesktopHostError> {
        if !self.transient_overlay.as_ref().is_some_and(|o| o.is_open()) {
            return Ok(None);
        }
        let mut events = EventBatchBuf::with_capacity(4, 32);
        let outcome = self
            .transient_overlay
            .as_mut()
            .expect("checked is_some")
            .handle_key(key_str, self.surface_id, TimestampUs(now_us()), &mut events);
        if !outcome.consumed {
            return Ok(None);
        }
        self.finalize_input_turn(&mut events, outcome.visual_changed).map(Some)
    }

    /// The focused node when it is an editable control (`EditHandler`).
    fn focused_editable(&self) -> Option<NodeId> {
        let backend = self.replica.backend();
        backend.focused_node().filter(|&id| backend.is_editable_node(self.replica.store(), id))
    }

    /// The engine default action of a key down: the focused editable control's edit (insert,
    /// delete, caret / selection, clipboard, `Submit`, IME cancel), else unmodified `Tab` /
    /// `Shift+Tab` focus traversal. `app_saw_key`: the app already got the `KeyDown`, so a key
    /// the control forwards is not dispatched again. Returns whether anything changed.
    fn run_key_default(&mut self, key: &FocusedKey<'_>, app_saw_key: bool) -> Result<bool, DesktopHostError> {
        if let Some(focused) = self.focused_editable()
            && let Some(changed) = self.edit_focused(focused, key, app_saw_key)?
        {
            return Ok(changed);
        }
        if !(key.meta || key.ctrl || key.alt)
            && let nv_runtime::RetainedKeyDirective::TraverseFocus(dir) =
                nv_runtime::classify_unconsumed_key(key.key, key.shift, true, 1)
        {
            return self.handle_tab_focus(dir == nativeview_abi::FocusMove::Prev);
        }
        Ok(false)
    }

    /// Runs `key` through the focused editable control (`EditHandler::handle_key`): `Some`
    /// with whether anything changed when the control handled or ignored it, `None` when it
    /// forwards the key (to the app, unless `app_saw_key`, and to `Tab` traversal).
    fn edit_focused(&mut self, focused: NodeId, key: &FocusedKey<'_>, app_saw_key: bool) -> Result<Option<bool>, DesktopHostError> {
        let FocusedKey { key: key_str, code, text, flags, meta, ctrl, shift, alt, is_repeat } = *key;
        let ts = TimestampUs(now_us());
        let surface_id = self.surface_id;
        let mut edit_events = EventBatchBuf::new();
        let edit_outcome = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.handle_focused_key(
                store,
                surface_id,
                ts,
                EditKeyInput { key: key_str, code, text, flags: flags | EventFlags::IN_TEXT_INPUT },
                &mut self.text_exchange,
                &mut edit_events,
            )
        };
        let Some(outcome) = edit_outcome else {
            return Ok(None);
        };
        let composing = flags.is_composing();
        match outcome {
            EditKeyOutcome::Consumed { visual_changed } => {
                if visual_changed {
                    self.mark_a11y_dirty(focused);
                }
                if !edit_events.is_empty() {
                    self.dispatch_and_redraw(&edit_events)?;
                } else if visual_changed {
                    self.rasterize_current();
                }
                Ok(Some(true))
            }
            EditKeyOutcome::EmitOrFallbackKeydown { key: fallback_key, visual_changed } => {
                if visual_changed {
                    self.mark_a11y_dirty(focused);
                }
                if self.dispatch_app_events(edit_events.as_validated()) {
                    self.render_and_rasterize()?;
                    return Ok(Some(true));
                }
                let handled = !app_saw_key && {
                    let fb = if code.is_empty() { fallback_key } else { code };
                    self.handle_keydown_ex(fallback_key, fb, meta, ctrl, shift, alt, is_repeat, false, true)?
                };
                if !handled && visual_changed {
                    self.rasterize_current();
                }
                Ok(Some(handled || visual_changed))
            }
            EditKeyOutcome::ForwardKeydown if app_saw_key => Ok(None),
            EditKeyOutcome::ForwardKeydown => {
                let fb = if code.is_empty() && key_str == nativeview_abi::CLOSE_KEY_ESCAPE { nativeview_abi::CLOSE_KEY_ESCAPE } else { code };
                self.handle_keydown_ex(key_str, fb, meta, ctrl, shift, alt, is_repeat, composing, true).map(Some)
            }
            EditKeyOutcome::Ignored => Ok(Some(false)),
        }
    }
}

/// One `winit` key press as the default actions read it.
#[derive(Clone, Copy)]
struct FocusedKey<'a> {
    key: &'a str,
    code: &'a str,
    text: Option<&'a str>,
    flags: EventFlags,
    meta: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
    is_repeat: bool,
}
