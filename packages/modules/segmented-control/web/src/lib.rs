//! Web DOM & SSR adapter for `nativeview-segmented-control` (`WebTableSystem`).
//!
//! - For standalone `nv.segmented_control` nodes (`!has_visual_children`), renders a semantic
//!   `<div class="nv nv-segmented-control" role="radiogroup">` with
//!   `<button type="button" role="radio" aria-checked="true|false" tabindex="0|-1">` segment
//!   children, controlled pointer click and RTL-aware keyboard (`ArrowLeft`/`ArrowRight`/`Home`/
//!   `End`/`Space`/`Enter`) forwarding (`SegmentedControlEvent::Change`) on `wasm32`, and
//!   `@layer nv-base` light/dark `color-scheme` CSS strictly below user `TypedStyle`
//!   (`@layer nv-s`).
//! - For composite segmented controls that own visual children, leaves children untouched while
//!   syncing ARIA and `data-nv-segmented-control*` attributes.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_segmented_control::{
    MAX_SEGMENTS, SegmentedControl, SegmentedControlRef, read_segmented_options,
};
#[cfg(target_arch = "wasm32")]
use nativeview_segmented_control::{
    SegmentedControlEvent, SegmentedControlEventBufExt, resolve_segment_nav_key,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Accessibility, Direction, Interaction, Layout, has_visual_children,
};

/// Static `@layer nv-base` class name for standalone segmented controls.
pub const SEGMENTED_CONTROL_BASE_CLASS: &str = "nv-segmented-control";
/// Static `@layer nv-base` container CSS declarations for standalone segmented controls.
pub const SEGMENTED_CONTROL_BASE_CSS: &str = "display:inline-flex;flex-direction:row;align-items:stretch;min-height:32px;padding:2px;border-radius:8px;border:1px solid color-mix(in srgb,CanvasText 16%,transparent);background:color-mix(in srgb,CanvasText 8%,Canvas);color:CanvasText;gap:2px;box-sizing:border-box;user-select:none;";
/// Static `@layer nv-base` class name applied when a standalone segmented control is disabled.
pub const SEGMENTED_CONTROL_DISABLED_CLASS: &str = "nv-segmented-control-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone segmented controls.
pub const SEGMENTED_CONTROL_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";
/// Deduplication key for the `@layer nv-base` segment button rules.
pub const SEGMENTED_CONTROL_PARTS_RULE_KEY: &str = "nv-segmented-control-parts";
/// `@layer nv-base` CSS rules styling inner `<button role="radio">` segment items.
pub const SEGMENTED_CONTROL_PARTS_CSS: &str = "@layer nv-base{.nv-segmented-control>button[role=\"radio\"]{flex:1 1 0;min-width:64px;height:100%;padding:0 12px;border:none;border-radius:6px;background:transparent;color:inherit;font-family:inherit;font-size:13px;font-weight:500;line-height:1;display:inline-flex;align-items:center;justify-content:center;cursor:pointer;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;position:relative;margin:0;box-sizing:border-box;transition:background-color 120ms ease,color 120ms ease,box-shadow 120ms ease;}.nv-segmented-control>button[role=\"radio\"]:hover:not(:disabled):not([aria-checked=\"true\"]){background:color-mix(in srgb,CanvasText 6%,transparent);}.nv-segmented-control>button[role=\"radio\"][aria-checked=\"true\"]{background:var(--nv-seg-tint,Canvas);color:var(--nv-seg-active-fg,CanvasText);font-weight:600;box-shadow:0 1px 2px color-mix(in srgb,CanvasText 14%,transparent);}.nv-segmented-control>button[role=\"radio\"]:focus-visible{outline:2px solid var(--nv-seg-tint,AccentColor);outline-offset:-2px;z-index:1;}.nv-segmented-control>button[role=\"radio\"]:disabled{cursor:not-allowed;opacity:0.45;}}";

const SEG_OPTIONS_MASK: u32 = (1u32 << SegmentedControl::OPTIONS.word())
    | (1u32 << SegmentedControl::SELECTED_INDEX.word());
const SEG_DISABLED_MASK: u32 = 1u32 << SegmentedControl::DISABLED.word();
const SEG_LABEL_MASK: u32 = 1u32 << SegmentedControl::LABEL.word();

