//! Web DOM & SSR [`WebTableSystem`] leaf adapter for `nv.text_input` ([`TextInputWebSystem`]).
//!
//! Registering [`TextInputWebSystem::new`] onto a [`WebTableRegistry`](nativeview_backend_web::WebTableRegistry)
//! or [`WebBackend`](nativeview_backend_web::WebBackend) provides `<input>` / `<textarea>` tag resolution,
//! SSR attributes & `<textarea>` value text, live `wasm32` DOM sync with echo suppression, lazy
//! `input`/`composition*`/`submit`/`Enter` listeners, and 3-way SSR hydration reconciliation.
//!
//! - **Formatted text** ([`rich`]): a field that may carry spans is an element edited in place, with
//!   its real bold, italic, and monospace letters.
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

mod attrs;
#[cfg(target_arch = "wasm32")]
mod events;
pub(crate) mod rect;
mod region;
pub mod rich;
pub mod sync;

use core::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_abi::hash::HashSet;
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{
    ResolvedNodeStyle, WebEventState, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_store::{NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::paint_watched_slots;
use nativeview_text_input::{
    effective_multiline, is_password_input, is_rich, region_of, InputMode, TextInput,
    TextInputEvent, TextInputEventBufExt, TextRectQuery, TextSelection,
};
#[cfg(target_arch = "wasm32")]
use nativeview_text_input::InputKind;

pub use region::TextRegionWebSystem;
pub use rich::{RICH_STYLE_KEY, RICH_STYLE_RULES, write_rich_html};
pub use sync::{
    web_composition_cancel_on_blur, web_composition_end, web_composition_start,
    web_composition_update, CompositionEndReplay, ImeCompositionGuard, InputSyncTracker,
    IME_PROCESS_KEY_CODE,
};
#[cfg(target_arch = "wasm32")]
pub use sync::{read_dom_control_value, write_dom_control_value};

#[cfg(target_arch = "wasm32")]
thread_local! {
    static LIVE_SURFACES: std::cell::RefCell<
        nativeview_abi::hash::HashMap<
            u64,
            (web_sys::Element, nativeview_backend_web::WebRootEventSinks),
        >,
    > = std::cell::RefCell::new(nativeview_abi::hash::HashMap::default());
}

#[cfg(target_arch = "wasm32")]
fn next_system_id() -> u64 {
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// [`WebTableSystem`] plugin for [`TextInput`] (`nv.text_input`).
///
/// Cloning shares the underlying [`InputSyncTracker`] and [`ImeCompositionGuard`] so callers and
/// tests can inspect composition/echo state while registering the plugin on a `WebBackend`.
#[derive(Debug, Clone)]
#[cfg_attr(not(target_arch = "wasm32"), derive(Default))]
pub struct TextInputWebSystem {
    #[cfg(target_arch = "wasm32")]
    instance_id: u64,
    sync_tracker: Arc<Mutex<InputSyncTracker>>,
    mounted_nodes: Arc<Mutex<HashSet<NodeId>>>,
    ime: Arc<ImeCompositionGuard>,
    #[cfg(target_arch = "wasm32")]
    rich_fields: Arc<Mutex<rich::dom::RichFields>>,
}

#[cfg(target_arch = "wasm32")]
impl Default for TextInputWebSystem {
    fn default() -> Self {
        Self {
            #[cfg(target_arch = "wasm32")]
            instance_id: next_system_id(),
            sync_tracker: Arc::default(),
            mounted_nodes: Arc::default(),
            ime: Arc::default(),
            #[cfg(target_arch = "wasm32")]
            rich_fields: Arc::default(),
        }
    }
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
            rich::events::select(&self.rich_fields, node, el, val, sel);
            self.lock_sync_tracker().record_selection(node, sel);
        } else if value_written
            && let Some(actual) = rich::events::live_selection(&self.rich_fields, node, el, val)
        {
            self.lock_sync_tracker().record_selection(node, actual);
        }
    }
}

impl WebTableSystem for TextInputWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TextInput::slot()
    }

    fn register_companions(&self, registry: &mut WebTableRegistry) {
        registry.register(TextRegionWebSystem::new(self.clone()));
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
            | WebTableCaps::FRAME_HOOKS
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
        Some(if is_rich(ti) {
            "div"
        } else if effective_multiline(ti) {
            "textarea"
        } else {
            "input"
        })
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
        if is_rich(ti) {
            let in_region = region_of(store, node).is_some();
            for (name, value) in rich::rich_attrs(ti, in_region) {
                if let Some(value) = value {
                    write_attr(name, value, out);
                }
            }
            if ti.value().is_empty() {
                write_attr("data-nv-empty", "1", out);
            }
            return;
        }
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
            // The UA gives native controls their own alignment. Restore inheritance
            // below authored typography, including responsive rules and state styles.
            if !is_rich(ti) {
                out.push_base_class_rule("nv-ti", "text-align:inherit;");
            }
            rich::resolve_rich_style(ti, out);
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if let Some(ti) = store.try_row::<TextInput>(node)
            && let Some(c) = ti.placeholder_color()
        {
            let _ = write!(
                out,
                "--nv-placeholder-color:rgba({},{},{},{:.4});",
                c.r(),
                c.g(),
                c.b(),
                f32::from(c.a()) / 255.0
            );
        }
    }

    fn write_ssr_text(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        let Some(ti) = store.try_row::<TextInput>(node) else {
            return false;
        };
        if is_rich(ti) {
            write_rich_html(ti.value(), &rich::spans_of(store, ti), out);
            return true;
        }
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
        // A region loses the focus, and one of its fields the composition.
        #[cfg(target_arch = "wasm32")]
        let field = rich::events::lock(&self.rich_fields).composing_in(node, &self.ime);
        #[cfg(target_arch = "wasm32")]
        let (node, el) = field.as_ref().map_or((node, el), |(node, el)| (*node, el));
        if !web_composition_cancel_on_blur(&self.ime, surface_id, node, ts, out) {
            return false;
        }
        #[cfg(target_arch = "wasm32")]
        {
            // Some browsers commit the preedit into `.value` on blur: then the user's text wins.
            let live = rich::events::live_value(&self.rich_fields, node, el);
            if let Some(field) = rich::events::lock(&self.rich_fields).get_mut(node) {
                field.adopt(&live);
            }
            let mut tracker = self.lock_sync_tracker();
            let committed = tracker.value_differs(node, &live);
            let replay_val = tracker.settle_pending_value(node, &live, committed);
            let replay_sel = tracker.settle_pending_selection(node, committed);
            drop(tracker);
            let effective = replay_val.as_deref().unwrap_or(&live);
            let value_written = replay_val
                .as_deref()
                .is_some_and(|v| events::write_value(&self.rich_fields, node, el, v));
            if let Some(sel) = replay_sel {
                rich::events::select(&self.rich_fields, node, el, effective, sel);
            } else if value_written
                && let Some(actual) = rich::events::live_selection(&self.rich_fields, node, el, effective)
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
        let rich = is_rich(ti);
        let in_region = rich && region_of(store, node).is_some();
        if rich {
            for (name, value) in rich::rich_attrs(ti, in_region) {
                attrs::sync_attr(ctx, node, name, value.unwrap_or(""));
            }
            let disabled = attrs::is_disabled(store, node);
            // In a region, the region takes the input.
            match (disabled, in_region) {
                (true, _) => ctx.set_attr(node, "contenteditable", "false"),
                (false, false) => ctx.set_attr(node, "contenteditable", "true"),
                (false, true) => ctx.remove_attr(node, "contenteditable"),
            }
        } else if ctx.is_retagged() {
            for (name, _) in rich::rich_attrs(ti, in_region) {
                ctx.remove_attr(node, name);
            }
            ctx.remove_attr(node, "contenteditable");
        }
        // Attributes first: changing `type` re-sanitizes `.value` and can reset the DOM
        // selection, so value and selection are written onto the final control type.
        attrs::sync_control_attrs(ctx, node, ti, rich);

        let val = ti.value();
        let value_gen = ti.value_gen();
        let deferred = ctx.is_hydration_deferred();
        let composing = self.ime.is_composing_node(node) && rich::owns_text(self, node);
        let retagged = ctx.is_retagged();
        #[cfg(target_arch = "wasm32")]
        let fresh = rich && ctx.live_element.is_some_and(|el| self.mount_rich(store, node, ti, el));
        #[cfg(target_arch = "wasm32")]
        let live_shown = match rich::events::lock(&self.rich_fields).get(node) {
            Some(field) if !fresh => Some(field.shown().to_owned()),
            _ => ctx.live_element.and_then(read_dom_control_value),
        };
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
        let value_written = if rich {
            self.show_rich(store, node, ti, write_value || fresh, composing)
        } else {
            write_value && ctx.live_element.is_some_and(|el| write_dom_control_value(el, val))
        };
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
        {
            let query = TextRectQuery::from_table_bounds(ti.rect_query_start(), ti.rect_query_end());
            let mut tracker = self.lock_sync_tracker();
            #[cfg(target_arch = "wasm32")]
            if write_value || write_sel || value_written { tracker.bump_content_rev(); }
            #[cfg(not(target_arch = "wasm32"))]
            if write_value || write_sel { tracker.bump_content_rev(); }
            if !ti.listeners().contains(TextInputEvent::SelectionRect) { tracker.on_selection_rect_unsubscribed(node); }
            tracker.set_blur_on_submit(node, ti.blur_on_submit() && !effective_multiline(ti));
            let _ = tracker.update_field_metrics(node, |dst| attrs::update_plain_metrics(store, node, ti, dst));
            let _ = tracker.on_backend_rect_query_commit_with_bounds(node, query, ti.rect_query_gen());
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = ctx.live_element {
            let apply = write_sel.then_some(clamped_sel);
            self.sync_dom_selection(node, el, val, apply, retagged, value_written);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = write_sel;
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, _tag: &str, el: &web_sys::Element) {
        use wasm_bindgen::JsCast;
        let Some(ti) = store.try_row::<TextInput>(node) else {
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
        let value_written = if is_rich(ti) {
            self.mount_rich(store, node, ti, el);
            self.show_rich(store, node, ti, true, false)
        } else {
            rich::events::lock(&self.rich_fields).remove(node);
            write_dom_control_value(el, val)
        };
        self.sync_dom_selection(node, el, val, None, true, value_written);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.lock_mounted().remove(&node);
        self.lock_sync_tracker().remove(node);
        #[cfg(target_arch = "wasm32")]
        {
            rich::events::lock(&self.rich_fields).remove(node);
            events::clear_focused_rect_cache_for(node);
        }
    }

    fn reset(&self) {
        self.lock_mounted().clear();
        self.lock_sync_tracker().clear();
        self.ime.clear();
        #[cfg(target_arch = "wasm32")]
        {
            rich::events::lock(&self.rich_fields).clear();
            let removed = LIVE_SURFACES.with(|m| m.borrow_mut().remove(&self.instance_id));
            events::clear_focused_rect_caches(removed.as_ref().map(|(r, _)| r));
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn after_live_commit(
        &self,
        store: &NodeStore,
        live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    ) {
        let surface = LIVE_SURFACES.with(|m| m.borrow().get(&self.instance_id).cloned());
        let Some((root, sinks)) = surface else {
            return;
        };
        events::flush_after_live_commit(
            &self.sync_tracker,
            &self.ime,
            &self.rich_fields,
            &root,
            &sinks,
            store,
            live,
        );
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        if !self.wants_root_listeners(ctx.state) {
            ctx.detach();
            LIVE_SURFACES.with(|m| { m.borrow_mut().remove(&self.instance_id); });
            events::clear_focused_rect_caches(Some(ctx.root));
            return;
        }
        LIVE_SURFACES.with(|m| {
            m.borrow_mut()
                .insert(self.instance_id, (ctx.root.clone(), ctx.sinks.clone()));
        });
        if ctx.is_attached() {
            return;
        }
        events::attach_root_listeners(
            ctx,
            &self.sync_tracker,
            &self.mounted_nodes,
            &self.ime,
            &self.rich_fields,
        );
    }

    #[cfg(target_arch = "wasm32")]
    fn handle_key_after_app(
        &self,
        ctx: &mut nativeview_backend_web::WebKeyBeforeAppCtx<'_>,
    ) -> bool {
        events::handle_key_after_app(ctx, &self.rich_fields, &self.sync_tracker)
    }
}
