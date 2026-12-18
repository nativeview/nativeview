//! Web DOM & SSR adapter for `nativeview-date-picker` (`WebTableSystem`).
//!
//! - For standalone `nv.date_picker` nodes (`!has_visual_children`), renders a native
//!   `<input type="date">` with ISO-8601 `value`, `min`, and `max` attributes (omitted when `0`),
//!   `disabled`, fallback `aria-label`, `data-nv-date-picker=""`, live DOM `.value`/`.disabled`
//!   IDL sync plus controlled `change` forwarding (`DatePickerEvent::Change`) with immediate
//!   snapback on `wasm32`, and `@layer nv-base` styles (`.nv-date-picker`, `.nv-date-picker-dis`,
//!   and hashed `--nv-date-picker-tint` / `accent-color` rules) strictly below user `TypedStyle`
//!   (`@layer nv-s`).
//! - For composite date pickers that own visual children, leaves the element tag and children
//!   untouched while syncing ARIA and `data-nv-date-picker*` attributes.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_date_picker_web::register(web.table_registry_mut());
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
use nativeview_date_picker::{
    DATE_NONE, DatePicker, DatePickerRef, clamp_date, format_iso_date, normalize_date_bounds,
    parse_iso_date,
};
#[cfg(target_arch = "wasm32")]
use nativeview_date_picker::{DatePickerEvent, DatePickerEventBufExt};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction, has_visual_children};

/// Static `@layer nv-base` class name for standalone `<input type="date">`.
pub const DATE_PICKER_BASE_CLASS: &str = "nv-date-picker";
/// Static `@layer nv-base` CSS declarations for standalone date pickers (strictly below `@layer nv-s`).
pub const DATE_PICKER_BASE_CSS: &str = "appearance:auto;display:inline-block;min-width:100px;width:160px;height:36px;padding:0 10px;border:1px solid color-mix(in srgb,CanvasText 30%,transparent);border-radius:6px;background:Field;color:FieldText;margin:0;font-family:inherit;font-size:14px;line-height:normal;cursor:pointer;box-sizing:border-box;";
/// Static `@layer nv-base` class name applied when a standalone date picker is disabled.
pub const DATE_PICKER_DISABLED_CLASS: &str = "nv-date-picker-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone date pickers.
pub const DATE_PICKER_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";

const DP_DATE_MASK: u32 = (1u32 << DatePicker::VALUE.word())
    | (1u32 << DatePicker::MIN.word())
    | (1u32 << DatePicker::MAX.word());
const DP_DISABLED_MASK: u32 = 1u32 << DatePicker::DISABLED.word();
const DP_LABEL_MASK: u32 = 1u32 << DatePicker::LABEL.word();

/// Tracked Rust-committed DOM value and bounds for controlled `<input type="date">` snapback.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CommittedDateState {
    value_str: String,
    min: i32,
    max: i32,
}

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreDatePickerAttrs {
    role: bool,
    disabled: bool,
    effective_disabled: bool,
    label: bool,
}

impl CoreDatePickerAttrs {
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
pub fn should_sync_retagged_date_picker(store: &NodeStore, node: NodeId, tag: &str) -> bool {
    tag.eq_ignore_ascii_case("input") && !has_visual_children(store, node)
}

/// Parses a browser `<input type="date">` `.value` string against normalized `[min, max]` bounds:
/// - `""` -> `Some(DATE_NONE)` (cleared),
/// - valid `"YYYY-MM-DD"` -> `Some(clamp_date(packed, min, max))`,
/// - invalid string -> `None`.
#[inline]
pub fn parse_dom_date_change(raw: &str, min: i32, max: i32) -> Option<i32> {
    if raw.is_empty() {
        Some(DATE_NONE)
    } else {
        parse_iso_date(raw).map(|packed| clamp_date(packed, min, max))
    }
}

#[inline]
fn resolve_dates(row: &DatePickerRef<'_>) -> (i32, i32, i32) {
    let (lo, hi) = normalize_date_bounds(row.min(), row.max());
    let val = clamp_date(row.value(), lo, hi);
    (lo, hi, val)
}

#[cfg(target_arch = "wasm32")]
fn sync_date_picker_idl_props(el: &web_sys::Element, val_str: &str, disabled: bool) {
    use wasm_bindgen::JsCast;
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        if inp.value() != val_str {
            inp.set_value(val_str);
        }
        if inp.disabled() != disabled {
            inp.set_disabled(disabled);
        }
    }
}