/// Tracked Rust-committed state for a standalone segmented control node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CommittedSegmentedState {
    selected_index: Option<usize>,
    segment_count: usize,
    disabled_mask: u32,
    disabled: bool,
    is_rtl: bool,
}

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreSegmentedAttrs {
    role: bool,
    disabled: bool,
    effective_disabled: bool,
    label: bool,
}

impl CoreSegmentedAttrs {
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

#[inline]
fn is_effective_rtl(store: &NodeStore, mut node: NodeId) -> bool {
    loop {
        if let Some(layout) = store.try_row::<Layout>(node) {
            match layout.direction() {
                Direction::Rtl => return true,
                Direction::Ltr => return false,
                Direction::Inherit => {}
            }
        }
        let Some(parent) = store.parent(node) else {
            return false;
        };
        if parent == node {
            return false;
        }
        node = parent;
    }
}

#[inline]
fn contrasting_fg_css(bg: Rgba) -> &'static str {
    let luma =
        (u32::from(bg.r()) * 299 + u32::from(bg.g()) * 587 + u32::from(bg.b()) * 114) / 1000;
    if luma >= 150 { "#0f172a" } else { "#ffffff" }
}

/// Returns `true` when `sync_retagged_element` should populate segment `<button>` HTML for `node`.
#[inline]
pub fn should_sync_retagged_segmented_control(store: &NodeStore, node: NodeId, tag: &str) -> bool {
    tag.eq_ignore_ascii_case("div") && !has_visual_children(store, node)
}

/// Resolves the committed segment state and roving `tabindex="0"` index for `row`.
#[inline]
fn resolve_segmented_state(
    store: &NodeStore,
    node: NodeId,
    row: &SegmentedControlRef<'_>,
    effective_disabled: bool,
) -> (CommittedSegmentedState, Option<usize>) {
    let opts = read_segmented_options(store, row.options());
    let segment_count = opts.map_or(0, |v| v.len().min(MAX_SEGMENTS));
    let disabled_mask = opts.map_or(0, |v| v.disabled_mask());
    let raw_sel = row.selected_index();
    let selected_index =
        (raw_sel >= 0 && (raw_sel as usize) < segment_count).then_some(raw_sel as usize);
    let tab_stop = if effective_disabled {
        None
    } else if let Some(sel) = selected_index
        && (disabled_mask & (1u32 << sel)) == 0
    {
        Some(sel)
    } else {
        (0..segment_count).find(|&i| (disabled_mask & (1u32 << i)) == 0)
    };
    (
        CommittedSegmentedState {
            selected_index,
            segment_count,
            disabled_mask,
            disabled: effective_disabled,
            is_rtl: is_effective_rtl(store, node),
        },
        tab_stop,
    )
}

fn write_segments_html(
    store: &NodeStore,
    node: NodeId,
    row: &SegmentedControlRef<'_>,
    effective_disabled: bool,
    out: &mut String,
) -> CommittedSegmentedState {
    let (state, tab_stop) = resolve_segmented_state(store, node, row, effective_disabled);
    if let Some(view) = read_segmented_options(store, row.options()) {
        for (i, opt) in view.iter().take(MAX_SEGMENTS).enumerate() {
            let is_selected = state.selected_index == Some(i);
            let is_disabled = effective_disabled || opt.disabled;
            let tab_idx = if tab_stop == Some(i) { "0" } else { "-1" };
            out.push_str("<button type=\"button\" role=\"radio\"");
            let _ = write!(out, " data-nv-seg-idx=\"{i}\"");
            write_attr("aria-checked", if is_selected { "true" } else { "false" }, out);
            write_attr("tabindex", tab_idx, out);
            if is_selected {
                write_attr("data-nv-seg-selected", "true", out);
            }
            if is_disabled {
                out.push_str(" disabled");
            }
            out.push('>');
            push_text_escaped(opt.label, out);
            out.push_str("</button>");
        }
    }
    state
}

