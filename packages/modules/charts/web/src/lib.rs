//! Web DOM & SSR adapter for `nativeview-charts` (`WebTableSystem`).
//!
//! Emits CSP-safe semantic `<svg>` referencing `--nv-chart-*` CSS custom properties
//! contributed through `StyleSheetCache` (zero inline `<style>` tags, 4-polarity SSR diffable),
//! with discrete zero-JS hover/focus crosshair bands and keyboard-focusable treemap/heatmap tiles.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_charts::{
    Chart, ChartEvent, ChartKind, ChartPalette, ChartSpec, WebSvgOptions, chart_selection_of,
    write_web_svg_inner_with_options,
};
#[cfg(target_arch = "wasm32")]
use nativeview_charts::ChartSelection;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Accessibility, Layout};

#[cfg(target_arch = "wasm32")]
use nativeview_charts::ChartEventBufExt;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

const EVENTS_WORD_MASK: u32 = 1u32 << Chart::DESC.events_word;
const SPEC_WORD_MASK: u32 = 1u32 << Chart::SPEC.word();
const TITLE_WORD_MASK: u32 = 1u32 << Chart::TITLE.word();
const ARIA_LABEL_WORD_MASK: u32 = 1u32 << Chart::ARIA_LABEL.word();
const SELECTED_WORD_MASK: u32 =
    (1u32 << Chart::SELECTED_GROUP.word()) | (1u32 << Chart::SELECTED_ITEM.word());
const SVG_DIRTY_MASK: u32 =
    SPEC_WORD_MASK | TITLE_WORD_MASK | ARIA_LABEL_WORD_MASK | EVENTS_WORD_MASK;

const _: () = {
    assert!(Chart::PALETTE.word() != Chart::SPEC.word());
    assert!(Chart::PALETTE.word() != Chart::TITLE.word());
    assert!(Chart::PALETTE.word() != Chart::ARIA_LABEL.word());
    assert!(Chart::PALETTE.word() != Chart::DESC.events_word);
    assert!(Chart::PALETTE.word() != Chart::SELECTED_GROUP.word());
    assert!(Chart::PALETTE.word() != Chart::SELECTED_ITEM.word());
    assert!((SELECTED_WORD_MASK & SVG_DIRTY_MASK) == 0);
};

/// Static deduplicated CSS Nesting rules for zero-JS hover/focus crosshair bands and interactive
/// treemap/heatmap tile states (brace-depth-aware `ssr_style_overrides` diffs only `--nv-chart-*`
/// custom properties).
const CHART_INTERACTION_CSS: &str = concat!(
    "& .nv-ch-tip{opacity:0;pointer-events:none;}",
    "& .nv-ch-rule{opacity:0;}",
    "& .nv-ch-band:is(:hover,:focus-within) .nv-ch-tip{opacity:1;}",
    "& .nv-ch-band:is(:hover,:focus-within) .nv-ch-rule{opacity:1;}",
    "& .nv-ch-band:focus{outline:none;}",
    "& .nv-ch-tile{outline:none;}",
    "& .nv-ch-tile text{user-select:none;pointer-events:none;}",
    "& .nv-ch-tile[role=\"button\"]{cursor:pointer;}",
    "& .nv-ch-tile:is(:hover,:focus-visible) rect:first-of-type{stroke:var(--nv-chart-focus);stroke-width:1.75;stroke-opacity:1;fill-opacity:0.34;}",
    "& .nv-ch-tile[data-selected=\"true\"] rect:first-of-type{stroke:var(--nv-chart-focus);stroke-width:2.25;stroke-opacity:1;fill-opacity:0.38;}",
    "&[data-nv-chart-kind=\"heatmap\"] .nv-ch-tile[data-selected=\"true\"] rect:first-of-type{fill-opacity:0.42;}",
    "& .nv-ch-tile[data-selected=\"true\"]:focus-visible{outline:2px solid var(--nv-chart-focus);outline-offset:1px;}",
);

