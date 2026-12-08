//! Web DOM & SSR adapter for `nativeview-segmented-control` (`WebTableSystem`).
//!
//! - For standalone `nv.segmented_control` nodes (`!has_visual_children`), renders a semantic
//!   `<div class="nv nv-segmented-control" role="radiogroup">` (suppressing outer `tabindex` via
//!   `WebTableCaps::OWN_TABINDEX`) with `<button type="button" role="radio" aria-checked="true|false"
//!   tabindex="0|-1">` segment children, propagating `Interaction::focusable()` / `tab_index()`
//!   onto the single roving active `<button>`, in-place `wasm32` DOM patching & focus preservation,
//!   controlled pointer click and RTL-aware keyboard forwarding (`SegmentedControlEvent::Change`),
//!   and `@layer nv-base` light/dark `color-scheme` CSS strictly below `@layer nv-s`.
//! - For composite segmented controls that own visual children, leaves children untouched while
//!   syncing ARIA and `data-nv-segmented-control*` attributes.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

#[cfg(target_arch = "wasm32")]
mod dom;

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
use nativeview_store::{NodeId, NodeStore, NvTable, ResourceId, Rgba, TableSet, TableSlot};
use nativeview_tables::tables::{
    Accessibility, Direction, Interaction, Layout, has_visual_children,
};

/// Static `@layer nv-base` class name for standalone segmented controls.
pub const SEGMENTED_CONTROL_BASE_CLASS: &str = "nv-segmented-control";
/// Static `@layer nv-base` container CSS declarations for standalone segmented controls.
pub const SEGMENTED_CONTROL_BASE_CSS: &str = "display:inline-flex;flex-direction:row;align-items:stretch;min-height:32px;padding:2px;border-radius:8px;border:1px solid color-mix(in srgb,CanvasText 16%,transparent);background:color-mix(in srgb,CanvasText 7%,Canvas);color:CanvasText;gap:2px;box-sizing:border-box;user-select:none;";
/// Static `@layer nv-base` class name applied when a standalone segmented control is disabled.
pub const SEGMENTED_CONTROL_DISABLED_CLASS: &str = "nv-segmented-control-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone segmented controls.
pub const SEGMENTED_CONTROL_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";
/// Deduplication key for the `@layer nv-base` segment button rules.
pub const SEGMENTED_CONTROL_PARTS_RULE_KEY: &str = "nv-segmented-control-parts";
/// `@layer nv-base` CSS rules styling inner `<button role="radio">` segment items.
pub const SEGMENTED_CONTROL_PARTS_CSS: &str = "@layer nv-base{.nv-segmented-control>button[role=\"radio\"]{flex:1 1 0;min-width:0;min-height:0;padding:0 8px;border:none;border-radius:6px;background:transparent;color:inherit;font-family:inherit;font-size:13px;font-weight:500;line-height:1.2;display:block;align-content:center;text-align:center;cursor:pointer;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;position:relative;margin:0;box-sizing:border-box;transition:background-color 120ms ease,color 120ms ease,box-shadow 120ms ease;}.nv-segmented-control>button[role=\"radio\"]:hover:not(:disabled):not([aria-checked=\"true\"]){background:color-mix(in srgb,CanvasText 6%,transparent);}.nv-segmented-control>button[role=\"radio\"][aria-checked=\"true\"]{background:var(--nv-seg-tint,Canvas);color:var(--nv-seg-active-fg,CanvasText);font-weight:600;box-shadow:0 1px 2px color-mix(in srgb,CanvasText 14%,transparent);}@supports (color:light-dark(white,black)){.nv-segmented-control[data-nv-segmented-control]{background:light-dark(color-mix(in srgb,CanvasText 7%,Canvas),color-mix(in srgb,CanvasText 6%,Canvas));}.nv-segmented-control>button[role=\"radio\"][aria-checked=\"true\"]{background:var(--nv-seg-tint,light-dark(Canvas,color-mix(in srgb,CanvasText 18%,Canvas)));box-shadow:0 1px 2px light-dark(rgba(0,0,0,0.12),rgba(0,0,0,0.45));}}.nv-segmented-control>button[role=\"radio\"]:focus-visible{outline:2px solid var(--nv-seg-tint,AccentColor);outline-offset:2px;z-index:1;}.nv-segmented-control>button[role=\"radio\"]:disabled{cursor:not-allowed;}.nv-segmented-control:not([data-nv-segmented-disabled=\"true\"])>button[role=\"radio\"]:disabled{opacity:0.45;}}";

