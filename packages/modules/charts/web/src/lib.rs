//! Web DOM & SSR adapter for `nativeview-charts` (`WebTableSystem`).
//!
//! Emits CSP-safe semantic `<svg>` referencing `--nv-chart-*` CSS custom properties
//! contributed through `StyleSheetCache` (zero inline `<style>` tags, 4-polarity SSR diffable),
//! with discrete hover/focus crosshair bands, keyboard-focusable slices/bars/tiles/cells, and
//! root-delegated `ChartEvent::{Select, Hover, HoverLeave}` dispatch.

use core::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_charts::svg::write_web_svg_inner_with_state;
use nativeview_charts::{
    Chart, ChartEvent, ChartKind, ChartPalette, ChartSelection, ChartSpec, WebSvgOptions,
    chart_hover_of, chart_selection_of,
};
#[cfg(target_arch = "wasm32")]
use nativeview_charts::ChartEventBufExt;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Accessibility, Layout};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

const EVENTS_WORD_MASK: u32 = 1u32 << Chart::DESC.events_word;
const SPEC_WORD_MASK: u32 = 1u32 << Chart::SPEC.word();
const TITLE_WORD_MASK: u32 = 1u32 << Chart::TITLE.word();
const ARIA_LABEL_WORD_MASK: u32 = 1u32 << Chart::ARIA_LABEL.word();
const SELECTED_WORD_MASK: u32 =
    (1u32 << Chart::SELECTED_GROUP.word()) | (1u32 << Chart::SELECTED_ITEM.word());
const HOVERED_WORD_MASK: u32 =
    (1u32 << Chart::HOVERED_GROUP.word()) | (1u32 << Chart::HOVERED_ITEM.word());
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
    assert!((HOVERED_WORD_MASK & SVG_DIRTY_MASK) == 0);
};

/// Static deduplicated CSS Nesting rules for zero-JS hover/focus crosshair bands and interactive
/// pie/donut/bar/treemap/heatmap element states.
const CHART_INTERACTION_CSS: &str = concat!(
    "& .nv-ch-tip{opacity:0;pointer-events:none;}",
    "& .nv-ch-rule{opacity:0;}",
    "&:not([data-nv-band-active=\"true\"]) .nv-ch-band:is(:hover,:focus-within) :is(.nv-ch-tip,.nv-ch-rule){opacity:1;}",
    "& :is(.nv-ch-band,.nv-ch-tip-band)[data-hovered=\"true\"] :is(.nv-ch-tip,.nv-ch-rule){opacity:1;}",
    "& .nv-ch-band:focus{outline:none;}",
    "& .nv-ch-tile{outline:none;}",
    "& .nv-ch-tile text{user-select:none;pointer-events:none;}",
    "& .nv-ch-tile[role=\"button\"]{cursor:pointer;}",
    "& .nv-ch-tile:is(:hover,:focus-visible,[data-hovered=\"true\"]) rect:first-of-type{stroke:var(--nv-chart-focus);stroke-width:1.75;stroke-opacity:1;}",
    "&[data-nv-chart-kind=\"treemap\"] .nv-ch-tile:is(:hover,:focus-visible,[data-hovered=\"true\"]) rect:first-of-type{fill-opacity:0.34;}",
    "&[data-nv-chart-kind=\"heatmap\"] .nv-ch-tile:is(:hover,:focus-visible,[data-hovered=\"true\"]) rect:first-of-type{fill-opacity:0.34;}",
    "& circle.nv-ch-tile:is(:hover,:focus-visible,[data-hovered=\"true\"]){stroke:var(--nv-chart-focus);stroke-width:2;fill:var(--nv-chart-surface);}",
    "& .nv-ch-slice:is(:hover,:focus-visible,[data-hovered=\"true\"]) :is(path,circle){stroke:var(--nv-chart-focus);stroke-width:1.75;filter:brightness(1.08);}",
    "& .nv-ch-tile[data-selected=\"true\"] rect:first-of-type{stroke:var(--nv-chart-focus);stroke-width:2.25;stroke-opacity:1;}",
    "& circle.nv-ch-tile[data-selected=\"true\"]{stroke:var(--nv-chart-focus);stroke-width:2.25;fill:var(--nv-chart-surface);}",
    "& .nv-ch-slice[data-selected=\"true\"] :is(path,circle){stroke:var(--nv-chart-focus);stroke-width:2.25;}",
    "&[data-nv-chart-kind=\"treemap\"] .nv-ch-tile[data-selected=\"true\"] rect:first-of-type{fill-opacity:0.38;}",
    "&[data-nv-chart-kind=\"heatmap\"] .nv-ch-tile[data-selected=\"true\"] rect:first-of-type{fill-opacity:0.42;}",
    "& .nv-ch-tile[data-selected=\"true\"]:focus-visible{outline:2px solid var(--nv-chart-focus);outline-offset:1px;}",
);