/// Parses a `data-nv-seg-idx` attribute string and checks it against the committed control state.
///
/// Returns `Some(idx)` only when the control is enabled, `idx < segment_count`, and segment `idx`
/// is not disabled.
#[inline]
pub fn resolve_clicked_segment_index(
    raw_idx: &str,
    segment_count: usize,
    disabled_mask: u32,
    control_disabled: bool,
) -> Option<usize> {
    if control_disabled {
        return None;
    }
    let idx: usize = raw_idx.parse().ok()?;
    if idx >= segment_count || idx >= MAX_SEGMENTS {
        return None;
    }
    if (disabled_mask & (1u32 << idx)) != 0 {
        return None;
    }
    Some(idx)
}

/// [`WebTableSystem`] plugin for [`SegmentedControl`] (`nv.segmented_control`).
#[derive(Debug, Default, Clone)]
pub struct SegmentedControlWebSystem {
    committed_states: Arc<Mutex<HashMap<NodeId, CommittedSegmentedState>>>,
}

impl SegmentedControlWebSystem {
    /// Creates a new [`SegmentedControlWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted standalone segmented control nodes tracked for lazy `wasm32`
    /// root click/keydown listener attachment.
    #[inline]
    pub fn active_control_count(&self) -> usize {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Returns the last Rust-committed selected segment index for `node`.
    #[inline]
    pub fn committed_selected_index(&self, node: NodeId) -> Option<Option<usize>> {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|s| s.selected_index)
    }

    fn record_committed_state(&self, node: NodeId, state: CommittedSegmentedState) -> bool {
        let mut map = self
            .committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(node, state).is_none()
    }
}

