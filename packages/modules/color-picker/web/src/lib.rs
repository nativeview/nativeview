//! Web DOM & SSR adapter for `nativeview-color-picker` (`WebTableSystem`).
//!
//! - For standalone `nv.color_picker` nodes (`!has_visual_children`), renders a native
//!   `<input class="nv nv-color-picker" type="color" value="#rrggbb">` with `disabled`, fallback
//!   `aria-label`, `data-nv-color-picker=""`, live DOM `.value`/`.disabled` IDL sync, controlled
//!   `input` (`ColorPickerEvent::Change`) + `change` (`ColorPickerEvent::Commit`) forwarding with
//!   microtask/change snapback on `wasm32`, and `@layer nv-base` styles strictly below user
//!   `TypedStyle` (`@layer nv-s`).
//! - For composite color pickers that own visual children, leaves the element tag and children
//!   untouched while syncing ARIA and `data-nv-color-picker*` attributes.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_color_picker_web::register(web.table_registry_mut());
//! ```

#![warn(missing_docs)]

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_color_picker::{
    ColorPicker, ColorPickerRef, format_hex_rgb, normalize_color_alpha, parse_hex_color,
};
#[cfg(target_arch = "wasm32")]
use nativeview_color_picker::{ColorPickerEvent, ColorPickerEventBufExt};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction, has_visual_children};

/// Static `@layer nv-base` class name for standalone `<input type="color">`.
pub const COLOR_PICKER_BASE_CLASS: &str = "nv-color-picker";
/// Static `@layer nv-base` CSS declarations for standalone color pickers (strictly below `@layer nv-s`).
pub const COLOR_PICKER_BASE_CSS: &str = "appearance:auto;display:inline-block;width:44px;height:32px;padding:2px;border:1px solid color-mix(in srgb,CanvasText 28%,transparent);border-radius:6px;background:Field;color:FieldText;margin:0;cursor:pointer;box-sizing:border-box;";
/// Static `@layer nv-base` class name applied when a standalone color picker is disabled.
pub const COLOR_PICKER_DISABLED_CLASS: &str = "nv-color-picker-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone color pickers.
pub const COLOR_PICKER_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";

const CP_VALUE_MASK: u32 =
    (1u32 << ColorPicker::VALUE.word()) | (1u32 << ColorPicker::SUPPORTS_ALPHA.word());
const CP_DISABLED_MASK: u32 = 1u32 << ColorPicker::DISABLED.word();
const CP_LABEL_MASK: u32 = 1u32 << ColorPicker::LABEL.word();

/// Tracked Rust-committed DOM color state for controlled `<input type="color">` snapback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CommittedColorState {
    hex: [u8; 7],
    alpha: u8,
    supports_alpha: bool,
    disabled: bool,
}

impl CommittedColorState {
    #[inline]
    fn from_row(row: &ColorPickerRef<'_>, effective_disabled: bool) -> Self {
        let supports_alpha = row.supports_alpha();
        let norm = normalize_color_alpha(row.value(), supports_alpha);
        let mut hex = [0u8; 7];
        let _ = format_hex_rgb(norm, &mut hex);
        Self {
            hex,
            alpha: norm.a(),
            supports_alpha,
            disabled: effective_disabled,
        }
    }

    #[inline]
    fn hex_str(&self) -> &str {
        // SAFETY: `format_hex_rgb` always writes 7 ASCII bytes (`#rrggbb`).
        unsafe { core::str::from_utf8_unchecked(&self.hex) }
    }
}

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreColorPickerAttrs {
    role: bool,
    disabled: bool,
    effective_disabled: bool,
    label: bool,
}

impl CoreColorPickerAttrs {
    #[inline]
    fn resolve(store: &NodeStore, node: NodeId, row_disabled: bool) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            disabled: core_disabled,
            effective_disabled: row_disabled || core_disabled,
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
        }
    }
}

/// Returns `true` when `sync_retagged_element` should sync `HtmlInputElement` IDL state for
/// `node` (only standalone `<input>` elements with no visual children).
#[inline]
pub fn should_sync_retagged_color_picker(store: &NodeStore, node: NodeId, tag: &str) -> bool {
    tag.eq_ignore_ascii_case("input") && !has_visual_children(store, node)
}

/// Parses a browser `<input type="color">` `.value` string (`#rrggbb`), preserving `current_alpha`
/// when `supports_alpha` is `true` and forcing alpha to `0xFF` when `false`.
#[inline]
pub fn parse_dom_color_change(
    raw: &str,
    current_alpha: u8,
    supports_alpha: bool,
) -> Option<Rgba> {
    let parsed = parse_hex_color(raw)?;
    Some(if supports_alpha {
        parsed.with_alpha(current_alpha)
    } else {
        parsed.with_alpha(0xFF)
    })
}