const SEG_OPTIONS_WORD_BIT: u32 = 1u32 << SegmentedControl::OPTIONS.word();
const SEG_OPTIONS_MASK: u32 =
    SEG_OPTIONS_WORD_BIT | (1u32 << SegmentedControl::SELECTED_INDEX.word());
const SEG_DISABLED_MASK: u32 = 1u32 << SegmentedControl::DISABLED.word();
const SEG_LABEL_MASK: u32 = 1u32 << SegmentedControl::LABEL.word();

/// Tracked Rust-committed state for a standalone segmented control node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CommittedSegmentedState {
    pub(crate) options_res: ResourceId,
    pub(crate) selected_index: Option<usize>,
    pub(crate) segment_count: usize,
    pub(crate) disabled_mask: u32,
    pub(crate) disabled: bool,
    pub(crate) is_rtl: bool,
    pub(crate) tab_stop: Option<usize>,
    pub(crate) active_tab_index: Option<i16>,
}

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
pub(crate) struct CoreSegmentedAttrs {
    pub(crate) role: bool,
    pub(crate) disabled: bool,
    pub(crate) effective_disabled: bool,
    pub(crate) label: bool,
    pub(crate) focusable: bool,
    pub(crate) tab_index: Option<i16>,
}

impl CoreSegmentedAttrs {
    #[inline]
    pub(crate) fn resolve(store: &NodeStore, node: NodeId, row_disabled: bool) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let inter = store.try_row::<Interaction>(node);
        let core_disabled = inter.as_ref().is_some_and(|i| i.disabled());
        let focusable = inter.as_ref().map_or(true, |i| i.focusable());
        let tab_index = inter.as_ref().and_then(|i| i.tab_index());
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            disabled: core_disabled,
            effective_disabled: row_disabled || core_disabled,
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
            focusable,
            tab_index,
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

/// Computes the CSS active foreground color for `tint`, returning `None` for translucent tints
/// (`alpha < 128`) so text falls back to adaptive `CanvasText` on both light and dark schemes.
#[inline]
pub fn contrasting_tint_fg_css(bg: Rgba) -> Option<&'static str> {
    if bg.a() < 128 {
        return None;
    }
    let luma =
        (u32::from(bg.r()) * 299 + u32::from(bg.g()) * 587 + u32::from(bg.b()) * 114) / 1000;
    Some(if luma >= 150 { "#0f172a" } else { "#ffffff" })
}

/// Returns `true` when `sync_retagged_element` should populate segment `<button>` HTML for `node`.
#[inline]
pub fn should_sync_retagged_segmented_control(store: &NodeStore, node: NodeId, tag: &str) -> bool {
    tag.eq_ignore_ascii_case("div") && !has_visual_children(store, node)
}

/// Resolves the committed segment state, roving `tab_stop` index, and active button `tabindex`.
#[inline]
pub(crate) fn resolve_segmented_state(
    store: &NodeStore,
    node: NodeId,
    row: &SegmentedControlRef<'_>,
    core: &CoreSegmentedAttrs,
) -> CommittedSegmentedState {
    let opts = read_segmented_options(store, row.options());
    let segment_count = opts.map_or(0, |v| v.len().min(MAX_SEGMENTS));
    let disabled_mask = opts.map_or(0, |v| v.disabled_mask());
    let raw_sel = row.selected_index();
    let selected_index =
        (raw_sel >= 0 && (raw_sel as usize) < segment_count).then_some(raw_sel as usize);
    let active_tab_index = if core.effective_disabled {
        None
    } else if let Some(ti) = core.tab_index {
        (ti >= 0).then_some(ti)
    } else if core.focusable {
        Some(0)
    } else {
        None
    };
    let tab_stop = if active_tab_index.is_none() {
        None
    } else if let Some(sel) = selected_index
        && (disabled_mask & (1u32 << sel)) == 0
    {
        Some(sel)
    } else {
        (0..segment_count).find(|&i| (disabled_mask & (1u32 << i)) == 0)
    };
    CommittedSegmentedState {
        options_res: row.options(),
        selected_index,
        segment_count,
        disabled_mask,
        disabled: core.effective_disabled,
        is_rtl: is_effective_rtl(store, node),
        tab_stop,
        active_tab_index,
    }
}