fn sync_controlled_hover_attr(ctx: &mut WebSystemCommitCtx<'_>, node: NodeId, hovered: Option<ChartSelection>) {
    if let Some(hov) = hovered {
        let mut idx_buf = String::with_capacity(8);
        let _ = write!(idx_buf, "{}", hov.item_idx);
        ctx.set_attr(node, "data-nv-band-ctrl", &idx_buf);
    } else {
        ctx.remove_attr(node, "data-nv-band-ctrl");
    }
}

#[cfg(target_arch = "wasm32")]
fn resolve_band_index_from_target(target: &web_sys::Element) -> Option<u16> {
    if let Ok(Some(tile)) = target.closest("[data-nv-chart-item]")
        && let Some(raw) = tile.get_attribute("data-nv-chart-item")
        && let Ok(idx) = raw.parse::<u16>()
    {
        return Some(idx);
    }
    target.closest(".nv-ch-band[data-band-index]").ok().flatten()
        .and_then(|b| b.get_attribute("data-band-index"))
        .and_then(|s| s.parse::<u16>().ok())
}

#[cfg(target_arch = "wasm32")]
fn recompute_effective_band(el: &web_sys::Element) {
    let effective = el.get_attribute("data-nv-band-ptr")
        .or_else(|| el.get_attribute("data-nv-band-focus"))
        .or_else(|| el.get_attribute("data-nv-band-ctrl"))
        .and_then(|s| s.parse::<u16>().ok());
    if let Ok(Some(prev)) = el.query_selector(".nv-ch-band[data-hovered=\"true\"]") {
        let _ = prev.remove_attribute("data-hovered");
    }
    if let Ok(Some(prev)) = el.query_selector(".nv-ch-tip-band[data-hovered=\"true\"]") {
        let _ = prev.remove_attribute("data-hovered");
    }
    if let Some(idx) = effective {
        let _ = el.set_attribute("data-nv-band-active", "true");
        thread_local! { static BAND_SEL_BUF: std::cell::RefCell<String> = std::cell::RefCell::new(String::with_capacity(40)); }
        BAND_SEL_BUF.with_borrow_mut(|sel| {
            sel.clear();
            let _ = write!(sel, ".nv-ch-band[data-band-index=\"{idx}\"]");
            if let Ok(Some(b)) = el.query_selector(sel) { let _ = b.set_attribute("data-hovered", "true"); }
            sel.clear();
            let _ = write!(sel, ".nv-ch-tip-band[data-band-index=\"{idx}\"]");
            if let Ok(Some(b)) = el.query_selector(sel) { let _ = b.set_attribute("data-hovered", "true"); }
        });
    } else {
        let _ = el.remove_attribute("data-nv-band-active");
    }
}

#[cfg(target_arch = "wasm32")]
fn sync_band_hover_source(el: &web_sys::Element, attr: &str, item_idx: Option<u16>) {
    if let Some(idx) = item_idx {
        thread_local! { static IDX_BUF: std::cell::RefCell<String> = std::cell::RefCell::new(String::with_capacity(8)); }
        IDX_BUF.with_borrow_mut(|s| { s.clear(); let _ = write!(s, "{idx}"); let _ = el.set_attribute(attr, s); });
    } else {
        let _ = el.remove_attribute(attr);
    }
    recompute_effective_band(el);
}

#[cfg(target_arch = "wasm32")]
fn sync_live_hover(el: &web_sys::Element, hovered: Option<ChartSelection>) -> bool {
    if let Ok(prev) = el.query_selector_all(".nv-ch-tile[data-hovered=\"true\"]") {
        for i in 0..prev.length() {
            if let Some(node_el) = prev.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) {
                let _ = node_el.remove_attribute("data-hovered");
            }
        }
    }
    recompute_effective_band(el);
    let Some(hov) = hovered else { return true; };
    thread_local! { static HOVER_SEL_BUF: std::cell::RefCell<String> = std::cell::RefCell::new(String::with_capacity(64)); }
    HOVER_SEL_BUF.with_borrow_mut(|sel| {
        sel.clear();
        let _ = write!(sel, "[data-nv-chart-group=\"{}\"][data-nv-chart-item=\"{}\"]", hov.group_idx, hov.item_idx);
        if let Ok(Some(tile)) = el.query_selector(sel) { let _ = tile.set_attribute("data-hovered", "true"); true } else { false }
    })
}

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
    ev_id: nativeview_abi::EventId,
) -> Option<(NodeId, ChartSelection)> {
    let tile = target.closest("[data-nv-chart-item]").ok()??;
    if !root.contains(Some(&tile)) {
        return None;
    }
    let group_idx = tile.get_attribute("data-nv-chart-group")?.parse::<u16>().ok()?;
    let item_idx = tile.get_attribute("data-nv-chart-item")?.parse::<u16>().ok()?;
    let chain = nativeview_backend_web::collect_ancestors(&tile, root);
    let slot = Chart::slot();
    let &(id, ref chart_el) = sinks.find(&chain, |st, id| st.listens_slot(slot, id, ev_id))?;
    if let Ok(Some(owner)) = tile.closest("[data-nv-chart-kind]")
        && !chart_el.is_same_node(Some(&owner))
    {
        return None;
    }
    Some((id, ChartSelection::new(group_idx, item_idx)))
}