/// Determines whether a live `input` event on `<input type="color">` should schedule a
/// controlled microtask snapback.
///
/// An enabled `on_commit`-only picker (`!listens_change && listens_commit`) lets the native color
/// dialog track the live color until `change` (`Commit`) fires, avoiding jarring mid-drag snapback.
#[inline]
pub const fn should_snap_color_input(
    listens_change: bool,
    listens_commit: bool,
    effective_disabled: bool,
) -> bool {
    effective_disabled || listens_change || !listens_commit
}

#[cfg(target_arch = "wasm32")]
fn sync_color_picker_idl_props(el: &web_sys::Element, hex_str: &str, disabled: bool) {
    use wasm_bindgen::JsCast;
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        if inp.value() != hex_str {
            inp.set_value(hex_str);
        }
        if inp.disabled() != disabled {
            inp.set_disabled(disabled);
        }
    }
}

/// [`WebTableSystem`] plugin for [`ColorPicker`] (`nv.color_picker`).
#[derive(Debug, Default, Clone)]
pub struct ColorPickerWebSystem {
    committed_states: Arc<Mutex<HashMap<NodeId, CommittedColorState>>>,
}

impl ColorPickerWebSystem {
    /// Creates a new [`ColorPickerWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn microtask_owner_key(&self) -> usize {
        Arc::as_ptr(&self.committed_states) as usize
    }

    /// Number of currently mounted standalone `<input type="color">` nodes tracked for lazy
    /// `wasm32` root `input`/`change` listener attachment and controlled drift snapback.
    #[inline]
    pub fn active_input_count(&self) -> usize {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Returns the last Rust-committed `#rrggbb` string tracked for standalone `<input type="color">`
    /// `node`, if currently mounted.
    #[inline]
    pub fn committed_hex(&self, node: NodeId) -> Option<String> {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|s| s.hex_str().to_owned())
    }

    fn record_committed_state(&self, node: NodeId, state: CommittedColorState) -> bool {
        let mut map = self
            .committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(node, state).is_none()
    }
}

