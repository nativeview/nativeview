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
