//! Web DOM & SSR adapter for `nve-charts` (`WebTableSystem`).
//!
//! Emits CSP-safe semantic `<svg>` referencing `--nve-chart-*` CSS custom properties
//! contributed through `StyleSheetCache` (zero inline `<style>` tags, 4-polarity SSR diffable),
//! with discrete zero-JS hover/focus crosshair bands and keyboard-focusable treemap/heatmap tiles.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt::Write as _;

use nve_abi::ColorRgba;
use nve_backend_web::css::{WriteCss, format_content_class};
use nve_backend_web::html::write_attr;
use nve_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nve_charts::{Chart, ChartKind, ChartPalette, ChartSpec, write_web_svg_inner};
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use nve_tables::tables::{Accessibility, Layout};

const SPEC_WORD_MASK: u32 = 1u32 << Chart::SPEC.word();
const TITLE_WORD_MASK: u32 = 1u32 << Chart::TITLE.word();
const ARIA_LABEL_WORD_MASK: u32 = 1u32 << Chart::ARIA_LABEL.word();
const SVG_DIRTY_MASK: u32 = SPEC_WORD_MASK | TITLE_WORD_MASK | ARIA_LABEL_WORD_MASK;

const _: () = {
    assert!(Chart::PALETTE.word() != Chart::SPEC.word());
    assert!(Chart::PALETTE.word() != Chart::TITLE.word());
    assert!(Chart::PALETTE.word() != Chart::ARIA_LABEL.word());
};

/// Static deduplicated CSS Nesting rules for zero-JS hover/focus crosshair bands and tile focus
/// outlines (brace-depth-aware `ssr_style_overrides` diffs only `--nve-chart-*` custom properties).
const CHART_INTERACTION_CSS: &str = "& .nve-ch-tip{opacity:0;pointer-events:none;}& .nve-ch-rule{opacity:0;}& .nve-ch-band:is(:hover,:focus-within) .nve-ch-tip{opacity:1;}& .nve-ch-band:is(:hover,:focus-within) .nve-ch-rule{opacity:1;}& .nve-ch-band:focus{outline:none;}& .nve-ch-tile:is(:hover,:focus-visible) rect{stroke:var(--nve-chart-focus);}";

/// `WebTableSystem` plugin for [`Chart`] (`nve.chart`).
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
        write_web_svg_inner(&spec, row.title(), aria, w, h, out);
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

    fn watched_slots(&self) -> nve_store::TableSet {
        nve_store::TableSet(Accessibility::slot().bit() | Layout::slot().bit())
    }

    fn watches_slot(&self, slot: TableSlot) -> bool {
        slot == Accessibility::slot() || slot == Layout::slot()
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        store.has::<Chart>(node).then_some("div")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<Chart>(node) else {
            return;
        };
        if let Some(spec) = store.resource::<ChartSpec>(row.spec()) {
            write_attr("data-nve-chart-kind", spec.kind().as_str(), out);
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

    fn resolve_style(&self, store: &NodeStore, node: NodeId, out: &mut ResolvedNodeStyle) {
        let Some(row) = store.try_row::<Chart>(node) else {
            return;
        };
        let palette = store
            .resource::<ChartPalette>(row.palette())
            .unwrap_or_default();
        let mut palette_decls = String::with_capacity(320);
        Self::write_palette_css(&palette, &mut palette_decls);
        let pal_cls = format_content_class("nve-chp-", &[palette_decls.as_bytes()]);
        out.push_class_rule(pal_cls, palette_decls);
        out.push_class_rule("nve-ch".to_owned(), CHART_INTERACTION_CSS.to_owned());
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        // Palette-only edits update CSS custom properties in `resolve_style`; SVG & attrs stay intact.
        if dirty_words != 0 && (dirty_words & SVG_DIRTY_MASK) == 0 {
            return;
        }
        let Some(row) = store.try_row::<Chart>(node) else {
            return;
        };
        let spec_view = store.resource::<ChartSpec>(row.spec());
        if dirty_words == 0 || (dirty_words & SPEC_WORD_MASK) != 0 {
            if let Some(spec) = spec_view {
                ctx.set_attr(node, "data-nve-chart-kind", spec.kind().as_str());
            } else {
                ctx.remove_attr(node, "data-nve-chart-kind");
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::ssr_variants::ssr_style_overrides;
    use nve_backend_web::{WebBackend, WebTableRegistry};
    use nve_charts::{
        AxisFormat, ChartColorSlot, ChartHeatmapCell, ChartReferenceLine, ChartRow, ChartSeries,
        ChartTreemapGroup, ChartTreemapItem,
    };
    use nve_engine::StoreBackend;
    use nve_store::{ChangeSet, Rgba};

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
            },
        );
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
            },
        );
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ChartWebSystem);
        let ssr = web.render_ssr(&store);

        assert!(ssr.html.contains("data-nve-chart-kind=\"line\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-nve-chart-kind=\"treemap\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-nve-chart-kind=\"heatmap\""), "{}", ssr.html);
        assert!(ssr.html.contains("<title>Maturity &lt;Trend&gt;</title>"), "{}", ssr.html);
        assert!(ssr.html.contains("var(--nve-chart-s0)"), "{}", ssr.html);
        assert!(ssr.html.contains("class=\"nve-ch-band\""), "{}", ssr.html);
        assert!(ssr.html.contains("data-flip=\"left\""), "{}", ssr.html);
        assert!(ssr.html.contains("class=\"nve-ch-tile\""), "{}", ssr.html);
        assert!(!ssr.html.contains("<style"), "strict CSP: zero inline <style> in SVG HTML");
        assert!(!ssr.html.contains("fill=\"#"), "Web SVG must use CSS vars, never baked hex");
        assert!(ssr.style_css.contains("--nve-chart-s0:#38bdf8;"), "{}", ssr.style_css);
        assert!(ssr.style_css.contains(".nve-ch{"), "{}", ssr.style_css);

        // Live DOM commit path populates plugin_inner_html and attributes cleanly.
        web.commit(&store, &changes).expect("commit");
        assert!(
            web.renderer()
                .plugin_inner_html(line_n)
                .is_some_and(|s| s.contains("<polyline") && s.contains("nve-ch-band"))
        );
        assert!(
            web.renderer()
                .plugin_attrs(line_n)
                .iter()
                .any(|(k, v)| k == "data-nve-chart-kind" && v == "line")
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
            assert!(decls.contains("--nve-chart-bg:"), "{label}: {decls}");
            assert!(
                !decls.contains(".nve-ch-band") && !decls.contains("opacity"),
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
            },
        );
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ChartWebSystem);
        web.commit(&store, &changes).expect("initial commit");
        let initial_svg = web.renderer().plugin_inner_html(n).expect("initial svg").to_owned();
        assert!(web.renderer().plugin_attrs(n).iter().any(|(k, v)| k == "data-nve-chart-kind" && v == "line"));

        // Palette-only edit must not rebuild `<svg>` innerHTML.
        let mut tx = store.tx();
        tx.edit::<Chart>(n).palette(Some(ChartPalette::DEFAULT_LIGHT));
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

        // Clearing `spec` to `None` removes `data-nve-chart-kind` and clears `inner_html`.
        let mut tx = store.tx();
        tx.edit::<Chart>(n).spec(None);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("clear spec commit");
        assert!(web.renderer().plugin_inner_html(n).is_none());
        assert!(!web.renderer().plugin_attrs(n).iter().any(|(k, _)| k == "data-nve-chart-kind"));
    }
}
