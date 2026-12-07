use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_date_picker::DatePickerValue;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaRole, Display, Layout, TextContent, Visual};

#[test]
fn date_picker_web_renders_native_date_input_and_preserves_composite_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let bounded = tx.create();
    let unset = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let composite = tx.create();
    let trigger_child = tx.create();

    DatePickerValue {
        value: 20261207,
        min: 20260101,
        max: 20261231,
        disabled: true,
        placeholder: "YYYY-MM-DD".to_owned(),
        label: "Start date".to_owned(),
        tint: Some(Rgba::rgb(37, 99, 235)),
    }
    .write(&mut tx, bounded);

    DatePickerValue {
        value: DATE_NONE,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: false,
        placeholder: "Pick a date".to_owned(),
        label: "Optional date".to_owned(),
        tint: None,
    }
    .write(&mut tx, unset);

    DatePickerValue {
        value: 20260615,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: false,
        placeholder: String::new(),
        label: "Hidden child".to_owned(),
        tint: None,
    }
    .write(&mut tx, with_hidden);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.edit::<Accessibility>(composite)
        .role(Some(AriaRole::Button))
        .label("Custom picker");
    DatePickerValue {
        value: 20260615,
        min: DATE_NONE,
        max: DATE_NONE,
        disabled: false,
        placeholder: String::new(),
        label: "Custom picker".to_owned(),
        tint: None,
    }
    .write(&mut tx, composite);
    tx.edit::<TextContent>(trigger_child).text("Custom trigger");
    tx.set_children(composite, &[trigger_child]);
    tx.set_children(NodeId::ROOT, &[bounded, unset, with_hidden, composite]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert_eq!(
        ssr.html.matches("<input").count(),
        3,
        "standalone + unset + hidden-child date pickers emit <input>, composite stays <div>: {}",
        ssr.html
    );
    assert!(ssr.html.contains("type=\"date\""), "{}", ssr.html);
    assert!(
        ssr.html
            .contains("value=\"2026-12-07\" min=\"2026-01-01\" max=\"2026-12-31\""),
        "{}",
        ssr.html
    );
    assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-date-picker=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-date-picker-disabled=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Start date\""), "{}", ssr.html);
    assert!(ssr.html.contains(">Custom trigger<"), "{}", ssr.html);
    assert!(!ssr.html.contains("style=\""), "tint must live in @layer nv-base: {}", ssr.html);
    assert!(ssr.style_css.contains("--nv-date-picker-tint:#2563eb;"), "{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("accent-color:var(--nv-date-picker-tint);"),
        "{}",
        ssr.style_css
    );
    assert_eq!(ssr.html.matches("aria-label=\"Custom picker\"").count(), 1, "{}", ssr.html);

    // Live commit clears value -> removes `value` attr and clears disabled cleanly.
    web.commit(&store, &changes).expect("initial commit");
    let mut tx2 = store.tx();
    tx2.edit::<DatePicker>(bounded)
        .value(DATE_NONE)
        .min(DATE_NONE)
        .max(DATE_NONE)
        .disabled(false);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("clear commit");
    let attrs = web.renderer().plugin_attrs(bounded);
    assert!(!attrs.iter().any(|(k, _)| k == "value"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "min"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "max"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "disabled"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "data-nv-date-picker-disabled"), "{attrs:?}");
}

