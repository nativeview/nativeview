use super::*;
use nativeview_backend_web::ssr_variants::ssr_style_overrides;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_charts::{
    AxisFormat, ChartColorSlot, ChartHeatmapCell, ChartReferenceLine, ChartValue, ChartSeries,
    ChartTreemapGroup, ChartTreemapItem,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Rgba};

fn sample_line_spec() -> ChartSpec {
    ChartSpec::line()
        .show_legend(true)
        .show_crosshair(true)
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

    ChartValue {
        spec: Some(sample_line_spec()),
        palette: Some(ChartPalette::DEFAULT_DARK),
        title: "Maturity <Trend>".to_owned(),
        aria_label: "Maturity trend chart".to_owned(),
        ..Default::default()
    }.write(&mut tx, line_n);
    ChartValue {
        spec: Some(ChartSpec::treemap().treemap_group(
            ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
                ChartTreemapItem::new("store", 100.0, ChartColorSlot::Series1).detail("L2"),
                ChartTreemapItem::new("proto", 30.0, ChartColorSlot::Series2).hatched(true),
            ]),
        )),
        palette: Some(ChartPalette::DEFAULT_DARK),
        title: "Surface Map".to_owned(),
        aria_label: "Treemap".to_owned(),
        selected_group: Some(0),
        selected_item: Some(0),
        ..Default::default()
    }.write(&mut tx, tree_n);
    tx.edit::<Chart>(tree_n).listen(ChartEvent::Select);
    ChartValue {
        spec: Some(ChartSpec::heatmap()
            .x_labels(["Web", "Skia"])
            .y_labels(["Charts"])
            .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
            .heatmap_cell(ChartHeatmapCell::new(0, 1, 2.0, ChartColorSlot::Series1).label("L2"))),
        palette: Some(ChartPalette::DEFAULT_DARK),
        title: "Matrix".to_owned(),
        aria_label: "Coverage matrix".to_owned(),
        ..Default::default()
    }.write(&mut tx, heat_n);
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

    // Explicitly disabling crosshairs omits `.nv-ch-band` even with no hover listener.
    let mut no_xh_store = NodeStore::new();
    let mut tx2 = no_xh_store.tx();
    let plain_n = tx2.create();
    tx2.set_children(NodeId::ROOT, &[plain_n]);
    ChartValue {
        spec: Some(sample_line_spec().show_crosshair(false)),
        palette: Some(ChartPalette::DEFAULT_DARK),
        title: "Plain".to_owned(),
        ..Default::default()
    }
    .write(&mut tx2, plain_n);
    let mut c2 = ChangeSet::default();
    tx2.commit_into(&mut c2);
    let ssr2 = web.render_ssr(&no_xh_store);
    assert!(!ssr2.html.contains("class=\"nv-ch-band\""), "{}", ssr2.html);
}

#[test]
fn chart_web_diffs_cleanly_across_all_four_polarities() {
    let make = |palette: ChartPalette| {
        let mut s = NodeStore::new();
        let mut tx = s.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        ChartValue {
            spec: Some(sample_line_spec()),
            palette: Some(palette),
            title: "Trend".to_owned(),
            aria_label: "Trend".to_owned(),
            ..Default::default()
        }.write(&mut tx, n);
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
    ChartValue {
        spec: Some(sample_line_spec()),
        palette: Some(ChartPalette::DEFAULT_DARK),
        title: "Latency".to_owned(),
        aria_label: "Latency".to_owned(),
        ..Default::default()
    }.write(&mut tx, n);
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
    ChartValue {
        spec: Some(ChartSpec::heatmap()
            .x_labels(["Web", "Skia"])
            .y_labels(["Charts"])
            .heatmap_cell(ChartHeatmapCell::new(0, 0, 2.0, ChartColorSlot::Series1).label("L2"))
            .heatmap_cell(ChartHeatmapCell::new(0, 1, 2.0, ChartColorSlot::Series1).label("L2"))),
        palette: Some(ChartPalette::DEFAULT_DARK),
        title: "Matrix".to_owned(),
        aria_label: "Matrix".to_owned(),
        selected_group: Some(0),
        selected_item: Some(0),
        ..Default::default()
    }.write(&mut tx, hm);
    tx.edit::<Chart>(hm).listen(ChartEvent::Select);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(ChartWebSystem);
    web.commit(&store, &changes).expect("initial commit");
    let svg0 = web.renderer().plugin_inner_html(hm).expect("initial svg");
    assert!(svg0.contains("aria-label=\"Charts · Web — L2\""), "{svg0}");
    let tag0 = svg0
        .split("<g ")
        .find(|s| s.contains("data-nv-chart-group=\"0\" data-nv-chart-item=\"0\""))
        .and_then(|s| s.split('>').next())
        .expect("cell (0,0) opening tag");
    assert!(tag0.contains("role=\"button\" aria-pressed=\"true\""), "{tag0}");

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
    let tag1 = svg1
        .split("<g ")
        .find(|s| s.contains("data-nv-chart-group=\"0\" data-nv-chart-item=\"1\""))
        .and_then(|s| s.split('>').next())
        .expect("cell (0,1) opening tag");
    assert!(tag1.contains("role=\"button\" aria-pressed=\"true\""), "{tag1}");
}

fn plugin_attr<'a>(w: &'a WebBackend, node: NodeId, name: &str) -> Option<&'a str> {
    w.renderer()
        .plugin_attrs(node)
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