pub(crate) fn write_segments_html(
    store: &NodeStore,
    row: &SegmentedControlRef<'_>,
    state: CommittedSegmentedState,
    out: &mut String,
) {
    if let Some(view) = read_segmented_options(store, row.options()) {
        for (i, opt) in view.iter().take(MAX_SEGMENTS).enumerate() {
            let is_selected = state.selected_index == Some(i);
            let is_disabled = state.disabled || opt.disabled;
            let tab_idx = if state.tab_stop == Some(i) {
                state.active_tab_index.unwrap_or(-1)
            } else {
                -1
            };
            out.push_str("<button type=\"button\" role=\"radio\"");
            let _ = write!(out, " data-nv-seg-idx=\"{i}\"");
            write_attr("aria-checked", if is_selected { "true" } else { "false" }, out);
            let _ = write!(out, " tabindex=\"{tab_idx}\"");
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
}

/// Parses a `data-nv-seg-idx` attribute string and checks it against the committed control state.
///
/// Returns `Some(idx)` only when the control is enabled, `idx < segment_count`, segment `idx` is
/// not disabled, and `Some(idx) != current_selected`.
#[inline]
pub fn resolve_clicked_segment_index(
    raw_idx: &str,
    segment_count: usize,
    disabled_mask: u32,
    control_disabled: bool,
    current_selected: Option<usize>,
) -> Option<usize> {
    if control_disabled {
        return None;
    }
    let idx: usize = raw_idx.parse().ok()?;
    if idx >= segment_count || idx >= MAX_SEGMENTS {
        return None;
    }
    if (disabled_mask & (1u32 << idx)) != 0 || current_selected == Some(idx) {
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

    fn record_committed_state(
        &self,
        node: NodeId,
        state: CommittedSegmentedState,
    ) -> Option<CommittedSegmentedState> {
        let mut map = self
            .committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(node, state)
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
            | WebTableCaps::OWN_TABINDEX
    }

    #[inline]
    fn owns_tabindex(&self, store: &NodeStore, node: NodeId) -> bool {
        !has_visual_children(store, node)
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
        let state = resolve_segmented_state(store, node, &row, &core);
        write_segments_html(store, &row, state, out);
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
            decls.push(';');
            if let Some(fg) = contrasting_tint_fg_css(tint) {
                decls.push_str("--nv-seg-active-fg:");
                decls.push_str(fg);
                decls.push(';');
            }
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
        let is_standalone = ctx.resolved_tag(store, node).eq_ignore_ascii_case("div")
            && !has_visual_children(store, node);

        let committed = is_standalone.then(|| resolve_segmented_state(store, node, &row, &core));
        let prev_state = match committed {
            Some(st) => self.record_committed_state(node, st),
            None => {
                self.committed_states
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&node);
                None
            }
        };
        let is_new = committed.is_some() && prev_state.is_none();
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || is_new;

        if sync_all || watched_only {
            ctx.set_attr(node, "data-nv-segmented-control", "");
            ctx.sync_fallback_attr(node, "role", core.role, Some("radiogroup"));
            if !is_standalone {
                ctx.clear_inner_html(node);
            }
        }

        if let Some(st) = committed
            && (sync_all
                || watched_only
                || (dirty_words & (SEG_OPTIONS_MASK | SEG_DISABLED_MASK)) != 0)
        {
            #[cfg(target_arch = "wasm32")]
            let focus_was_inside = ctx.live_element.is_some_and(dom::element_contains_active_focus);

            let options_changed = is_new
                || ctx.is_retagged()
                || (dirty_words & SEG_OPTIONS_WORD_BIT) != 0
                || prev_state.is_none_or(|p| {
                    p.options_res != st.options_res || p.segment_count != st.segment_count
                });

            #[cfg(target_arch = "wasm32")]
            let patched_in_place = if !options_changed
                && let Some(el) = ctx.live_element
            {
                dom::patch_segments_in_place(el, st)
            } else {
                false
            };
            #[cfg(not(target_arch = "wasm32"))]
            let patched_in_place = {
                let _ = options_changed;
                false
            };

            if !patched_in_place {
                let mut html = String::new();
                write_segments_html(store, &row, st, &mut html);
                ctx.set_inner_html(node, html);
            }

            #[cfg(target_arch = "wasm32")]
            if focus_was_inside
                && let Some(el) = ctx.live_element
            {
                dom::focus_segment_button(el, st.tab_stop);
            }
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
        dom::sync_root_listeners(&self.committed_states, ctx);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        dom::sync_retagged_element(&self.committed_states, store, node, el);
    }
}

/// Registers [`SegmentedControlWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(SegmentedControlWebSystem::new());
}

#[cfg(test)]
mod tests;