/// [`WebTableSystem`] plugin for [`DatePicker`] (`nv.date_picker`).
#[derive(Debug, Default, Clone)]
pub struct DatePickerWebSystem {
    committed_states: Arc<Mutex<HashMap<NodeId, CommittedDateState>>>,
}

impl DatePickerWebSystem {
    /// Creates a new [`DatePickerWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted standalone `<input type="date">` nodes tracked for lazy
    /// `wasm32` root `change` listener attachment and controlled drift snapback.
    #[inline]
    pub fn active_input_count(&self) -> usize {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Returns the last Rust-committed ISO value string (`""` or `"YYYY-MM-DD"`) tracked for
    /// standalone `<input type="date">` `node`, if currently mounted.
    #[inline]
    pub fn committed_value(&self, node: NodeId) -> Option<String> {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|s| s.value_str.clone())
    }

    fn record_committed_state(&self, node: NodeId, val_str: &str, min: i32, max: i32) -> bool {
        let mut map = self
            .committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match map.get_mut(&node) {
            Some(existing) => {
                if existing.value_str != val_str {
                    existing.value_str.clear();
                    existing.value_str.push_str(val_str);
                }
                existing.min = min;
                existing.max = max;
                false
            }
            None => {
                map.insert(
                    node,
                    CommittedDateState {
                        value_str: val_str.to_owned(),
                        min,
                        max,
                    },
                );
                true
            }
        }
    }
}