#[test]
fn date_picker_web_dynamic_visual_child_retag_and_dom_parse() {
    assert_eq!(parse_dom_date_change("", 20260101, 20261231), Some(DATE_NONE));
    assert_eq!(
        parse_dom_date_change("2025-05-01", 20260101, 20261231),
        Some(20260101)
    );
    assert_eq!(
        parse_dom_date_change("2027-05-01", 20260101, 20261231),
        Some(20261231)
    );
    assert_eq!(
        parse_dom_date_change("2026-06-15", 20261231, 20260101),
        Some(20260615)
    );
    assert_eq!(parse_dom_date_change("2026-02-30", DATE_NONE, DATE_NONE), None);

    let sys = DatePickerWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let dp = tx.create();
    DatePickerValue {
        value: 20260704,
        min: 20260101,
        max: 20261231,
        disabled: true,
        placeholder: String::new(),
        label: "Holiday".to_owned(),
        tint: None,
    }
    .write(&mut tx, dp);
    tx.set_children(NodeId::ROOT, &[dp]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    web.commit(&store, &changes).expect("initial commit");

    assert_eq!(web.renderer().realized(dp).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    assert_eq!(sys.committed_value(dp).as_deref(), Some("2026-07-04"));

    // Adding a visual child retags `<input>` -> `<div>` and strips date input attrs.
    let mut tx2 = store.tx();
    let child = tx2.create();
    tx2.edit::<TextContent>(child).text("cal");
    tx2.set_children(dp, &[child]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("add visual child");

    assert_eq!(web.renderer().realized(dp).unwrap().tag, "div");
    assert_eq!(sys.active_input_count(), 0);
    let as_div = web.renderer().plugin_attrs(dp);
    assert!(!as_div.iter().any(|(k, _)| matches!(k.as_str(), "type" | "value" | "min" | "max" | "disabled")), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "role" && v == "group"), "{as_div:?}");

    // Removing the visual child retags `<div>` -> `<input>` and restores date attrs.
    let mut tx3 = store.tx();
    tx3.set_children(dp, &[]);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("remove visual child");

    assert_eq!(web.renderer().realized(dp).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let back = web.renderer().plugin_attrs(dp);
    assert!(back.iter().any(|(k, v)| k == "type" && v == "date"), "{back:?}");
    assert!(back.iter().any(|(k, v)| k == "value" && v == "2026-07-04"), "{back:?}");

    // Detaching `DatePicker` removes node from `committed_states`.
    let mut tx4 = store.tx();
    tx4.detach::<DatePicker>(dp);
    let mut changes4 = ChangeSet::default();
    tx4.commit_into(&mut changes4);
    web.commit(&store, &changes4).expect("detach date picker");
    assert_eq!(sys.active_input_count(), 0);

    // Retag guard rejects non-<input> tags and composite date pickers with visual children.
    let mut store2 = NodeStore::new();
    let mut tx5 = store2.tx();
    let standalone = tx5.create();
    let composite = tx5.create();
    let vis_child = tx5.create();
    tx5.edit::<DatePicker>(standalone).value(20261207);
    tx5.edit::<DatePicker>(composite).value(20261207);
    tx5.edit::<TextContent>(vis_child).text("c");
    tx5.set_children(composite, &[vis_child]);
    tx5.set_children(NodeId::ROOT, &[standalone, composite]);
    tx5.commit_into(&mut ChangeSet::default());
    assert!(should_sync_retagged_date_picker(&store2, standalone, "input"));
    assert!(should_sync_retagged_date_picker(&store2, standalone, "INPUT"));
    assert!(!should_sync_retagged_date_picker(&store2, standalone, "div"));
    assert!(!should_sync_retagged_date_picker(&store2, composite, "input"));
    assert!(!should_sync_retagged_date_picker(&store2, composite, "div"));

    // Standalone `<input type="date">` with a `Display::None` child must hydrate cleanly.
    let mut store3 = NodeStore::new();
    let mut tx6 = store3.tx();
    let dp_hid = tx6.create();
    let hid = tx6.create();
    tx6.edit::<DatePicker>(dp_hid).value(20261207);
    tx6.edit::<Layout>(hid).display(Display::None);
    tx6.set_children(dp_hid, &[hid]);
    tx6.set_children(NodeId::ROOT, &[dp_hid]);
    let mut ch6 = ChangeSet::default();
    tx6.commit_into(&mut ch6);
    let mut ssr_web = WebBackend::new();
    register(ssr_web.table_registry_mut());
    let ssr = ssr_web.render_ssr(&store3);
    let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
    register(hydrated.table_registry_mut());
    hydrated.commit(&store3, &ch6).expect("hydrate date picker commit");
    assert!(
        hydrated.hydration_report().is_clean(),
        "standalone <input type=\"date\"> with Display::None child must hydrate cleanly: {:?}",
        hydrated.hydration_report()
    );
}

#[test]
fn date_picker_base_layer_diffs_polarities_and_preserves_compact_hydration() {
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let styled = tx.create();
    tx.edit::<DatePicker>(styled).value(20261207).disabled(true);
    tx.edit::<Layout>(styled)
        .width(Length::points(200.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(styled).opacity(0.8);
    tx.set_children(NodeId::ROOT, &[styled]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    let base_pos = ssr
        .style_css
        .find("@layer nv-base{.nv-date-picker{")
        .unwrap_or_else(|| panic!("expected @layer nv-base date-picker rule in: {}", ssr.style_css));
    let struct_pos = ssr
        .style_css
        .find("@layer nv-s{")
        .unwrap_or_else(|| panic!("expected @layer nv-s user rules in: {}", ssr.style_css));
    assert!(base_pos < struct_pos, "nv-base must precede nv-s: {}", ssr.style_css);
    let base_slice = &ssr.style_css[base_pos..struct_pos];
    assert!(
        base_slice.contains(".nv-date-picker-dis{cursor:not-allowed;opacity:0.5;}"),
        "{base_slice}"
    );
    assert!(ssr.style_css[struct_pos..].contains("width:200px;height:40px;"));

    let make = |tint: Option<Rgba>| {
        let mut s = NodeStore::new();
        let mut t = s.tx();
        let n = t.create();
        t.set_children(NodeId::ROOT, &[n]);
        t.edit::<DatePicker>(n).value(20261207).tint(tint);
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
        CssClassNaming::Readable => ".nv-dp-",
        CssClassNaming::Compact => "._p",
    };
    assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
    assert_eq!(overrides[0].declarations, "--nv-date-picker-tint:#2563eb;");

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
