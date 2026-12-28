use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_select::{SelectIndex, SelectOptionItem, SelectOptions, SelectValue};
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaRole, Display, Layout, TextContent, Visual};

#[test]
fn select_web_renders_native_select_options_placeholder_and_preserves_composite_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let selected_node = tx.create();
    let placeholder_node = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let composite = tx.create();
    let custom_child = tx.create();

    let opts = SelectOptions::new(vec![
        SelectOptionItem::new("us", "United States"),
        SelectOptionItem::new("de", "Germany & <EU>").disabled(true),
        SelectOptionItem::new("jp", "Japan"),
    ]);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex(2),
        placeholder: "Pick country".to_owned(),
        sizing_labels: String::new(),
        disabled: true,
        label: "Country".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, selected_node);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex::NONE,
        placeholder: "Select <one>".to_owned(),
        sizing_labels: String::new(),
        disabled: false,
        label: "Region".to_owned(),
        tint: None,
    }
    .write(&mut tx, placeholder_node);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex(0),
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: "Hidden child".to_owned(),
        tint: None,
    }
    .write(&mut tx, with_hidden);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.edit::<Accessibility>(composite)
        .role(Some(AriaRole::ComboBox))
        .label("Custom select");
    SelectValue {
        options: Some(opts),
        selected_index: SelectIndex(0),
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: "Custom select".to_owned(),
        tint: None,
    }
    .write(&mut tx, composite);
    tx.edit::<TextContent>(custom_child).text("Custom trigger");
    tx.set_children(composite, &[custom_child]);
    tx.set_children(
        NodeId::ROOT,
        &[selected_node, placeholder_node, with_hidden, composite],
    );
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert_eq!(
        ssr.html.matches("<select").count(),
        3,
        "standalone + placeholder + hidden-child selects emit <select>, composite stays <div>: {}",
        ssr.html
    );
    assert!(
        ssr.html
            .contains("<option value=\"\" disabled hidden selected>Select &lt;one&gt;</option>"),
        "{}",
        ssr.html
    );
    assert!(
        ssr.html
            .contains("<option value=\"de\" disabled>Germany &amp; &lt;EU&gt;</option>"),
        "{}",
        ssr.html
    );
    assert!(
        ssr.html.contains("<option value=\"jp\" selected>Japan</option>"),
        "{}",
        ssr.html
    );
    assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-select=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-select-disabled=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Country\""), "{}", ssr.html);
    assert!(ssr.html.contains(">Custom trigger<"), "{}", ssr.html);
    assert!(!ssr.html.contains("style=\""), "tint must live in @layer nv-base: {}", ssr.html);
    assert!(ssr.style_css.contains("--nv-select-tint:#2563eb;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("accent-color:var(--nv-select-tint);"), "{}", ssr.style_css);
    assert_eq!(
        ssr.html.matches("aria-label=\"Custom select\"").count(),
        1,
        "must not duplicate core Accessibility aria-label: {}",
        ssr.html
    );

    // Live commit updates selection, clears disabled, and updates innerHTML options mirror.
    web.commit(&store, &changes).expect("initial commit");
    let mut tx2 = store.tx();
    tx2.edit::<Select>(selected_node)
        .selected_index(SelectIndex::NONE)
        .disabled(false);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("update commit");
    let attrs = web.renderer().plugin_attrs(selected_node);
    assert!(!attrs.iter().any(|(k, _)| k == "disabled"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "data-nv-select-disabled"), "{attrs:?}");
    let inner = web.renderer().plugin_inner_html(selected_node).expect("options innerHTML");
    assert!(
        inner.starts_with("<option value=\"\" disabled hidden selected>Pick country</option>"),
        "{inner}"
    );
}

#[test]
fn select_web_dynamic_visual_child_retag_and_dom_index_mapping() {
    assert_eq!(map_dom_select_index(0, true, 3), None);
    assert_eq!(map_dom_select_index(1, true, 3), Some(Some(0)));
    assert_eq!(map_dom_select_index(3, true, 3), Some(Some(2)));
    assert_eq!(map_dom_select_index(4, true, 3), None);
    assert_eq!(map_dom_select_index(0, false, 3), Some(Some(0)));
    assert_eq!(map_dom_select_index(2, false, 3), Some(Some(2)));
    assert_eq!(map_dom_select_index(3, false, 3), None);
    assert_eq!(map_dom_select_index(-1, false, 3), Some(None));
    assert_eq!(map_dom_select_index(-1, true, 3), Some(None));

    let sys = SelectWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let sel = tx.create();
    SelectValue {
        options: Some(SelectOptions::new(vec![
            SelectOptionItem::new("a", "Alpha"),
            SelectOptionItem::new("b", "Beta"),
        ])),
        selected_index: SelectIndex(1),
        placeholder: "Choose".to_owned(),
        sizing_labels: String::new(),
        disabled: true,
        label: "Letter".to_owned(),
        tint: None,
    }
    .write(&mut tx, sel);
    tx.set_children(NodeId::ROOT, &[sel]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    web.commit(&store, &changes).expect("initial commit");

    assert_eq!(web.renderer().realized(sel).unwrap().tag, "select");
    assert_eq!(sys.active_select_count(), 1);
    assert_eq!(sys.committed_dom_index(sel), Some(1));
    assert!(web.renderer().plugin_inner_html(sel).is_some());

    // Adding a visual child retags `<select>` -> `<div>` and clears options innerHTML.
    let mut tx2 = store.tx();
    let child = tx2.create();
    tx2.edit::<TextContent>(child).text("trigger");
    tx2.set_children(sel, &[child]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("add visual child");

    assert_eq!(web.renderer().realized(sel).unwrap().tag, "div");
    assert_eq!(sys.active_select_count(), 0);
    assert!(web.renderer().plugin_inner_html(sel).is_none());
    let as_div = web.renderer().plugin_attrs(sel);
    assert!(!as_div.iter().any(|(k, _)| k == "disabled"), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "role" && v == "combobox"), "{as_div:?}");

    // Removing the visual child retags `<div>` -> `<select>` and restores options.
    let mut tx3 = store.tx();
    tx3.set_children(sel, &[]);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("remove visual child");

    assert_eq!(web.renderer().realized(sel).unwrap().tag, "select");
    assert_eq!(sys.active_select_count(), 1);
    assert!(web.renderer().plugin_inner_html(sel).is_some());

    // Detaching `Select` removes node from `committed_states`.
    let mut tx4 = store.tx();
    tx4.detach::<Select>(sel);
    let mut changes4 = ChangeSet::default();
    tx4.commit_into(&mut changes4);
    web.commit(&store, &changes4).expect("detach select");
    assert_eq!(sys.active_select_count(), 0);
}

#[test]
fn select_web_retag_guard_non_option_commit_and_hidden_child_hydration() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let standalone = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let composite = tx.create();
    let visual_child = tx.create();

    let opts = SelectOptions::new(vec![
        SelectOptionItem::new("a", "Alpha"),
        SelectOptionItem::new("b", "Beta"),
    ]);
    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex(0),
        placeholder: "Pick".to_owned(),
        sizing_labels: String::new(),
        disabled: false,
        label: "Standalone".to_owned(),
        tint: None,
    }
    .write(&mut tx, standalone);

    SelectValue {
        options: Some(opts.clone()),
        selected_index: SelectIndex(1),
        placeholder: "Pick".to_owned(),
        sizing_labels: String::new(),
        disabled: false,
        label: "Hidden".to_owned(),
        tint: None,
    }
    .write(&mut tx, with_hidden);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    SelectValue {
        options: Some(opts),
        selected_index: SelectIndex(0),
        placeholder: String::new(),
        sizing_labels: String::new(),
        disabled: false,
        label: "Composite".to_owned(),
        tint: None,
    }
    .write(&mut tx, composite);
    tx.edit::<TextContent>(visual_child).text("trigger");
    tx.set_children(composite, &[visual_child]);

    tx.set_children(NodeId::ROOT, &[standalone, with_hidden, composite]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    // Retag guard rejects non-<select> tags and composite selects with visual children.
    assert!(should_sync_retagged_select(&store, standalone, "select"));
    assert!(should_sync_retagged_select(&store, standalone, "SELECT"));
    assert!(should_sync_retagged_select(&store, with_hidden, "select"));
    assert!(!should_sync_retagged_select(&store, standalone, "div"));
    assert!(!should_sync_retagged_select(&store, composite, "select"));
    assert!(!should_sync_retagged_select(&store, composite, "div"));

    // SSR + native hydration of standalone `<select>` with a `Display::None` child must be clean.
    let mut ssr_web = WebBackend::new();
    register(ssr_web.table_registry_mut());
    let ssr = ssr_web.render_ssr(&store);
    let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
    register(hydrated.table_registry_mut());
    hydrated.commit(&store, &changes).expect("hydrate commit");
    let report = hydrated.hydration_report();
    assert!(
        report.is_clean(),
        "standalone <select> with Display::None child must hydrate cleanly: {report:?}"
    );

    // Non-option commit (e.g. toggling disabled) keeps innerHTML mirror intact.
    let before = hydrated
        .renderer()
        .plugin_inner_html(standalone)
        .expect("options innerHTML")
        .to_owned();
    let mut tx2 = store.tx();
    tx2.edit::<Select>(standalone).disabled(true);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    hydrated.commit(&store, &changes2).expect("disabled commit");
    assert_eq!(hydrated.renderer().plugin_inner_html(standalone), Some(before.as_str()));
}

#[test]
fn select_base_layer_diffs_polarities_and_preserves_compact_hydration() {
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let styled = tx.create();
    tx.edit::<Select>(styled).disabled(true);
    tx.edit::<Layout>(styled)
        .width(Length::points(220.0))
        .height(Length::points(42.0));
    tx.edit::<Visual>(styled).opacity(0.8);
    tx.set_children(NodeId::ROOT, &[styled]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    let base_pos = ssr
        .style_css
        .find("@layer nv-base{.nv-select{")
        .unwrap_or_else(|| panic!("expected @layer nv-base select rule in: {}", ssr.style_css));
    let struct_pos = ssr
        .style_css
        .find("@layer nv-s{")
        .unwrap_or_else(|| panic!("expected @layer nv-s user rules in: {}", ssr.style_css));
    assert!(base_pos < struct_pos, "nv-base must precede nv-s: {}", ssr.style_css);
    let base_slice = &ssr.style_css[base_pos..struct_pos];
    assert!(base_slice.contains(".nv-select-dis{cursor:not-allowed;opacity:0.5;}"), "{base_slice}");
    assert!(ssr.style_css[struct_pos..].contains("width:220px;height:42px;"));

    let make = |tint: Option<Rgba>| {
        let mut s = NodeStore::new();
        let mut t = s.tx();
        let n = t.create();
        t.set_children(NodeId::ROOT, &[n]);
        t.edit::<Select>(n).tint(tint);
        t.commit_into(&mut ChangeSet::default());
        s
    };
    let dark = make(Some(Rgba::rgb(96, 165, 250)));
    let light = make(Some(Rgba::rgb(37, 99, 235)));
    let mut reg = WebTableRegistry::new();
    register(&mut reg);
    let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
    assert_eq!(overrides.len(), 1, "{overrides:?}");
    let expected_prefix = match CssClassNaming::default() {
        CssClassNaming::Readable => ".nv-slc-",
        CssClassNaming::Compact => "._p",
    };
    assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
    assert_eq!(overrides[0].declarations, "--nv-select-tint:#2563eb;");

    // Compact SSR + hydration seed must preserve Compact naming.
    let mut compact_web = WebBackend::new();
    compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(compact_web.table_registry_mut());
    let tinted_compact = compact_web.render_ssr(&dark);
    let mut cache = StyleSheetCache::new();
    cache.seed_ssr_hashes(tinted_compact.rule_hashes.iter().map(String::as_str));
    assert_eq!(
        cache.class_naming(),
        CssClassNaming::Compact,
        "{:?}",
        tinted_compact.rule_hashes
    );
}
