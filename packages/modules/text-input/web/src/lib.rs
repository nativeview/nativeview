//! Web DOM & SSR [`WebTableSystem`] leaf adapter for `nv.text_input` ([`TextInputWebSystem`]).
//!
//! Registering [`TextInputWebSystem::new`] onto a [`WebTableRegistry`](nativeview_backend_web::WebTableRegistry)
//! or [`WebBackend`](nativeview_backend_web::WebBackend) provides `<input>` / `<textarea>` tag resolution,
//! SSR attributes & `<textarea>` value text, live `wasm32` DOM sync with echo suppression, lazy
//! `input`/`composition*`/`submit`/`Enter` listeners, and 3-way SSR hydration reconciliation.
//!
//! - **Tag & SSR emission**: resolves `<input>` / `<textarea>` tags, emits HTML attributes (`type`,
//!   `placeholder`, `value`, `inputmode`, `autocomplete`, `readonly`, `disabled`), and writes escaped
//!   `<textarea>` content during SSR.
//! - **Live DOM & hydration**: synchronizes controlled values without echoing them back to Rust
//!   ([`sync::InputSyncTracker`]), holds back CJK/IME composition updates until the composition ends
//!   ([`sync::ImeCompositionGuard`]), and reconciles SSR markup with the live DOM on hydration.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! web.register_table_system(nativeview_text_input_web::TextInputWebSystem::new());
//! ```

#[cfg(target_arch = "wasm32")]
mod events;
pub mod spans;
pub mod sync;