impl WebTableSystem for ColorPickerWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        ColorPicker::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        113
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::STYLE
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::ROOT_LISTENERS
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit() | Interaction::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        (!has_visual_children(store, node)).then_some("input")
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<ColorPicker>(node) else {
            return;
        };
        let core = CoreColorPickerAttrs::resolve(store, node, row.disabled());
        let is_input = tag.eq_ignore_ascii_case("input");
        let state = CommittedColorState::from_row(&row, core.effective_disabled);

        if is_input {
            write_attr("type", "color", out);
            write_attr("value", state.hex_str(), out);
            if !core.disabled && row.disabled() {
                out.push_str(" disabled");
            }
        } else if !core.role {
            write_attr("role", "group", out);
        }
        if !core.disabled && row.disabled() {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nv-color-picker", "", out);
        if state.supports_alpha {
            write_attr("data-nv-color-picker-alpha", "true", out);
        }
        if core.effective_disabled {
            write_attr("data-nv-color-picker-disabled", "true", out);
        }
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        if has_visual_children(store, node) {
            return;
        }
        let Some(row) = store.try_row::<ColorPicker>(node) else {
            return;
        };
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(96);
            decls.push_str("--nv-color-picker-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push_str(";accent-color:var(--nv-color-picker-tint);border-color:var(--nv-color-picker-tint);");
            out.push_hashed_base_class_rule("nv-cp-", decls);
        }
        out.push_base_class_rule(COLOR_PICKER_BASE_CLASS, COLOR_PICKER_BASE_CSS);
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(COLOR_PICKER_DISABLED_CLASS, COLOR_PICKER_DISABLED_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<ColorPicker>(node) else {
            return;
        };
        let disabled = row.disabled();
        let core = CoreColorPickerAttrs::resolve(store, node, disabled);
        let is_input = ctx.resolved_tag(store, node).eq_ignore_ascii_case("input");
        let state = CommittedColorState::from_row(&row, core.effective_disabled);

        let is_new_input = if is_input {
            self.record_committed_state(node, state)
        } else {
            self.committed_states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&node);
            false
        };
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || is_new_input;

        if sync_all || watched_only {
            ctx.set_attr(node, "data-nv-color-picker", "");
            if is_input {
                ctx.set_attr(node, "type", "color");
                ctx.sync_fallback_attr(node, "role", core.role, None);
            } else {
                ctx.remove_attr(node, "type");
                ctx.sync_fallback_attr(node, "role", core.role, Some("group"));
            }
        }

        if sync_all || watched_only || (dirty_words & CP_VALUE_MASK) != 0 {
            if is_input {
                ctx.set_attr(node, "value", state.hex_str());
            } else {
                ctx.remove_attr(node, "value");
            }
            if state.supports_alpha {
                ctx.set_attr(node, "data-nv-color-picker-alpha", "true");
            } else {
                ctx.remove_attr(node, "data-nv-color-picker-alpha");
            }
        }

        if sync_all || watched_only || (dirty_words & CP_DISABLED_MASK) != 0 {
            if is_input {
                ctx.sync_fallback_attr(node, "disabled", core.disabled, disabled.then_some(""));
            } else {
                ctx.remove_attr(node, "disabled");
            }
            ctx.sync_fallback_attr(
                node,
                "aria-disabled",
                core.disabled,
                disabled.then_some("true"),
            );
            if core.effective_disabled {
                ctx.set_attr(node, "data-nv-color-picker-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-color-picker-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & CP_LABEL_MASK) != 0 {
            let label = row.label();
            ctx.sync_fallback_attr(
                node,
                "aria-label",
                core.label,
                (!label.is_empty()).then_some(label),
            );
        }

        #[cfg(target_arch = "wasm32")]
        if is_input
            && (sync_all
                || watched_only
                || (dirty_words & (CP_VALUE_MASK | CP_DISABLED_MASK)) != 0)
            && let Some(el) = ctx.live_element
        {
            sync_color_picker_idl_props(el, state.hex_str(), core.effective_disabled);
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node);
    }

    fn reset(&self) {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        #[cfg(target_arch = "wasm32")]
        nativeview_backend_web::microtask::cancel_owner_microtasks(self.microtask_owner_key());
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let has_active = !self
            .committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        if !has_active {
            nativeview_backend_web::microtask::cancel_owner_microtasks(self.microtask_owner_key());
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }

        let snap_now = |committed: &Arc<Mutex<HashMap<NodeId, CommittedColorState>>>,
                        target_id: NodeId,
                        inp: &web_sys::HtmlInputElement| {
            if let Some(expected) = committed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&target_id)
                .copied()
            {
                let hex = expected.hex_str();
                if inp.value() != hex {
                    inp.set_value(hex);
                }
            }
        };

        let attach = |ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>,
                      dom_event: &'static str,
                      kind: ColorPickerEvent,
                      defer_snap: bool| {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let committed = Arc::clone(&self.committed_states);
            let owner_key = self.microtask_owner_key();
            ctx.on_root(dom_event, false, move |ev| {
                use wasm_bindgen::JsCast;
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                if !el.has_attribute("data-nv-color-picker") {
                    return;
                }
                let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() else {
                    return;
                };
                if !inp.type_().eq_ignore_ascii_case("color") {
                    return;
                }
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                let Some(&(target_id, _)) = chain.first() else {
                    return;
                };
                let Some(state) = committed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&target_id)
                    .copied()
                else {
                    return;
                };
                if inp.disabled() || state.disabled {
                    snap_now(&committed, target_id, inp);
                    return;
                }
                let listener = sinks
                    .find(&chain, |st, n| st.listens::<ColorPicker>(n, kind))
                    .map(|&(id, _)| id);
                let parsed =
                    parse_dom_color_change(&inp.value(), state.alpha, state.supports_alpha);
                if let (Some(id), Some(color)) = (listener, parsed) {
                    sinks.emit(|q, sid, ts| match kind {
                        ColorPickerEvent::Change => {
                            q.push_color_picker_change(sid, id, ts, color);
                        }
                        ColorPickerEvent::Commit => {
                            q.push_color_picker_commit(sid, id, ts, color);
                        }
                    });
                }
                if defer_snap {
                    let listens_commit = sinks
                        .find(&chain, |st, n| st.listens::<ColorPicker>(n, ColorPickerEvent::Commit))
                        .is_some();
                    if should_snap_color_input(listener.is_some(), listens_commit, state.disabled) {
                        let committed = Arc::clone(&committed);
                        let inp = inp.clone();
                        nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
                            if inp.is_connected() {
                                snap_now(&committed, target_id, &inp);
                            }
                        });
                    }
                } else {
                    snap_now(&committed, target_id, inp);
                }
            });
        };

        attach(ctx, "input", ColorPickerEvent::Change, true);
        attach(ctx, "change", ColorPickerEvent::Commit, false);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if !should_sync_retagged_color_picker(store, node, &el.tag_name()) {
            self.committed_states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&node);
            return;
        }
        if let Some(row) = store.try_row::<ColorPicker>(node) {
            let disabled =
                CoreColorPickerAttrs::resolve(store, node, row.disabled()).effective_disabled;
            let state = CommittedColorState::from_row(&row, disabled);
            self.record_committed_state(node, state);
            sync_color_picker_idl_props(el, state.hex_str(), disabled);
        }
    }
}

/// Registers [`ColorPickerWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(ColorPickerWebSystem::new());
}

#[cfg(test)]
mod tests;
