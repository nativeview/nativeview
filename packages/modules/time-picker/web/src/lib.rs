//! Web DOM & SSR adapter for `nativeview-time-picker` (`WebTableSystem`).
//!
//! - For standalone `nv.time_picker` nodes (`!has_visual_children`), renders a native
//!   `<input class="nv nv-time-picker" data-nv-time-picker="true" type="time">` with ISO-8601
//!   `value`, `min`, and `max` attributes (omitted when unset), `step` in seconds, `disabled`,
//!   fallback `aria-label`, live DOM `.value`/`.disabled` IDL sync, controlled `change` forwarding
//!   (`TimePickerEvent::Change`) with order-independent microtask + `change` snapback on `wasm32`,
//!   and `@layer nv-base` styles strictly below user `TypedStyle` (`@layer nv-s`).
//! - For composite time pickers that own visual children, leaves the element tag and children
//!   untouched while syncing ARIA and `data-nv-time-picker*` attributes.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_time_picker_web::register(web.table_registry_mut());
//! ```

#![warn(missing_docs)]

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction, has_visual_children};
use nativeview_time_picker::{
    TIME_NONE, TimePicker, TimePickerRef, clamp_time, format_iso_time, normalize_step_seconds,
    normalize_time_bounds, parse_iso_time, shows_seconds,
};
#[cfg(target_arch = "wasm32")]
use nativeview_time_picker::{TimePickerEvent, TimePickerEventBufExt};

/// Static `@layer nv-base` class name for standalone `<input type="time">`.
pub const TIME_PICKER_BASE_CLASS: &str = "nv-time-picker";
/// Static `@layer nv-base` CSS declarations for standalone time pickers (strictly below `@layer nv-s`).
pub const TIME_PICKER_BASE_CSS: &str = "appearance:auto;display:inline-block;min-width:100px;width:156px;height:36px;padding:0 12px;border:1px solid color-mix(in srgb,CanvasText 30%,transparent);border-radius:8px;background:Field;color:FieldText;margin:0;font-family:inherit;font-size:14px;line-height:normal;cursor:pointer;box-sizing:border-box;";
/// Static `@layer nv-base` class name applied when a standalone time picker is disabled.
pub const TIME_PICKER_DISABLED_CLASS: &str = "nv-time-picker-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone time pickers.
pub const TIME_PICKER_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";

const TP_TIME_MASK: u32 = (1u32 << TimePicker::VALUE.word())
    | (1u32 << TimePicker::MIN.word())
    | (1u32 << TimePicker::MAX.word())
    | (1u32 << TimePicker::STEP_SECONDS.word());
const TP_DISABLED_MASK: u32 = 1u32 << TimePicker::DISABLED.word();
const TP_LABEL_MASK: u32 = 1u32 << TimePicker::LABEL.word();

/// Tracked Rust-committed DOM value and bounds for controlled `<input type="time">` snapback.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CommittedTimeState {
    value_str: String,
    min: i32,
    max: i32,
    disabled: bool,
}

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreTimePickerAttrs {
    role: bool,
    disabled: bool,
    effective_disabled: bool,
    label: bool,
}