use core::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_abi::hash::HashSet;
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{
    ResolvedNodeStyle, WebEventState, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
use nativeview_store::{NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::paint_watched_slots;
use nativeview_text_input::{
    effective_multiline, is_password_input, InputKind, InputMode, TextInput, TextInputEvent,
    TextInputEventBufExt, TextSelection,
};

pub use spans::{
    active_spans, has_monospace_span, needs_shared_monospace_metrics, render_spans_backdrop_html,
    resolve_inherited_text_color, resolve_spans_style, write_backdrop_node_css,
    write_spans_inline_css, SPANS_MONOSPACE_STACK, SPANS_STYLESHEET_RULES, SPANS_STYLE_RULE_KEY,
};
pub use sync::{
    web_composition_cancel_on_blur, web_composition_end, web_composition_start,
    web_composition_update, CompositionEndReplay, ImeCompositionGuard, InputSyncTracker,
    IME_PROCESS_KEY_CODE,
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

#[cfg(target_arch = "wasm32")]
impl TextInputWebSystem {
    /// Writes `apply` into the live control's selection. A freshly retagged element
    /// (`<input>` <-> `<textarea>`) lost the previous one's selection, so without a request it
    /// restores the last observed (or controlled) selection. Otherwise, when `.value` was just
    /// rewritten, echo suppression re-baselines on the browser's actual post-write selection (else
    /// a later user click back to the previous offset is swallowed as an echo).
    fn sync_dom_selection(
        &self,
        node: NodeId,
        el: &web_sys::Element,
        val: &str,
        apply: Option<TextSelection>,
        retagged: bool,
        value_written: bool,
    ) {
        let restore = || retagged.then(|| self.lock_sync_tracker().last_selection(node)).flatten();
        if let Some(sel) = apply.or_else(restore).map(|s| s.clamp(val)) {
            events::write_dom_control_selection(el, val, sel);
            self.lock_sync_tracker().record_selection(node, sel);
        } else if value_written
            && let Some(actual) = events::read_dom_control_selection(el, val)
        {
            self.lock_sync_tracker().record_selection(node, actual);
        }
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
            | WebTableCaps::STYLE
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::SSR_TEXT
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::VALUE_CONTROL
            | WebTableCaps::SUBMIT_TARGET
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        paint_watched_slots()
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

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        if let Some(ti) = store.try_row::<TextInput>(node) {
            if ti.placeholder_color().is_some() {
                out.push_at_rule(
                    "nv-ti-ph",
                    "input[style*=\"--nv-placeholder-color\"]::placeholder,textarea[style*=\"--nv-placeholder-color\"]::placeholder{color:var(--nv-placeholder-color);opacity:1}",
                );
            }
            spans::resolve_spans_style(store, ti, out);
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if let Some(ti) = store.try_row::<TextInput>(node) {
            if let Some(c) = ti.placeholder_color() {
                let _ = write!(
                    out,
                    "--nv-placeholder-color:rgba({},{},{},{:.4});",
                    c.r(),
                    c.g(),
                    c.b(),
                    f32::from(c.a()) / 255.0
                );
            }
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
        #[cfg(target_arch = "wasm32")] el: &web_sys::Element,
        surface_id: SurfaceId,
        ts: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        if !web_composition_cancel_on_blur(&self.ime, surface_id, node, ts, out) {
            return false;
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.backdrops
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_composing(node, Some(el), false);
            // Some browsers commit the preedit into `.value` on blur: then the user's text wins.
            let live = read_dom_control_value(el).unwrap_or_default();
            let mut tracker = self.lock_sync_tracker();
            let committed = tracker.value_differs(node, &live);
            let replay_val = tracker.settle_pending_value(node, &live, committed);
            let replay_sel = tracker.settle_pending_selection(node, committed);
            drop(tracker);
            let effective = replay_val.as_deref().unwrap_or(&live);
            let value_written = replay_val
                .as_deref()
                .is_some_and(|v| write_dom_control_value(el, v));
            if let Some(sel) = replay_sel {
                events::write_dom_control_selection(el, effective, sel);
            } else if value_written
                && let Some(actual) = events::read_dom_control_selection(el, effective)
            {
                self.lock_sync_tracker().record_selection(node, actual);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut tracker = self.lock_sync_tracker();
            tracker.settle_pending_value(node, "", false);
            tracker.settle_pending_selection(node, false);
        }
        true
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
        // Attributes first: changing `type` re-sanitizes `.value` and can reset the DOM
        // selection, so value and selection are written onto the final control type.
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
            self.backdrops
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove_with_element(node, ctx.live_element);
        }

        let val = ti.value();
        let value_gen = ti.value_gen();
        let deferred = ctx.is_hydration_deferred();
        let composing = self.ime.is_composing_node(node);
        let retagged = ctx.is_retagged();
        #[cfg(target_arch = "wasm32")]
        let live_shown = ctx.live_element.and_then(read_dom_control_value);
        #[cfg(not(target_arch = "wasm32"))]
        let live_shown: Option<String> = None;
        let write_value = self.lock_sync_tracker().on_backend_value_commit(
            node,
            val,
            value_gen,
            live_shown.as_deref(),
            deferred,
            composing,
            retagged,
        );
        #[cfg(target_arch = "wasm32")]
        let value_written =
            write_value && ctx.live_element.is_some_and(|el| write_dom_control_value(el, val));
        #[cfg(not(target_arch = "wasm32"))]
        let _ = write_value;

        let clamped_sel = TextSelection::new(ti.selection_start(), ti.selection_end()).clamp(val);
        let write_sel = self.lock_sync_tracker().on_backend_selection_commit(
            node,
            clamped_sel,
            ti.selection_gen(),
            deferred,
            composing,
        );
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = ctx.live_element {
            let apply = write_sel.then_some(clamped_sel);
            self.sync_dom_selection(node, el, val, apply, retagged, value_written);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = write_sel;
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(ti) = store.try_row::<TextInput>(node) {
            self.backdrops
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sync_node(store, node, el, ti, self.ime.is_composing_node(node));
        } else {
            self.backdrops
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove_with_element(node, Some(el));
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, _tag: &str, el: &web_sys::Element) {
        use wasm_bindgen::JsCast;
        let Some(ti) = store.try_row::<TextInput>(node) else {
            self.backdrops
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove_with_element(node, Some(el));
            return;
        };
        if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
            if is_password_input(ti) {
                inp.set_type("password");
            } else if ti.input_kind() == InputKind::Text {
                let _ = el.remove_attribute("type");
            } else {
                inp.set_type(ti.input_kind().keyword());
            }
        }
        let val = ti.value();
        self.lock_sync_tracker().on_backend_value_sync(node, val);
        let value_written = write_dom_control_value(el, val);
        self.sync_dom_selection(node, el, val, None, true, value_written);
        self.backdrops
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sync_node(store, node, el, ti, self.ime.is_composing_node(node));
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
        self.ime.clear();
        #[cfg(target_arch = "wasm32")]
        self.backdrops.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        if !self.wants_root_listeners(ctx.state) {
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }
        events::attach_root_listeners(
            ctx,
            &self.sync_tracker,
            &self.mounted_nodes,
            &self.ime,
            &self.backdrops,
        );
    }

    #[cfg(target_arch = "wasm32")]
    fn handle_key_before_app(&self, ctx: &mut nativeview_backend_web::WebKeyBeforeAppCtx<'_>) -> bool {
        events::handle_key_before_app(ctx)
    }
}
