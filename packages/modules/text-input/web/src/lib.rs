//! Web DOM & SSR [`WebTableSystem`] leaf adapter for `nv.text_input` ([`TextInputWebSystem`]).
//!
//! Registering [`TextInputWebSystem::new`] onto a [`WebTableRegistry`](nativeview_backend_web::WebTableRegistry)
//! or [`WebBackend`](nativeview_backend_web::WebBackend) provides `<input>` / `<textarea>` tag resolution,
//! SSR attributes & `<textarea>` value text, live `wasm32` DOM sync with echo suppression, lazy
//! `input`/`composition*`/`submit`/`Enter` listeners, and 3-way SSR hydration reconciliation.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod spans;
pub mod sync;

use core::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_abi::hash::HashSet;
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{
    WebEventState, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
use nativeview_store::{NodeStore, NvTable, TableSlot};
use nativeview_text_input::{
    effective_multiline, is_password_input, InputKind, InputMode, TextInput, TextInputEvent,
    TextInputEventBufExt,
};

pub use spans::{
    active_spans, render_spans_backdrop_html, resolve_inherited_text_color, write_spans_inline_css,
};
pub use sync::{
    web_composition_cancel_on_blur, web_composition_end, web_composition_start,
    web_composition_update, ImeCompositionGuard, InputSyncTracker, IME_PROCESS_KEY_CODE,
};
#[cfg(target_arch = "wasm32")]
pub use sync::{read_dom_control_value, write_dom_control_value};

/// [`WebTableSystem`] plugin for [`TextInput`] (`nv.text_input`).
///
/// Cloning shares the underlying [`InputSyncTracker`] and [`ImeCompositionGuard`] so callers and
/// tests can inspect composition/echo state while registering the plugin on a `WebBackend`.
#[derive(Debug, Clone, Default)]
pub struct TextInputWebSystem {
    sync_tracker: Arc<Mutex<InputSyncTracker>>,
    mounted_nodes: Arc<Mutex<HashSet<NodeId>>>,
    ime: Arc<ImeCompositionGuard>,
    #[cfg(target_arch = "wasm32")]
    backdrops: Arc<Mutex<spans::SpanBackdropStore>>,
}

impl TextInputWebSystem {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn ime_guard(&self) -> &ImeCompositionGuard {
        &self.ime
    }

    #[inline]
    pub fn lock_sync_tracker(&self) -> MutexGuard<'_, InputSyncTracker> {
        self.sync_tracker.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_mounted(&self) -> MutexGuard<'_, HashSet<NodeId>> {
        self.mounted_nodes.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    pub fn mounted_node_count(&self) -> usize {
        self.lock_mounted().len()
    }

    #[inline]
    pub fn has_mounted_node(&self, node: NodeId) -> bool {
        self.lock_mounted().contains(&node)
    }

    /// Whether this plugin needs root DOM listeners attached (`input`/`composition*`/`submit`),
    /// scoped strictly to its own mounted `TextInput` nodes or `TextInput` event subscribers.
    #[inline]
    pub fn wants_root_listeners(&self, state: &WebEventState) -> bool {
        self.mounted_node_count() > 0 || state.has_active_slot(TextInput::slot())
    }

    /// Whether an `input` event target `node` belongs to this `TextInput` plugin (and not to
    /// another `VALUE_CONTROL` plugin such as `<select>`).
    #[inline]
    pub fn handles_input_target(&self, state: &WebEventState, node: NodeId) -> bool {
        self.has_mounted_node(node)
            || state.listens_slot(TextInput::slot(), node, TextInputEvent::Change.event_id())
    }
}

fn sync_attr(ctx: &mut WebSystemCommitCtx<'_>, node: NodeId, name: &str, value: &str) {
    if value.is_empty() {
        ctx.remove_attr(node, name);
    } else {
        ctx.set_attr(node, name, value);
    }
}

fn sync_bool_attr(ctx: &mut WebSystemCommitCtx<'_>, node: NodeId, name: &str, present: bool) {
    if present {
        ctx.set_attr(node, name, "");
    } else {
        ctx.remove_attr(node, name);
    }
}

impl WebTableSystem for TextInputWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TextInput::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        40
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::SSR_TEXT
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::VALUE_CONTROL
            | WebTableCaps::SUBMIT_TARGET
    }

    #[inline]
    fn owns_children(&self) -> bool {
        true
    }

    #[inline]
    fn tracked_events_word(&self) -> Option<u8> {
        Some(TextInput::DESC.events_word)
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let ti = store.try_row::<TextInput>(node)?;
        Some(if effective_multiline(ti) { "textarea" } else { "input" })
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(ti) = store.try_row::<TextInput>(node) else {
            return;
        };
        let multiline = effective_multiline(ti);
        if !multiline {
            if is_password_input(ti) {
                write_attr("type", "password", out);
            } else {
                let html_type = ti.input_kind().keyword();
                if html_type != "text" {
                    write_attr("type", html_type, out);
                }
            }
            let v = ti.value();
            if !v.is_empty() {
                write_attr("value", v, out);
            }
        }
        let ph = ti.placeholder();
        if !ph.is_empty() {
            write_attr("placeholder", ph, out);
        }
        let pat = ti.pattern();
        if !pat.is_empty() && !multiline {
            write_attr("pattern", pat, out);
        }
        if let Some(ac) = ti.autofill() {
            write_attr("autocomplete", ac.whatwg_token(), out);
        }
        if ti.input_mode() != InputMode::Text {
            write_attr("inputmode", ti.input_mode().whatwg_token(), out);
        }
        if ti.required() {
            out.push_str(" required");
        }
        if ti.read_only() {
            out.push_str(" readonly");
        }
        if let Some(min) = ti.min_length() {
            let _ = write!(out, " minlength=\"{min}\"");
        }
        if let Some(ml) = ti.max_length() {
            let _ = write!(out, " maxlength=\"{ml}\"");
        }
        if spans::active_spans(store, ti).is_some() {
            write_attr("data-nv-spans", "1", out);
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if let Some(ti) = store.try_row::<TextInput>(node) {
            spans::write_spans_inline_css(store, node, ti, out);
        }
    }

    fn write_ssr_text(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        let Some(ti) = store.try_row::<TextInput>(node) else {
            return false;
        };
        if !effective_multiline(ti) {
            return false;
        }
        let v = ti.value();
        if !v.is_empty() {
            push_text_escaped(v, out);
        }
        true
    }

    #[inline]
    fn control_value<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store.try_row::<TextInput>(node).map(|ti| ti.value())
    }

    fn on_hydrated_control(
        &self,
        node: NodeId,
        resolved: &str,
        emit_upstream: bool,
        surface_id: SurfaceId,
        events: &mut EventBatchBuf,
    ) {
        self.lock_mounted().insert(node);
        self.lock_sync_tracker().on_backend_value_sync(node, resolved);
        if emit_upstream {
            events.push_text_change(surface_id, node, TimestampUs(0), resolved);
        }
    }

    fn matches_submit_replay(
        &self,
        store: &NodeStore,
        state: &WebEventState,
        node: NodeId,
    ) -> bool {
        store.has::<TextInput>(node)
            || state.listens_slot(TextInput::slot(), node, TextInputEvent::Submit.event_id())
    }

    fn push_submit_replay(
        &self,
        surface_id: SurfaceId,
        node: NodeId,
        ts: TimestampUs,
        value: &str,
        out: &mut EventBatchBuf,
    ) -> bool {
        out.push_submit(surface_id, node, ts, value);
        true
    }

    #[inline]
    fn is_composing(&self) -> bool {
        self.ime.is_composing()
    }

    fn on_focusout_cancel(
        &self,
        node: NodeId,
        surface_id: SurfaceId,
        ts: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        web_composition_cancel_on_blur(&self.ime, surface_id, node, ts, out)
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(ti) = store.try_row::<TextInput>(node) else {
            return;
        };
        self.lock_mounted().insert(node);
        let val = ti.value();
        let write_value = self
            .lock_sync_tracker()
            .on_backend_value_commit(node, val, ctx.is_hydration_deferred());
        #[cfg(target_arch = "wasm32")]
        if write_value
            && let Some(el) = ctx.live_element
        {
            write_dom_control_value(el, val);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = write_value;

        if !effective_multiline(ti) {
            if is_password_input(ti) {
                ctx.set_attr(node, "type", "password");
            } else if ti.input_kind() == InputKind::Text {
                ctx.remove_attr(node, "type");
            } else {
                ctx.set_attr(node, "type", ti.input_kind().keyword());
            }
            sync_attr(ctx, node, "pattern", ti.pattern());
        } else {
            ctx.remove_attr(node, "type");
            ctx.remove_attr(node, "pattern");
        }
        sync_attr(ctx, node, "placeholder", ti.placeholder());
        sync_attr(
            ctx,
            node,
            "autocomplete",
            ti.autofill().map_or("", |a| a.whatwg_token()),
        );
        let im = if ti.input_mode() != InputMode::Text {
            ti.input_mode().whatwg_token()
        } else {
            ""
        };
        sync_attr(ctx, node, "inputmode", im);
        sync_bool_attr(ctx, node, "required", ti.required());
        sync_bool_attr(ctx, node, "readonly", ti.read_only());
        let min_str = ti.min_length().map(|ml| ml.to_string());
        sync_attr(ctx, node, "minlength", min_str.as_deref().unwrap_or(""));
        let ml_str = ti.max_length().map(|ml| ml.to_string());
        sync_attr(ctx, node, "maxlength", ml_str.as_deref().unwrap_or(""));

        if spans::active_spans(store, ti).is_some() {
            ctx.set_attr(node, "data-nv-spans", "1");
            ctx.request_connected_sync(node);
        } else {
            ctx.remove_attr(node, "data-nv-spans");
            #[cfg(target_arch = "wasm32")]
            self.backdrops.lock().unwrap_or_else(|e| e.into_inner()).remove(node);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(ti) = store.try_row::<TextInput>(node) {
            self.backdrops
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sync_node(store, node, el, ti);
        } else {
            self.backdrops.lock().unwrap_or_else(|e| e.into_inner()).remove(node);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        use wasm_bindgen::JsCast;
        let Some(ti) = store.try_row::<TextInput>(node) else {
            return;
        };
        let val = ti.value();
        self.lock_sync_tracker().on_backend_value_sync(node, val);
        write_dom_control_value(el, val);
        if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
            if is_password_input(ti) {
                inp.set_type("password");
            } else if ti.input_kind() == InputKind::Text {
                let _ = el.remove_attribute("type");
            } else {
                inp.set_type(ti.input_kind().keyword());
            }
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.lock_mounted().remove(&node);
        self.lock_sync_tracker().remove(node);
        #[cfg(target_arch = "wasm32")]
        self.backdrops.lock().unwrap_or_else(|e| e.into_inner()).remove(node);
    }

    fn reset(&self) {
        self.lock_mounted().clear();
        self.lock_sync_tracker().clear();
        self.ime.on_composition_end();
        #[cfg(target_arch = "wasm32")]
        self.backdrops.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        use wasm_bindgen::JsCast;

        let slot = TextInput::slot();
        if !self.wants_root_listeners(ctx.state) {
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }
        let change_ev = TextInputEvent::Change.event_id();
        let submit_ev = TextInputEvent::Submit.event_id();
        let comp_start_ev = TextInputEvent::CompositionStart.event_id();
        let comp_update_ev = TextInputEvent::CompositionUpdate.event_id();
        let comp_end_ev = TextInputEvent::CompositionEnd.event_id();

        // 1. `input` listener
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let sync = Arc::clone(&self.sync_tracker);
            let mounted = Arc::clone(&self.mounted_nodes);
            let ime = Arc::clone(&self.ime);
            let backdrops = Arc::clone(&self.backdrops);
            ctx.on_root("input", false, move |ev| {
                if ime.should_suppress_input() {
                    return;
                }
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                let Some((id, target_el)) = sinks.find(&chain, |st, id| {
                    mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                        || st.listens_slot(slot, id, change_ev)
                }) else {
                    return;
                };
                backdrops.lock().unwrap_or_else(|e| e.into_inner()).sync_scroll(*id, target_el);
                let value = read_dom_control_value(target_el).unwrap_or_default();
                let changed = sync
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .on_input_event(*id, value, false);
                if let Some(changed) = changed {
                    sinks.emit(|q, sid, ts| q.push_text_change(sid, *id, ts, &changed));
                }
            });
        }

        // 1b. capture `scroll` listener to keep span backdrops scroll-aligned with `<input>`/`<textarea>`
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let mounted = Arc::clone(&self.mounted_nodes);
            let backdrops = Arc::clone(&self.backdrops);
            ctx.on_root("scroll", true, move |ev| {
                let guard = backdrops.lock().unwrap_or_else(|e| e.into_inner());
                if guard.is_empty() {
                    return;
                }
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                if let Some((id, target_el)) = sinks.find(&chain, |_st, id| {
                    mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                }) {
                    guard.sync_scroll(*id, target_el);
                }
            });
        }

        // 2. `compositionstart`
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let mounted = Arc::clone(&self.mounted_nodes);
            let ime = Arc::clone(&self.ime);
            ctx.on_root("compositionstart", false, move |ev| {
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                if let Some(&(id, _)) = sinks.find(&chain, |st, id| {
                    mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                        || st.listens_slot(slot, id, comp_start_ev)
                }) {
                    sinks.emit(|q, sid, ts| web_composition_start(&ime, sid, id, ts, q));
                }
            });
        }

        // 3. `compositionupdate`
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let mounted = Arc::clone(&self.mounted_nodes);
            let ime = Arc::clone(&self.ime);
            ctx.on_root("compositionupdate", false, move |ev| {
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                if let Some(&(id, _)) = sinks.find(&chain, |st, id| {
                    mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                        || st.listens_slot(slot, id, comp_update_ev)
                }) {
                    let data = ev
                        .dyn_ref::<web_sys::CompositionEvent>()
                        .and_then(web_sys::CompositionEvent::data)
                        .unwrap_or_default();
                    sinks.emit(|q, sid, ts| web_composition_update(&ime, sid, id, ts, &data, q));
                }
            });
        }

        // 4. `compositionend`
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let sync = Arc::clone(&self.sync_tracker);
            let mounted = Arc::clone(&self.mounted_nodes);
            let ime = Arc::clone(&self.ime);
            ctx.on_root("compositionend", false, move |ev| {
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                if let Some((id, target_el)) = sinks.find(&chain, |st, id| {
                    mounted.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
                        || st.listens_slot(slot, id, comp_end_ev)
                }) {
                    let committed = ev
                        .dyn_ref::<web_sys::CompositionEvent>()
                        .and_then(web_sys::CompositionEvent::data)
                        .unwrap_or_default();
                    let full = read_dom_control_value(target_el).unwrap_or_default();
                    sinks.emit(|q, sid, ts| {
                        let mut tracker = sync.lock().unwrap_or_else(|e| e.into_inner());
                        web_composition_end(
                            &ime,
                            &mut tracker,
                            sid,
                            *id,
                            ts,
                            &committed,
                            full,
                            q,
                        );
                    });
                }
            });
        }

        // 5. `submit`
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            ctx.on_root("submit", false, move |ev| {
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                let Some(&(id, _)) =
                    sinks.find(&chain, |st, id| st.listens_slot(slot, id, submit_ev))
                else {
                    return;
                };
                ev.prevent_default();
                let val = el
                    .query_selector("input,textarea,select")
                    .ok()
                    .flatten()
                    .and_then(|ctrl| read_dom_control_value(&ctrl))
                    .or_else(|| read_dom_control_value(&el))
                    .unwrap_or_default();
                sinks.emit(|q, sid, ts| q.push_submit(sid, id, ts, &val));
            });
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn handle_key_before_app(&self, ctx: &mut nativeview_backend_web::WebKeyBeforeAppCtx<'_>) -> bool {
        use wasm_bindgen::JsCast;
        let flags = ctx.down.flags();
        let command = flags.meta() || flags.ctrl() || flags.alt();
        let slot = TextInput::slot();
        let submit_ev = TextInputEvent::Submit.event_id();
        if ctx.down.key == "Enter"
            && !command
            && !ctx.down.is_composing
            && let Some(target_el) = ctx.target
            && target_el.dyn_ref::<web_sys::HtmlInputElement>().is_some()
            && let Some(&(submit_id, _)) = ctx
                .sinks
                .find(ctx.chain, |st, id| st.listens_slot(slot, id, submit_ev))
        {
            ctx.ev.prevent_default();
            let value = read_dom_control_value(target_el).unwrap_or_default();
            ctx.sinks
                .emit(|q, sid, ts| q.push_submit(sid, submit_id, ts, &value));
            return true;
        }
        false
    }
}