#[cfg(target_arch = "wasm32")]
fn sync_live_selection(el: &web_sys::Element, selected: Option<ChartSelection>) {
    if let Ok(prev) = el.query_selector_all("[data-selected=\"true\"]") {
        for i in 0..prev.length() {
            if let Some(node) = prev.item(i)
                && let Ok(tile) = node.dyn_into::<web_sys::Element>()
            {
                let _ = tile.remove_attribute("data-selected");
                if tile.get_attribute("role").as_deref() == Some("button") {
                    let _ = tile.set_attribute("aria-pressed", "false");
                }
            }
        }
    }
    if let Some(sel) = selected {
        let mut selector = String::with_capacity(64);
        let _ = write!(
            selector,
            "[data-nv-chart-group=\"{}\"][data-nv-chart-item=\"{}\"]",
            sel.group_idx, sel.item_idx
        );
        if let Ok(Some(tile)) = el.query_selector(&selector) {
            let _ = tile.set_attribute("data-selected", "true");
            if tile.get_attribute("role").as_deref() == Some("button") {
                let _ = tile.set_attribute("aria-pressed", "true");
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn resolve_tile_selection(
    target: &web_sys::Element,
    root: &web_sys::Element,
    sinks: &nativeview_backend_web::WebRootEventSinks,
) -> Option<(NodeId, ChartSelection)> {
    let tile = target.closest("[data-nv-chart-item]").ok()??;
    if !root.contains(Some(&tile)) {
        return None;
    }
    let group_idx = tile.get_attribute("data-nv-chart-group")?.parse::<u16>().ok()?;
    let item_idx = tile.get_attribute("data-nv-chart-item")?.parse::<u16>().ok()?;
    let chain = nativeview_backend_web::collect_ancestors(&tile, root);
    let slot = Chart::slot();
    let select_ev = ChartEvent::Select.event_id();
    let &(id, ref chart_el) = sinks.find(&chain, |st, id| st.listens_slot(slot, id, select_ev))?;
    if let Ok(Some(owner)) = tile.closest("[data-nv-chart-kind]")
        && !chart_el.is_same_node(Some(&owner))
    {
        return None;
    }
    Some((id, ChartSelection::new(group_idx, item_idx)))
}

/// `WebTableSystem` plugin for [`Chart`] (`nv.chart`).
#[derive(Debug, Default, Clone, Copy)]
pub struct ChartWebSystem;

impl ChartWebSystem {
    fn has_core_aria_label(store: &NodeStore, node: NodeId) -> bool {
        node != NodeId::ROOT
            && store
                .try_row::<Accessibility>(node)
                .is_some_and(|a| !a.label().is_empty())
    }

    fn resolve_viewbox(store: &NodeStore, node: NodeId, kind: ChartKind) -> (f32, f32) {
        let (def_w, def_h) = match kind {
            ChartKind::Sparkline => (120.0, 28.0),
            ChartKind::Treemap => (640.0, 360.0),
            ChartKind::Heatmap => (640.0, 240.0),
            ChartKind::Bar | ChartKind::StackedBar | ChartKind::Line | ChartKind::Area => {
                (640.0, 280.0)
            }
        };
        let Some(layout) = store.try_row::<Layout>(node) else {
            return (def_w, def_h);
        };
        let lw = layout.width();
        let lh = layout.height();
        let w = if lw.is_points() && lw.value().is_finite() && lw.value() >= 32.0 {
            lw.value()
        } else {
            def_w
        };
        let h = if lh.is_points() && lh.value().is_finite() && lh.value() >= 16.0 {
            lh.value()
        } else {
            def_h
        };
        (w, h)
    }

    fn render_svg(store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        let Some(row) = store.try_row::<Chart>(node) else {
            return false;
        };
        let Some(spec_view) = store.resource::<ChartSpec>(row.spec()) else {
            return false;
        };
        let spec = spec_view.to_owned();
        let (w, h) = Self::resolve_viewbox(store, node, spec.kind);
        let aria = if !row.aria_label().is_empty() {
            row.aria_label()
        } else {
            row.title()
        };
        let opts = WebSvgOptions {
            interactive: row.listeners().contains(ChartEvent::Select),
            selected: chart_selection_of(row),
        };
        write_web_svg_inner_with_options(&spec, row.title(), aria, w, h, opts, out);
        true
    }

    fn write_palette_css(palette: &ChartPalette, out: &mut String) {
        for (slot, rgba) in palette.all_slots() {
            out.push_str(slot.css_var_name());
            out.push(':');
            ColorRgba::from(rgba).write_css(out);
            out.push(';');
        }
    }
}

impl WebTableSystem for ChartWebSystem {
    fn slot(&self) -> TableSlot {
        Chart::slot()
    }

    fn priority(&self) -> u8 {
        115
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER | WebTableCaps::STYLE
    }

    fn owns_children(&self) -> bool {
        true
    }

    fn tracked_events_word(&self) -> Option<u8> {
        Some(Chart::DESC.events_word)
    }

    fn watched_slots(&self) -> nativeview_store::TableSet {
        nativeview_store::TableSet(Accessibility::slot().bit() | Layout::slot().bit())
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store.has::<Chart>(node).then_some("div")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<Chart>(node) else {
            return;
        };
        if let Some(spec) = store.resource::<ChartSpec>(row.spec()) {
            write_attr("data-nv-chart-kind", spec.kind().as_str(), out);
        }
        let label = if !row.aria_label().is_empty() {
            row.aria_label()
        } else {
            row.title()
        };
        if !Self::has_core_aria_label(store, node) && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        Self::render_svg(store, node, out)
    }

    fn resolve_style(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
        let Some(row) = store.try_row::<Chart>(node) else {
            return;
        };
        let palette = store
            .resource::<ChartPalette>(row.palette())
            .unwrap_or_default();
        let mut palette_decls = String::with_capacity(320);
        Self::write_palette_css(&palette, &mut palette_decls);
        out.push_hashed_class_rule("nv-chp-", palette_decls);
        out.push_class_rule("nv-ch".to_owned(), CHART_INTERACTION_CSS.to_owned());
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        // Palette-only edits update CSS custom properties in `resolve_style`; SVG & attrs stay intact.
        if dirty_words != 0 && (dirty_words & (SVG_DIRTY_MASK | SELECTED_WORD_MASK)) == 0 {
            return;
        }
        let Some(row) = store.try_row::<Chart>(node) else {
            return;
        };
        // Selection-only edits on live `wasm32` DOM patch `[data-selected]` / `[aria-pressed]`
        // in-place so the SVG never re-parses and keyboard focus stays on the activated tile.
        // Bypass when retagged (fresh empty element) so `set_inner_html` writes the updated SVG.
        #[cfg(target_arch = "wasm32")]
        if dirty_words != 0
            && !ctx.is_retagged()
            && (dirty_words & SVG_DIRTY_MASK) == 0
            && (dirty_words & SELECTED_WORD_MASK) != 0
            && let Some(el) = ctx.live_element
            && el.first_element_child().is_some()
        {
            sync_live_selection(el, chart_selection_of(row));
            return;
        }
        let spec_view = store.resource::<ChartSpec>(row.spec());
        if dirty_words == 0 || (dirty_words & SPEC_WORD_MASK) != 0 {
            if let Some(spec) = spec_view {
                ctx.set_attr(node, "data-nv-chart-kind", spec.kind().as_str());
            } else {
                ctx.remove_attr(node, "data-nv-chart-kind");
            }
        }
        let label = if !row.aria_label().is_empty() {
            row.aria_label()
        } else {
            row.title()
        };
        ctx.sync_fallback_attr(
            node,
            "aria-label",
            Self::has_core_aria_label(store, node),
            (!label.is_empty()).then_some(label),
        );
        // On watched-table re-commits (`dirty_words == 0`, e.g. Accessibility or unrelated Layout
        // change), skip rebuilding `<svg>` when the rendered viewBox dimensions already match.
        if dirty_words == 0 {
            let Some(spec) = spec_view else {
                ctx.clear_inner_html(node);
                return;
            };
            let (w, h) = Self::resolve_viewbox(store, node, spec.kind());
            let mut prefix = String::with_capacity(40);
            let _ = write!(prefix, "<svg viewBox=\"0 0 {w:.0} {h:.0}\"");
            if ctx.current_inner_html(node).is_some_and(|s| s.starts_with(&prefix)) {
                return;
            }
        }
        let mut svg = String::with_capacity(2048);
        if Self::render_svg(store, node, &mut svg) {
            ctx.set_inner_html(node, svg);
        } else {
            ctx.clear_inner_html(node);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(row) = store.try_row::<Chart>(node) {
            sync_live_selection(el, chart_selection_of(row));
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let slot = Chart::slot();
        let select_ev = ChartEvent::Select.event_id();
        if !ctx.state.has_active_slot_event(slot, select_ev) || ctx.suspended {
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        ctx.on_root("click", false, move |ev| {
            let Some(target) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if let Some((id, sel)) = resolve_tile_selection(&target, &r, &sinks) {
                sinks.emit(|q, sid, ts| q.push_chart_select(sid, id, ts, sel));
            }
        });
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        ctx.on_root("keydown", false, move |ev| {
            let Some(ke) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
                return;
            };
            if ke.shift_key()
                || ke.alt_key()
                || ke.ctrl_key()
                || ke.meta_key()
                || ke.repeat()
                || ke.is_composing()
            {
                return;
            }
            let key = ke.key();
            if key != "Enter" && key != " " {
                return;
            }
            let Some(target) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if let Some((id, sel)) = resolve_tile_selection(&target, &r, &sinks) {
                // Note: `RootEventDelegator` may already call `prevent_default()` on `" "` for
                // `role="button"` to suppress scroll; still emit tile selection here.
                ev.prevent_default();
                sinks.emit(|q, sid, ts| q.push_chart_select(sid, id, ts, sel));
            }
        });
    }
}

#[cfg(all(target_arch = "wasm32", feature = "e2e-probe"))]
pub mod parity;

#[cfg(test)]
mod tests;