#[test]
fn controlled_hover_mirror_clears_across_fast_path_and_full_svg_rebuild() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ch = tx.create();
    tx.set_children(NodeId::ROOT, &[ch]);
    ChartValue {
        spec: Some(sample_line_spec()),
        palette: Some(ChartPalette::DEFAULT_DARK),
        title: "Latency".to_owned(),
        aria_label: "Latency".to_owned(),
        ..Default::default()
    }
    .write(&mut tx, ch);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(ChartWebSystem);
    web.commit(&store, &changes).expect("initial commit");
    assert_eq!(plugin_attr(&web, ch, "data-nv-band-ctrl"), None);

    // Hover-only update records `data-nv-band-ctrl` in the backend mirror (`SVG_DIRTY_MASK == 0`).
    let mut tx = store.tx();
    tx.edit::<Chart>(ch).hovered_group(Some(0)).hovered_item(Some(1));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    let dirty = changes
        .table(Chart::slot())
        .and_then(|tc| tc.iter().find(|&(id, _)| id == ch))
        .map(|(_, mask)| mask)
        .expect("dirty chart row");
    assert_ne!(dirty & HOVERED_WORD_MASK, 0);
    assert_eq!(dirty & SVG_DIRTY_MASK, 0);
    web.commit(&store, &changes).expect("hover commit");
    assert_eq!(plugin_attr(&web, ch, "data-nv-band-ctrl"), Some("1"));

    // Full SVG rebuild clearing hover removes `data-nv-band-ctrl` cleanly from the mirror.
    let updated_spec = sample_line_spec().x_labels(["X0", "X1", "X2", "X3"]);
    let mut tx = store.tx();
    tx.edit::<Chart>(ch)
        .spec(Some(&updated_spec))
        .hovered_group(None)
        .hovered_item(None);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).expect("rebuild clearing hover");
    assert_eq!(
        plugin_attr(&web, ch, "data-nv-band-ctrl"),
        None,
        "full SVG rebuild clearing hover must remove data-nv-band-ctrl from the mirror"
    );
    let svg = web.renderer().plugin_inner_html(ch).expect("rebuilt svg");
    assert!(!svg.contains("data-hovered=\"true\""), "{svg}");

    // `Some(spec) -> None -> Some(spec)` with unchanged controlled hover restores `data-nv-band-ctrl`
    // even when only `SPEC_WORD_MASK` dirties on restore of an already-interned spec.
    let mut tx = store.tx();
    tx.edit::<Chart>(ch).hovered_group(Some(0)).hovered_item(Some(2));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).expect("set controlled hover 2");
    assert_eq!(plugin_attr(&web, ch, "data-nv-band-ctrl"), Some("2"));

    let mut tx = store.tx();
    tx.edit::<Chart>(ch).spec(None);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).expect("clear spec");
    assert_eq!(plugin_attr(&web, ch, "data-nv-band-ctrl"), None);

    let mut tx = store.tx();
    tx.edit::<Chart>(ch).spec(Some(&updated_spec));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).expect("restore interned spec with unchanged hover");
    assert_eq!(
        plugin_attr(&web, ch, "data-nv-band-ctrl"),
        Some("2"),
        "restoring spec must re-sync unchanged controlled hover attribute in mirror"
    );
}