impl CoreTimePickerAttrs {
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
pub fn should_sync_retagged_time_picker(store: &NodeStore, node: NodeId, tag: &str) -> bool {
    tag.eq_ignore_ascii_case("input") && !has_visual_children(store, node)
}

/// Parses a browser `<input type="time">` `.value` string against normalized `[min, max]` bounds,
/// returning `None` when `bad_input` is `true` (so a partially cleared input is not mistaken for
/// an intentional `TIME_NONE` clear):
/// - `bad_input == true` -> `None`,
/// - `""` -> `Some(TIME_NONE)` (cleared),
/// - valid `"HH:MM"` or `"HH:MM:SS"` -> `Some(clamp_time(secs, min, max))`,
/// - invalid string -> `None`.
#[inline]
pub fn parse_dom_time_change_with_validity(
    raw: &str,
    bad_input: bool,
    min: i32,
    max: i32,
) -> Option<i32> {
    if bad_input {
        None
    } else {
        parse_dom_time_change(raw, min, max)
    }
}

/// Determines whether a live `input` event on `<input type="time">` should schedule a controlled
/// microtask snapback.
///
/// Guards against `bad_input` (partially typed time segments), snapping back on `input` when the
/// control is disabled or has no `TimePickerEvent::Change` listener so uncontrolled DOM drift
/// cannot linger before blur/dismiss.
#[inline]
pub const fn should_snap_time_input(
    listens_change: bool,
    effective_disabled: bool,
    bad_input: bool,
) -> bool {
    if effective_disabled {
        true
    } else if bad_input {
        false
    } else {
        !listens_change
    }
}

/// Parses a browser `<input type="time">` `.value` string against normalized `[min, max]` bounds:
/// - `""` -> `Some(TIME_NONE)` (cleared),
/// - valid `"HH:MM"` or `"HH:MM:SS"` -> `Some(clamp_time(secs, min, max))`,
/// - invalid string -> `None`.
#[inline]
pub fn parse_dom_time_change(raw: &str, min: i32, max: i32) -> Option<i32> {
    if raw.is_empty() {
        Some(TIME_NONE)
    } else {
        parse_iso_time(raw).map(|secs| clamp_time(secs, min, max))
    }
}

#[inline]
fn resolve_times(row: &TimePickerRef<'_>) -> (i32, i32, i32, u32, bool) {
    let (lo, hi) = normalize_time_bounds(row.min(), row.max());
    let val = clamp_time(row.value(), lo, hi);
    let step = normalize_step_seconds(row.step_seconds());
    (lo, hi, val, step, shows_seconds(step))
}

#[cfg(target_arch = "wasm32")]
fn sync_time_picker_idl_props(el: &web_sys::Element, val_str: &str, disabled: bool) {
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

/// [`WebTableSystem`] plugin for [`TimePicker`] (`nv.time_picker`).
#[derive(Debug, Default, Clone)]
pub struct TimePickerWebSystem {
    committed_states: Arc<Mutex<HashMap<NodeId, CommittedTimeState>>>,
}

impl TimePickerWebSystem {
    /// Creates a new [`TimePickerWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn microtask_owner_key(&self) -> usize {
        Arc::as_ptr(&self.committed_states) as usize
    }

    /// Number of currently mounted standalone `<input type="time">` nodes tracked for lazy
    /// `wasm32` root `change` listener attachment and controlled drift snapback.
    #[inline]
    pub fn active_input_count(&self) -> usize {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Returns the last Rust-committed ISO time string (`""`, `"HH:MM"`, or `"HH:MM:SS"`) tracked
    /// for standalone `<input type="time">` `node`, if currently mounted.
    #[inline]
    pub fn committed_value(&self, node: NodeId) -> Option<String> {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|s| s.value_str.clone())
    }

    fn record_committed_state(
        &self,
        node: NodeId,
        val_str: &str,
        min: i32,
        max: i32,
        disabled: bool,
    ) -> bool {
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
                existing.disabled = disabled;
                false
            }
            None => {
                map.insert(
                    node,
                    CommittedTimeState {
                        value_str: val_str.to_owned(),
                        min,
                        max,
                        disabled,
                    },
                );
                true
            }
        }
    }
}