impl WebTableSystem for SegmentedControlWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        SegmentedControl::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        112
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::SSR_INNER
            | WebTableCaps::STYLE
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::ROOT_LISTENERS
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit() | Interaction::slot().bit() | Layout::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        (!has_visual_children(store, node)).then_some("div")
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        _tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<SegmentedControl>(node) else {
            return;
        };
        let core = CoreSegmentedAttrs::resolve(store, node, row.disabled());
        if !core.role {
            write_attr("role", "radiogroup", out);
        }
        if !core.disabled && row.disabled() {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nv-segmented-control", "", out);
        if core.effective_disabled {
            write_attr("data-nv-segmented-disabled", "true", out);
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<SegmentedControl>(node) else {
            return false;
        };
        let core = CoreSegmentedAttrs::resolve(store, node, row.disabled());
        let _ = write_segments_html(store, node, &row, core.effective_disabled, out);
        true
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
        let Some(row) = store.try_row::<SegmentedControl>(node) else {
            return;
        };
        out.push_at_rule(
            SEGMENTED_CONTROL_PARTS_RULE_KEY.to_owned(),
            SEGMENTED_CONTROL_PARTS_CSS.to_owned(),
        );
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(72);
            decls.push_str("--nv-seg-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push_str(";--nv-seg-active-fg:");
            decls.push_str(contrasting_fg_css(tint));
            decls.push(';');
            out.push_hashed_base_class_rule("nv-seg-", decls);
        }
        out.push_base_class_rule(SEGMENTED_CONTROL_BASE_CLASS, SEGMENTED_CONTROL_BASE_CSS);
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(
                SEGMENTED_CONTROL_DISABLED_CLASS,
                SEGMENTED_CONTROL_DISABLED_CSS,
            );
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<SegmentedControl>(node) else {
            return;
        };
        let disabled = row.disabled();
        let core = CoreSegmentedAttrs::resolve(store, node, disabled);
        let is_standalone =
            ctx.resolved_tag(store, node).eq_ignore_ascii_case("div") && !has_visual_children(store, node);

        let committed = is_standalone
            .then(|| resolve_segmented_state(store, node, &row, core.effective_disabled).0);
        let is_new = match committed {
            Some(st) => self.record_committed_state(node, st),
            None => {
                self.committed_states
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&node);
                false
            }
        };
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || is_new;

        if sync_all || watched_only {
            ctx.set_attr(node, "data-nv-segmented-control", "");
            ctx.sync_fallback_attr(node, "role", core.role, Some("radiogroup"));
            if !is_standalone {
                ctx.clear_inner_html(node);
            }
        }

        if is_standalone
            && (sync_all
                || watched_only
                || (dirty_words & (SEG_OPTIONS_MASK | SEG_DISABLED_MASK)) != 0)
        {
            let mut html = String::new();
            let _ = write_segments_html(store, node, &row, core.effective_disabled, &mut html);
            ctx.set_inner_html(node, html);
        }

        if sync_all || watched_only || (dirty_words & SEG_DISABLED_MASK) != 0 {
            ctx.sync_fallback_attr(
                node,
                "aria-disabled",
                core.disabled,
                disabled.then_some("true"),
            );
            if core.effective_disabled {
                ctx.set_attr(node, "data-nv-segmented-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-segmented-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & SEG_LABEL_MASK) != 0 {
            let label = row.label();
            ctx.sync_fallback_attr(
                node,
                "aria-label",
                core.label,
                (!label.is_empty()).then_some(label),
            );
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

        // Pointer click on any `<button data-nv-seg-idx>` child.
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let committed = Arc::clone(&self.committed_states);
            ctx.on_root("click", false, move |ev| {
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                let Ok(Some(btn)) = el.closest("button[data-nv-seg-idx]") else {
                    return;
                };
                let Ok(Some(group)) = btn.closest("[data-nv-segmented-control]") else {
                    return;
                };
                let Some(raw_idx) = btn.get_attribute("data-nv-seg-idx") else {
                    return;
                };
                let chain = nativeview_backend_web::collect_ancestors(&group, &r);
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
                let Some(idx) = resolve_clicked_segment_index(
                    &raw_idx,
                    state.segment_count,
                    state.disabled_mask,
                    state.disabled,
                ) else {
                    return;
                };
                if let Some(&(listener_id, _)) = sinks.find(&chain, |st, n| {
                    st.listens::<SegmentedControl>(n, SegmentedControlEvent::Change)
                }) {
                    sinks.emit(|q, sid, ts| {
                        q.push_segmented_control_change(sid, listener_id, ts, Some(idx));
                    });
                }
            });
        }

        // Keyboard navigation (RTL-aware ArrowLeft/ArrowRight/Home/End + Space/Enter).
        {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let committed = Arc::clone(&self.committed_states);
            ctx.on_root("keydown", false, move |ev| {
                use wasm_bindgen::JsCast;
                let Some(kev) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
                    return;
                };
                if kev.is_composing() || kev.meta_key() || kev.ctrl_key() || kev.alt_key() {
                    return;
                }
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                let Ok(Some(group)) = el.closest("[data-nv-segmented-control]") else {
                    return;
                };
                let chain = nativeview_backend_web::collect_ancestors(&group, &r);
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
                if state.disabled {
                    return;
                }
                let key = kev.key();
                let focused_idx = el
                    .closest("button[data-nv-seg-idx]")
                    .ok()
                    .flatten()
                    .and_then(|b| b.get_attribute("data-nv-seg-idx"))
                    .and_then(|s| s.parse::<usize>().ok());

                let next_idx = match key.as_str() {
                    " " | "Enter" => focused_idx.filter(|&i| {
                        i < state.segment_count && (state.disabled_mask & (1u32 << i)) == 0
                    }),
                    "ArrowLeft" | "ArrowRight" | "Home" | "End" => resolve_segment_nav_key(
                        &key,
                        focused_idx.or(state.selected_index),
                        state.disabled_mask,
                        state.segment_count,
                        state.is_rtl,
                    ),
                    _ => return,
                };
                kev.prevent_default();
                let Some(idx) = next_idx else {
                    return;
                };
                if let Some(&(listener_id, _)) = sinks.find(&chain, |st, n| {
                    st.listens::<SegmentedControl>(n, SegmentedControlEvent::Change)
                }) {
                    sinks.emit(|q, sid, ts| {
                        q.push_segmented_control_change(sid, listener_id, ts, Some(idx));
                    });
                }
            });
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if !should_sync_retagged_segmented_control(store, node, &el.tag_name()) {
            self.committed_states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&node);
            return;
        }
        if let Some(row) = store.try_row::<SegmentedControl>(node) {
            let core = CoreSegmentedAttrs::resolve(store, node, row.disabled());
            let mut html = String::new();
            let st = write_segments_html(store, node, &row, core.effective_disabled, &mut html);
            self.record_committed_state(node, st);
            el.set_inner_html(&html);
        }
    }
}

/// Registers [`SegmentedControlWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(SegmentedControlWebSystem::new());
}

#[cfg(test)]
mod tests;
