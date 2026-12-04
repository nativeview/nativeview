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
#[cfg(any(target_arch = "wasm32", test))]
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

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;
    use nativeview_backend_web::{WebBackend, WebTableRegistry};
    use nativeview_charts::{
        AxisFormat, ChartColorSlot, ChartHeatmapCell, ChartReferenceLine, ChartRow, ChartSeries,
        ChartTreemapGroup, ChartTreemapItem,
    };
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Rgba};

    fn sample_line_spec() -> ChartSpec {
        ChartSpec::line()
            .show_legend(true)
            .y_format(AxisFormat::Percent)
            .y_bounds(Some(0.0), Some(100.0))
            .x_labels(["W1", "W2", "W3", "W4", "W5", "W6", "W7", "W8"])
            .series(
                ChartSeries::from_ys("L2+", ChartColorSlot::Series0, [10.0, 22.0, 35.0, 50.0, 62.0, 74.0, 81.0, 90.0])
                    .area_fill(true),
            )
            .reference_line(ChartReferenceLine::y_threshold(80.0, "Goal"))
    }

    #[test]
    fn chart_web_owns_children_emits_csp_safe_svg_and_live_commits() {
        assert!(ChartWebSystem.owns_children());

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let line_n = tx.create();
        let tree_n = tx.create();
        let heat_n = tx.create();
        tx.set_children(NodeId::ROOT, &[line_n, tree_n, heat_n]);

        ChartRow::write(
            &mut tx,
            line_n,
            &ChartRow {
                spec: sample_line_spec(),
                palette: ChartPalette::DEFAULT_DARK,
                title: "Maturity <Trend>".to_owned(),
                aria_label: "Maturity trend chart".to_owned(),
                selected: None,
            },
        );
        ChartRow::write(
            &mut tx,
            tree_n,
            &ChartRow {
                spec: ChartSpec::treemap().treemap_group(
                    ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
                        ChartTreemapItem::new("store", 100.0, ChartColorSlot::Series1).detail("L2"),
                        ChartTreemapItem::new("proto", 30.0, ChartColorSlot::Series2).hatched(true),
                    ]),
                ),
                palette: ChartPalette::DEFAULT_DARK,
                title: "Surface Map".to_owned(),
                aria_label: "Treemap".to_owned(),
                selected: Some(ChartSelection::new(0, 0)),
            },
        );
        tx.edit::<Chart>(tree_n).listen(ChartEvent::Select);
        ChartRow::write(
            &mut tx,
            heat_n,
            &ChartRow {
                spec: ChartSpec::heatmap()
                    .x_labels(["Web", "Skia"])
                    .y_labels(["Charts"])
                    .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
                    .heatmap_cell(ChartHeatmapCell::new(0, 1, 2.0, ChartColorSlot::Series1).label("L2")),
                palette: ChartPalette::DEFAULT_DARK,
                title: "Matrix".to_owned(),
                aria_label: "Coverage matrix".to_owned(),
                selected: None,
            },
        );
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ChartWebSystem);
        let ssr = web.render_ssr(&store);

        assert!(ssr.html.contains("data-nv-chart-kind=\"line\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-nv-chart-kind=\"treemap\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-nv-chart-kind=\"heatmap\""), "{}", ssr.html);
        assert!(ssr.html.contains("<title>Maturity &lt;Trend&gt;</title>"), "{}", ssr.html);
        assert!(ssr.html.contains("var(--nv-chart-s0)"), "{}", ssr.html);
        assert!(ssr.html.contains("class=\"nv-ch-band\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-flip=\"left\""), "{}", ssr.html);
        assert!(ssr.html.contains("class=\"nv-ch-tile\""), "{}", ssr.html);
        assert!(ssr.html.contains("role=\"button\" aria-pressed=\"true\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-selected=\"true\""), "{}", ssr.html);
        assert!(!ssr.html.contains("<style"), "strict CSP: zero inline <style> in SVG HTML");
        assert!(!ssr.html.contains("fill=\"#"), "Web SVG must use CSS vars, never baked hex");
        assert!(ssr.style_css.contains("--nv-chart-s0:#38bdf8;"), "{}", ssr.style_css);
        assert!(ssr.style_css.contains(".nv-ch{"), "{}", ssr.style_css);

        // Live DOM commit path populates plugin_inner_html and attributes cleanly.
        web.commit(&store, &changes).expect("commit");
        assert!(
            web.renderer()
                .plugin_inner_html(line_n)
                .is_some_and(|s| s.contains("<polyline") && s.contains("nv-ch-band"))
        );
        assert!(
            web.renderer()
                .plugin_attrs(line_n)
                .iter()
                .any(|(k, v)| k == "data-nv-chart-kind" && v == "line")
        );
    }

    #[test]
    fn chart_web_diffs_cleanly_across_all_four_polarities() {
        let make = |palette: ChartPalette| {
            let mut s = NodeStore::new();
            let mut tx = s.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            ChartRow::write(
                &mut tx,
                n,
                &ChartRow {
                    spec: sample_line_spec(),
                    palette,
                    title: "Trend".to_owned(),
                    aria_label: "Trend".to_owned(),
                    selected: None,
                },
            );
            tx.commit_into(&mut ChangeSet::default());
            s
        };

        let hc_light = ChartPalette {
            bg: Rgba::rgb(0xff, 0xff, 0xff),
            text: Rgba::rgb(0x00, 0x00, 0x00),
            focus: Rgba::rgb(0x00, 0x40, 0xcc),
            ..ChartPalette::DEFAULT_LIGHT
        };
        let hc_dark = ChartPalette {
            bg: Rgba::rgb(0x00, 0x00, 0x00),
            text: Rgba::rgb(0xff, 0xff, 0xff),
            focus: Rgba::rgb(0x7d, 0xd3, 0xfc),
            ..ChartPalette::DEFAULT_DARK
        };

        let dark = make(ChartPalette::DEFAULT_DARK);
        let light = make(ChartPalette::DEFAULT_LIGHT);
        let hcl = make(hc_light);
        let hcd = make(hc_dark);

        let mut reg = WebTableRegistry::new();
        reg.register(ChartWebSystem);

        for (label, variant) in [("light", &light), ("hc-light", &hcl), ("hc-dark", &hcd)] {
            let overrides = ssr_style_overrides(&dark, variant, &reg).expect("matching tree");
            assert_eq!(overrides.len(), 1, "{label}: expected 1 class override: {overrides:?}");
            let decls = &overrides[0].declarations;
            assert!(decls.contains("--nv-chart-bg:"), "{label}: {decls}");
            assert!(
                !decls.contains(".nv-ch-band") && !decls.contains("opacity"),
                "{label}: static nested rules must never leak into polarity overrides: {decls}"
            );
        }
    }

    #[test]
    fn chart_web_commit_skips_svg_rebuild_on_palette_or_a11y_edit_and_clears_kind_attr() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        ChartRow::write(
            &mut tx,
            n,
            &ChartRow {
                spec: sample_line_spec(),
                palette: ChartPalette::DEFAULT_DARK,
                title: "Latency".to_owned(),
                aria_label: "Latency".to_owned(),
                selected: None,
            },
        );
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ChartWebSystem);
        web.commit(&store, &changes).expect("initial commit");
        let initial_svg = web.renderer().plugin_inner_html(n).expect("initial svg").to_owned();
        assert!(web.renderer().plugin_attrs(n).iter().any(|(k, v)| k == "data-nv-chart-kind" && v == "line"));

        // Palette-only edit must not rebuild `<svg>` innerHTML.
        let mut tx = store.tx();
        tx.edit::<Chart>(n).palette(Some(&ChartPalette::DEFAULT_LIGHT));
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("palette commit");
        assert_eq!(web.renderer().plugin_inner_html(n), Some(initial_svg.as_str()));

        // Watched `Accessibility` label edit updates `aria-label` without rebuilding `<svg>`.
        let mut tx = store.tx();
        tx.edit::<Accessibility>(n).label("Core label");
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("a11y commit");
        assert_eq!(web.renderer().plugin_inner_html(n), Some(initial_svg.as_str()));
        assert!(!web.renderer().plugin_attrs(n).iter().any(|(k, _)| k == "aria-label"));

        // Clearing `spec` to `None` removes `data-nv-chart-kind` and clears `inner_html`.
        let mut tx = store.tx();
        tx.edit::<Chart>(n).spec(None);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("clear spec commit");
        assert!(web.renderer().plugin_inner_html(n).is_none());
        assert!(!web.renderer().plugin_attrs(n).iter().any(|(k, _)| k == "data-nv-chart-kind"));
    }

    #[test]
    fn chart_web_selection_only_dirty_words_and_heatmap_row_col_aria_label() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let hm = tx.create();
        tx.set_children(NodeId::ROOT, &[hm]);
        ChartRow::write(
            &mut tx,
            hm,
            &ChartRow {
                spec: ChartSpec::heatmap()
                    .x_labels(["Web", "Skia"])
                    .y_labels(["Charts"])
                    .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
                    .heatmap_cell(ChartHeatmapCell::new(0, 1, 2.0, ChartColorSlot::Series1).label("L2")),
                palette: ChartPalette::DEFAULT_DARK,
                title: "Matrix".to_owned(),
                aria_label: "Matrix".to_owned(),
                selected: Some(ChartSelection::new(0, 0)),
            },
        );
        tx.edit::<Chart>(hm).listen(ChartEvent::Select);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ChartWebSystem);
        web.commit(&store, &changes).expect("initial commit");
        let svg0 = web.renderer().plugin_inner_html(hm).expect("initial svg");
        assert!(svg0.contains("aria-label=\"Charts · Web — L2\""), "{svg0}");
        assert!(svg0.contains("data-nv-chart-group=\"0\" data-nv-chart-item=\"0\" role=\"button\" aria-pressed=\"true\""), "{svg0}");

        // Selection-only update dirties ONLY `SELECTED_WORD_MASK` (zero `SVG_DIRTY_MASK` bits).
        let mut tx = store.tx();
        tx.edit::<Chart>(hm).selected_group(Some(0)).selected_item(Some(1));
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        let dirty = changes
            .table(Chart::slot())
            .and_then(|tc| tc.iter().find(|&(id, _)| id == hm))
            .map(|(_, mask)| mask)
            .expect("dirty chart row");
        assert_ne!(dirty & SELECTED_WORD_MASK, 0);
        assert_eq!(dirty & SVG_DIRTY_MASK, 0, "selection-only edit must not dirty SVG_DIRTY_MASK");
        web.commit(&store, &changes).expect("selection commit");
        let svg1 = web.renderer().plugin_inner_html(hm).expect("updated mirror svg");
        assert!(svg1.contains("data-nv-chart-group=\"0\" data-nv-chart-item=\"1\" role=\"button\" aria-pressed=\"true\""), "{svg1}");
    }
}