impl WebTableSystem for TimePickerWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        TimePicker::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        114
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
        let Some(row) = store.try_row::<TimePicker>(node) else {
            return;
        };
        let core = CoreTimePickerAttrs::resolve(store, node, row.disabled());
        let is_input = tag.eq_ignore_ascii_case("input");
        let (lo, hi, val, step, with_secs) = resolve_times(&row);
        let mut iso = [0u8; 8];

        if is_input {
            write_attr("type", "time", out);
            if let Some(s) = format_iso_time(val, with_secs, &mut iso) {
                write_attr("value", s, out);
            }
            if let Some(s) = format_iso_time(lo, with_secs, &mut iso) {
                write_attr("min", s, out);
            }
            if let Some(s) = format_iso_time(hi, with_secs, &mut iso) {
                write_attr("max", s, out);
            }
            let _ = write!(out, " step=\"{step}\"");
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
        write_attr("data-nv-time-picker", "true", out);
        if core.effective_disabled {
            write_attr("data-nv-time-picker-disabled", "true", out);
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
        let Some(row) = store.try_row::<TimePicker>(node) else {
            return;
        };
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(64);
            decls.push_str("--nv-time-picker-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push_str(";accent-color:var(--nv-time-picker-tint);");
            out.push_hashed_base_class_rule("nv-tp-", decls);
        }
        out.push_base_class_rule(TIME_PICKER_BASE_CLASS, TIME_PICKER_BASE_CSS);
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(TIME_PICKER_DISABLED_CLASS, TIME_PICKER_DISABLED_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<TimePicker>(node) else {
            return;
        };
        let disabled = row.disabled();
        let core = CoreTimePickerAttrs::resolve(store, node, disabled);
        let is_input = ctx.resolved_tag(store, node).eq_ignore_ascii_case("input");
        let (lo, hi, val, step, with_secs) = resolve_times(&row);

        let mut val_buf = [0u8; 8];
        let val_str = format_iso_time(val, with_secs, &mut val_buf).unwrap_or("");
        let is_new_input = if is_input {
            self.record_committed_state(node, val_str, lo, hi, core.effective_disabled)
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
            ctx.set_attr(node, "data-nv-time-picker", "true");
            if is_input {
                ctx.set_attr(node, "type", "time");
                ctx.sync_fallback_attr(node, "role", core.role, None);
            } else {
                ctx.remove_attr(node, "type");
                ctx.sync_fallback_attr(node, "role", core.role, Some("group"));
            }
        }

        let mut iso = [0u8; 8];
        if sync_all || watched_only || (dirty_words & TP_TIME_MASK) != 0 {
            if is_input {
                if !val_str.is_empty() {
                    ctx.set_attr(node, "value", val_str);
                } else {
                    ctx.remove_attr(node, "value");
                }
                if let Some(s) = format_iso_time(lo, with_secs, &mut iso) {
                    ctx.set_attr(node, "min", s);
                } else {
                    ctx.remove_attr(node, "min");
                }
                if let Some(s) = format_iso_time(hi, with_secs, &mut iso) {
                    ctx.set_attr(node, "max", s);
                } else {
                    ctx.remove_attr(node, "max");
                }
                let mut step_buf = String::with_capacity(8);
                let _ = write!(step_buf, "{step}");
                ctx.set_attr(node, "step", &step_buf);
            } else {
                ctx.remove_attr(node, "value");
                ctx.remove_attr(node, "min");
                ctx.remove_attr(node, "max");
                ctx.remove_attr(node, "step");
            }
        }

        if sync_all || watched_only || (dirty_words & TP_DISABLED_MASK) != 0 {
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
                ctx.set_attr(node, "data-nv-time-picker-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-time-picker-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & TP_LABEL_MASK) != 0 {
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
                || (dirty_words & (TP_TIME_MASK | TP_DISABLED_MASK)) != 0)
            && let Some(el) = ctx.live_element
        {
            sync_time_picker_idl_props(el, val_str, core.effective_disabled);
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

        let schedule_snap = |owner_key: usize,
                             committed: &Arc<Mutex<HashMap<NodeId, CommittedTimeState>>>,
                             target_id: NodeId,
                             inp: &web_sys::HtmlInputElement| {
            let committed_mt = Arc::clone(committed);
            let inp_mt = inp.clone();
            nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
                if inp_mt.is_connected()
                    && let Some(expected) = committed_mt
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(&target_id)
                        .map(|s| s.value_str.clone())
                    && (inp_mt.value() != expected || inp_mt.validity().bad_input())
                {
                    inp_mt.set_value(&expected);
                }
            });
        };

        // Guard live `input` drift when disabled or read-only (no `Change` listener), while
        // respecting `validity.badInput` during in-progress typing.
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let committed = Arc::clone(&self.committed_states);
            let owner_key = self.microtask_owner_key();
            ctx.on_root("input", false, move |ev| {
                use wasm_bindgen::JsCast;
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                if !el.has_attribute("data-nv-time-picker") {
                    return;
                }
                let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() else {
                    return;
                };
                if !inp.type_().eq_ignore_ascii_case("time") {
                    return;
                }
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                let Some(&(target_id, _)) = chain.first() else {
                    return;
                };
                let Some(state_disabled) = committed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&target_id)
                    .map(|s| s.disabled)
                else {
                    return;
                };
                let effective_disabled = inp.disabled() || state_disabled;
                let bad_input = inp.validity().bad_input();
                let listens_change = sinks
                    .find(&chain, |st, n| st.listens::<TimePicker>(n, TimePickerEvent::Change))
                    .is_some();
                if should_snap_time_input(listens_change, effective_disabled, bad_input) {
                    schedule_snap(owner_key, &committed, target_id, inp);
                }
            });
        }

        // Emit `TimePickerEvent::Change` on committed browser `change` (ignoring `badInput`
        // partial clears) and defer controlled snapback to a microtask so sync or async commits
        // settle cleanly without spinbutton focus reset or flicker.
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let committed = Arc::clone(&self.committed_states);
            let owner_key = self.microtask_owner_key();
            ctx.on_root("change", false, move |ev| {
                use wasm_bindgen::JsCast;
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                if !el.has_attribute("data-nv-time-picker") {
                    return;
                }
                let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() else {
                    return;
                };
                if !inp.type_().eq_ignore_ascii_case("time") {
                    return;
                }
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                let Some(&(target_id, _)) = chain.first() else {
                    return;
                };
                let Some((min_t, max_t, state_disabled)) = committed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&target_id)
                    .map(|s| (s.min, s.max, s.disabled))
                else {
                    return;
                };
                if inp.disabled() || state_disabled {
                    schedule_snap(owner_key, &committed, target_id, inp);
                    return;
                }
                let bad_input = inp.validity().bad_input();
                let listener = sinks
                    .find(&chain, |st, n| st.listens::<TimePicker>(n, TimePickerEvent::Change))
                    .map(|&(id, _)| id);
                let parsed =
                    parse_dom_time_change_with_validity(&inp.value(), bad_input, min_t, max_t);
                if let (Some(id), Some(secs)) = (listener, parsed) {
                    sinks.emit(|q, sid, ts| q.push_time_picker_change(sid, id, ts, secs));
                }
                schedule_snap(owner_key, &committed, target_id, inp);
            });
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if !should_sync_retagged_time_picker(store, node, &el.tag_name()) {
            self.committed_states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&node);
            return;
        }
        if let Some(row) = store.try_row::<TimePicker>(node) {
            let (lo, hi, val, _step, with_secs) = resolve_times(&row);
            let mut val_buf = [0u8; 8];
            let val_str = format_iso_time(val, with_secs, &mut val_buf).unwrap_or("");
            let disabled =
                CoreTimePickerAttrs::resolve(store, node, row.disabled()).effective_disabled;
            self.record_committed_state(node, val_str, lo, hi, disabled);
            sync_time_picker_idl_props(el, val_str, disabled);
        }
    }
}

/// Registers [`TimePickerWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(TimePickerWebSystem::new());
}

#[cfg(test)]
mod tests;