impl WebTableSystem for DatePickerWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        DatePicker::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        111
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
        let Some(row) = store.try_row::<DatePicker>(node) else {
            return;
        };
        let core = CoreDatePickerAttrs::resolve(store, node, row.disabled());
        let is_input = tag.eq_ignore_ascii_case("input");
        let (lo, hi, val) = resolve_dates(&row);
        let mut iso = [0u8; 10];

        if is_input {
            write_attr("type", "date", out);
            if let Some(s) = format_iso_date(val, &mut iso) {
                write_attr("value", s, out);
            }
            if let Some(s) = format_iso_date(lo, &mut iso) {
                write_attr("min", s, out);
            }
            if let Some(s) = format_iso_date(hi, &mut iso) {
                write_attr("max", s, out);
            }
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
        write_attr("data-nv-date-picker", "", out);
        if core.effective_disabled {
            write_attr("data-nv-date-picker-disabled", "true", out);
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
        let Some(row) = store.try_row::<DatePicker>(node) else {
            return;
        };
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(64);
            decls.push_str("--nv-date-picker-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push_str(";accent-color:var(--nv-date-picker-tint);");
            out.push_hashed_base_class_rule("nv-dp-", decls);
        }
        out.push_base_class_rule(DATE_PICKER_BASE_CLASS, DATE_PICKER_BASE_CSS);
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(DATE_PICKER_DISABLED_CLASS, DATE_PICKER_DISABLED_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<DatePicker>(node) else {
            return;
        };
        let disabled = row.disabled();
        let core = CoreDatePickerAttrs::resolve(store, node, disabled);
        let is_input = ctx.resolved_tag(store, node).eq_ignore_ascii_case("input");
        let (lo, hi, val) = resolve_dates(&row);

        let mut val_buf = [0u8; 10];
        let val_str = format_iso_date(val, &mut val_buf).unwrap_or("");
        let is_new_input = if is_input {
            self.record_committed_state(node, val_str, lo, hi)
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
            ctx.set_attr(node, "data-nv-date-picker", "");
            if is_input {
                ctx.set_attr(node, "type", "date");
                ctx.sync_fallback_attr(node, "role", core.role, None);
            } else {
                ctx.remove_attr(node, "type");
                ctx.sync_fallback_attr(node, "role", core.role, Some("group"));
            }
        }

        let mut iso = [0u8; 10];
        if sync_all || watched_only || (dirty_words & DP_DATE_MASK) != 0 {
            if is_input {
                if !val_str.is_empty() {
                    ctx.set_attr(node, "value", val_str);
                } else {
                    ctx.remove_attr(node, "value");
                }
                if let Some(s) = format_iso_date(lo, &mut iso) {
                    ctx.set_attr(node, "min", s);
                } else {
                    ctx.remove_attr(node, "min");
                }
                if let Some(s) = format_iso_date(hi, &mut iso) {
                    ctx.set_attr(node, "max", s);
                } else {
                    ctx.remove_attr(node, "max");
                }
            } else {
                ctx.remove_attr(node, "value");
                ctx.remove_attr(node, "min");
                ctx.remove_attr(node, "max");
            }
        }

        if sync_all || watched_only || (dirty_words & DP_DISABLED_MASK) != 0 {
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
                ctx.set_attr(node, "data-nv-date-picker-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-date-picker-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & DP_LABEL_MASK) != 0 {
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
                || (dirty_words & (DP_DATE_MASK | DP_DISABLED_MASK)) != 0)
            && let Some(el) = ctx.live_element
        {
            sync_date_picker_idl_props(el, val_str, core.effective_disabled);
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
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let has_active = !self
            .committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        if !has_active {
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }

        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let committed = Arc::clone(&self.committed_states);
        ctx.on_root("change", false, move |ev| {
            use wasm_bindgen::JsCast;
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if !el.has_attribute("data-nv-date-picker") {
                return;
            }
            let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() else {
                return;
            };
            if !inp.type_().eq_ignore_ascii_case("date") {
                return;
            }
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            let Some(&(target_id, _)) = chain.first() else {
                return;
            };
            let snap_to_committed = |inp: &web_sys::HtmlInputElement| {
                if let Some(expected) = committed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&target_id)
                    .map(|s| s.value_str.clone())
                    && inp.value() != expected
                {
                    inp.set_value(&expected);
                }
            };
            if inp.disabled() {
                snap_to_committed(inp);
                return;
            }
            let Some((min_d, max_d)) = committed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&target_id)
                .map(|s| (s.min, s.max))
            else {
                return;
            };
            let listener = sinks
                .find(&chain, |st, n| st.listens::<DatePicker>(n, DatePickerEvent::Change))
                .map(|&(id, _)| id);
            let parsed = parse_dom_date_change(&inp.value(), min_d, max_d);
            if let (Some(id), Some(packed)) = (listener, parsed) {
                sinks.emit(|q, sid, ts| q.push_date_picker_change(sid, id, ts, packed));
                snap_to_committed(inp);
            } else {
                snap_to_committed(inp);
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if !should_sync_retagged_date_picker(store, node, &el.tag_name()) {
            self.committed_states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&node);
            return;
        }
        if let Some(row) = store.try_row::<DatePicker>(node) {
            let (lo, hi, val) = resolve_dates(&row);
            let mut val_buf = [0u8; 10];
            let val_str = format_iso_date(val, &mut val_buf).unwrap_or("");
            self.record_committed_state(node, val_str, lo, hi);
            let disabled =
                CoreDatePickerAttrs::resolve(store, node, row.disabled()).effective_disabled;
            sync_date_picker_idl_props(el, val_str, disabled);
        }
    }
}

/// Registers [`DatePickerWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(DatePickerWebSystem::new());
}

#[cfg(test)]
mod tests;