#[cfg(target_arch = "wasm32")]
fn resolve_chart_owner_for_event(
    target: &web_sys::Element,
    root: &web_sys::Element,
    sinks: &nativeview_backend_web::WebRootEventSinks,
    ev_id: nativeview_abi::EventId,
) -> Option<(NodeId, web_sys::Element)> {
    let owner = target.closest("[data-nv-chart-kind]").ok()??;
    if !root.contains(Some(&owner)) {
        return None;
    }
    let chain = nativeview_backend_web::collect_ancestors(&owner, root);
    let slot = Chart::slot();
    let &(id, ref chart_el) = sinks.find(&chain, |st, id| st.listens_slot(slot, id, ev_id))?;
    if !chart_el.is_same_node(Some(&owner)) {
        return None;
    }
    Some((id, owner))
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
        let (def_w, def_h) = kind.default_viewbox();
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
            interactive: row.listeners().contains(ChartEvent::Select)
                || row.listeners().contains(ChartEvent::Hover),
            selected: chart_selection_of(row),
        };
        write_web_svg_inner_with_state(
            &spec,
            row.title(),
            aria,
            w,
            h,
            opts,
            chart_hover_of(row),
            out,
        );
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
        if let Some(hov) = chart_hover_of(row) {
            let mut idx_buf = String::with_capacity(8);
            let _ = write!(idx_buf, "{}", hov.item_idx);
            write_attr("data-nv-band-ctrl", &idx_buf, out);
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

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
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
        // Palette-only edits do not rebuild the SVG tree; hover-only syncs live DOM attrs on wasm32.
        if dirty_words != 0 && (dirty_words & (SVG_DIRTY_MASK | SELECTED_WORD_MASK | HOVERED_WORD_MASK)) == 0 {
            return;
        }
        let Some(row) = store.try_row::<Chart>(node) else {
            return;
        };
        if dirty_words == 0 || (dirty_words & HOVERED_WORD_MASK) != 0 {
            sync_controlled_hover_attr(ctx, node, chart_hover_of(row));
        }
        // Fast-path DOM attribute updates for selection/hover changes (including fixed-center polar
        // slices); fall back to full SVG re-emission only if a target node is missing.
        #[cfg(target_arch = "wasm32")]
        {
            if dirty_words != 0
                && !ctx.is_retagged()
                && (dirty_words & SVG_DIRTY_MASK) == 0
                && (dirty_words & (SELECTED_WORD_MASK | HOVERED_WORD_MASK)) != 0
                && let Some(el) = ctx.live_element
                && el.first_element_child().is_some()
            {
                let mut needs_full = false;
                if (dirty_words & SELECTED_WORD_MASK) != 0 {
                    let sel = chart_selection_of(row);
                    sync_live_selection(el, sel);
                    if sel.is_some()
                        && el.query_selector("[data-selected=\"true\"]").ok().flatten().is_none()
                    {
                        needs_full = true;
                    }
                }
                if !needs_full
                    && (dirty_words & HOVERED_WORD_MASK) != 0
                    && !sync_live_hover(el, chart_hover_of(row))
                {
                    needs_full = true;
                }
                if !needs_full {
                    return;
                }
            }
        }
        if dirty_words != 0
            && (dirty_words & (SVG_DIRTY_MASK | SELECTED_WORD_MASK | HOVERED_WORD_MASK)) == 0
        {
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
            sync_controlled_hover_attr(ctx, node, chart_hover_of(row));
            #[cfg(target_arch = "wasm32")]
            if let Some(el) = ctx.live_element {
                recompute_effective_band(el);
            }
        } else {
            ctx.clear_inner_html(node);
            ctx.remove_attr(node, "data-nv-band-ctrl");
            #[cfg(target_arch = "wasm32")]
            if let Some(el) = ctx.live_element {
                let _ = el.remove_attribute("data-nv-band-active");
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, _tag: &str, el: &web_sys::Element) {
        if let Some(row) = store.try_row::<Chart>(node) {
            sync_live_selection(el, chart_selection_of(row));
            let _ = sync_live_hover(el, chart_hover_of(row));
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let slot = Chart::slot();
        let select_ev = ChartEvent::Select.event_id();
        let hover_ev = ChartEvent::Hover.event_id();
        let leave_ev = ChartEvent::HoverLeave.event_id();
        let any_active = ctx.state.has_active_slot_event(slot, select_ev)
            || ctx.state.has_active_slot_event(slot, hover_ev)
            || ctx.state.has_active_slot_event(slot, leave_ev);
        if !any_active || ctx.suspended {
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
            if let Some((id, sel)) = resolve_tile_selection(&target, &r, &sinks, select_ev) {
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
            if let Some((id, sel)) = resolve_tile_selection(&target, &r, &sinks, select_ev) {
                ev.prevent_default();
                sinks.emit(|q, sid, ts| q.push_chart_select(sid, id, ts, sel));
            }
        });
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        ctx.on_root("pointerover", false, move |ev| {
            let Some(target) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if let Ok(Some(owner)) = target.closest("[data-nv-chart-kind]")
                && r.contains(Some(&owner))
            {
                let item = resolve_band_index_from_target(&target);
                sync_band_hover_source(&owner, "data-nv-band-ptr", item);
            }
            if let Some((id, sel)) = resolve_tile_selection(&target, &r, &sinks, hover_ev) {
                let tile = target.closest("[data-nv-chart-item]").ok().flatten();
                let parse_f = |attr: &str| {
                    tile.as_ref()
                        .and_then(|t| t.get_attribute(attr))
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                };
                let (def_ax, def_ay) = ev
                    .dyn_ref::<web_sys::MouseEvent>()
                    .map_or((0.0, 0.0), |me| (me.offset_x() as f32, me.offset_y() as f32));
                let hover = nativeview_charts::ChartHoverEvent {
                    selection: sel,
                    anchor_x: parse_f("data-nv-chart-ax").unwrap_or(def_ax),
                    anchor_y: parse_f("data-nv-chart-ay").unwrap_or(def_ay),
                    value: parse_f("data-nv-chart-val").unwrap_or(0.0),
                };
                sinks.emit(|q, sid, ts| q.push_chart_hover(sid, id, ts, hover));
            }
        });
        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        ctx.on_root("pointerout", false, move |ev| {
            let Some(target) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if let Ok(Some(owner)) = target.closest("[data-nv-chart-kind]")
                && r.contains(Some(&owner))
            {
                let staying = ev
                    .dyn_ref::<web_sys::MouseEvent>()
                    .and_then(|me| me.related_target())
                    .and_then(|rt| rt.dyn_into::<web_sys::Node>().ok())
                    .is_some_and(|n| owner.contains(Some(&n)));
                if !staying {
                    sync_band_hover_source(&owner, "data-nv-band-ptr", None);
                }
            }
            if let Some((id, owner)) = resolve_chart_owner_for_event(&target, &r, &sinks, leave_ev) {
                let staying_inside = ev
                    .dyn_ref::<web_sys::MouseEvent>()
                    .and_then(|me| me.related_target())
                    .and_then(|rt| rt.dyn_into::<web_sys::Node>().ok())
                    .is_some_and(|n| owner.contains(Some(&n)));
                if !staying_inside {
                    sinks.emit(|q, sid, ts| q.push_chart_hover_leave(sid, id, ts));
                }
            }
        });
        let r = ctx.root.clone();
        ctx.on_root("focusin", false, move |ev| {
            let Some(target) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if let Ok(Some(owner)) = target.closest("[data-nv-chart-kind]")
                && r.contains(Some(&owner))
            {
                let item = resolve_band_index_from_target(&target);
                sync_band_hover_source(&owner, "data-nv-band-focus", item);
            }
        });
        let r = ctx.root.clone();
        ctx.on_root("focusout", false, move |ev| {
            let Some(target) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if let Ok(Some(owner)) = target.closest("[data-nv-chart-kind]")
                && r.contains(Some(&owner))
            {
                let staying = ev
                    .dyn_ref::<web_sys::FocusEvent>()
                    .and_then(|fe| fe.related_target())
                    .and_then(|rt| rt.dyn_into::<web_sys::Node>().ok())
                    .is_some_and(|n| owner.contains(Some(&n)));
                if !staying {
                    sync_band_hover_source(&owner, "data-nv-band-focus", None);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests;
