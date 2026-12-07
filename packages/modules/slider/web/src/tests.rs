use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaOrientation, AriaRole, Display, Layout, TextContent, Visual};

#[test]
fn slider_web_renders_native_range_standalone_and_preserves_composite_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let horiz = tx.create();
    let vert = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let composite = tx.create();
    let thumb_child = tx.create();

    tx.edit::<Slider>(horiz)
        .value(45.0)
        .min(0.0)
        .max(100.0)
        .step(5.0)
        .disabled(true)
        .label("Volume")
        .tint(Some(Rgba::rgb(37, 99, 235)));

    tx.edit::<Slider>(vert)
        .value(0.5)
        .min(0.0)
        .max(1.0)
        .step(0.0)
        .vertical(true)
        .label("Gain");

    tx.edit::<Slider>(with_hidden).value(20.0).label("Hidden");
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.edit::<Accessibility>(composite)
        .role(Some(AriaRole::Slider))
        .orientation(Some(AriaOrientation::Horizontal))
        .label("Custom slider");
    tx.edit::<Slider>(composite).value(60.0).label("Custom slider");
    tx.edit::<TextContent>(thumb_child).text("thumb");
    tx.set_children(composite, &[thumb_child]);
    tx.set_children(NodeId::ROOT, &[horiz, vert, with_hidden, composite]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert_eq!(
        ssr.html.matches("<input").count(),
        3,
        "standalone + vertical + hidden-child sliders emit <input>, composite stays <div>: {}",
        ssr.html
    );
    assert!(ssr.html.contains("type=\"range\""), "{}", ssr.html);
    assert!(ssr.html.contains("min=\"0\" max=\"100\" step=\"5\" value=\"45\""), "{}", ssr.html);
    assert!(ssr.html.contains("min=\"0\" max=\"1\" step=\"any\" value=\"0.5\""), "{}", ssr.html);
    assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
    assert!(ssr.html.contains("aria-orientation=\"vertical\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Volume\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider-vertical=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains(">thumb<"), "composite slider children preserved: {}", ssr.html);
    assert!(!ssr.html.contains("style=\""), "tint must live in @layer nv-base: {}", ssr.html);
    assert!(ssr.style_css.contains("--nv-slider-tint:#2563eb;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("accent-color:var(--nv-slider-tint);"), "{}", ssr.style_css);
    assert_eq!(ssr.html.matches("aria-label=\"Custom slider\"").count(), 1, "{}", ssr.html);

    // Live commit updates value, step, orientation, and clears disabled cleanly.
    web.commit(&store, &changes).expect("initial commit");
    let mut tx2 = store.tx();
    tx2.edit::<Slider>(horiz)
        .value(75.0)
        .step(0.0)
        .disabled(false)
        .vertical(true);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("update commit");
    let attrs = web.renderer().plugin_attrs(horiz);
    assert!(attrs.iter().any(|(k, v)| k == "value" && v == "75"), "{attrs:?}");
    assert!(attrs.iter().any(|(k, v)| k == "step" && v == "any"), "{attrs:?}");
    assert!(attrs.iter().any(|(k, v)| k == "aria-orientation" && v == "vertical"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "disabled"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "aria-disabled"), "{attrs:?}");
}

#[test]
fn slider_web_dynamic_visual_child_retag_strips_and_restores_range_attrs() {
    let sys = SliderWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let sl = tx.create();
    tx.edit::<Slider>(sl)
        .value(30.0)
        .min(0.0)
        .max(100.0)
        .step(10.0)
        .disabled(true)
        .label("Brightness");
    tx.set_children(NodeId::ROOT, &[sl]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    web.commit(&store, &changes).expect("initial commit");

    assert_eq!(web.renderer().realized(sl).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let initial = web.renderer().plugin_attrs(sl);
    assert!(initial.iter().any(|(k, v)| k == "type" && v == "range"), "{initial:?}");
    assert!(initial.iter().any(|(k, v)| k == "value" && v == "30"), "{initial:?}");
    assert!(initial.iter().any(|(k, _)| k == "disabled"), "{initial:?}");

    // Adding a visual child retags `<input>` -> `<div>` and strips input-only attrs.
    let mut tx2 = store.tx();
    let child = tx2.create();
    tx2.edit::<TextContent>(child).text("track");
    tx2.set_children(sl, &[child]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("add visual child");

    assert_eq!(web.renderer().realized(sl).unwrap().tag, "div");
    assert_eq!(sys.active_input_count(), 0);
    let as_div = web.renderer().plugin_attrs(sl);
    assert!(!as_div.iter().any(|(k, _)| k == "type"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "min"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "max"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "step"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "value"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "disabled"), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "role" && v == "slider"), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "aria-valuenow" && v == "30"), "{as_div:?}");

    // Removing the visual child retags `<div>` -> `<input>` and restores range attrs.
    let mut tx3 = store.tx();
    tx3.set_children(sl, &[]);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("remove visual child");

    assert_eq!(web.renderer().realized(sl).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let back = web.renderer().plugin_attrs(sl);
    assert!(back.iter().any(|(k, v)| k == "type" && v == "range"), "{back:?}");
    assert!(back.iter().any(|(k, v)| k == "value" && v == "30"), "{back:?}");
    assert!(back.iter().any(|(k, _)| k == "disabled"), "{back:?}");

    // Detaching `Slider` removes node from `active_inputs`.
    let mut tx4 = store.tx();
    tx4.detach::<Slider>(sl);
    let mut changes4 = ChangeSet::default();
    tx4.commit_into(&mut changes4);
    web.commit(&store, &changes4).expect("detach slider");
    assert_eq!(sys.active_input_count(), 0);
}

#[test]
fn slider_base_layer_diffs_polarities_and_preserves_compact_hydration() {
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let styled = tx.create();
    tx.edit::<Slider>(styled)
        .value(50.0)
        .vertical(true)
        .disabled(true);
    tx.edit::<Layout>(styled)
        .width(Length::points(36.0))
        .height(Length::points(220.0));
    tx.edit::<Visual>(styled).opacity(0.8);
    tx.set_children(NodeId::ROOT, &[styled]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    let base_pos = ssr
        .style_css
        .find("@layer nv-base{.nv-slider{")
        .unwrap_or_else(|| panic!("expected @layer nv-base slider rule in: {}", ssr.style_css));
    let struct_pos = ssr
        .style_css
        .find("@layer nv-s{")
        .unwrap_or_else(|| panic!("expected @layer nv-s user rules in: {}", ssr.style_css));
    assert!(base_pos < struct_pos, "nv-base must precede nv-s: {}", ssr.style_css);
    let base_slice = &ssr.style_css[base_pos..struct_pos];
    assert!(base_slice.contains(".nv-slider-v{"), "{base_slice}");
    assert!(base_slice.contains(".nv-slider-dis{cursor:not-allowed;opacity:0.5;}"), "{base_slice}");
    assert!(ssr.style_css[struct_pos..].contains("width:36px;height:220px;"));

    // Polarity diffing: hashed `@layer nv-base` tint rules diff cleanly across dark/light themes.
    let make = |tint: Option<Rgba>| {
        let mut s = NodeStore::new();
        let mut t = s.tx();
        let n = t.create();
        t.set_children(NodeId::ROOT, &[n]);
        t.edit::<Slider>(n).value(50.0).tint(tint);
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
        CssClassNaming::Readable => ".nv-sl-",
        CssClassNaming::Compact => "._p",
    };
    assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
    assert_eq!(overrides[0].declarations, "--nv-slider-tint:#2563eb;");

    // Compact SSR + hydration seed must NOT flip Compact naming to Readable.
    let mut compact_web = WebBackend::new();
    compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(compact_web.table_registry_mut());
    let tinted_compact = compact_web.render_ssr(&dark);
    let mut cache = StyleSheetCache::new();
    cache.seed_ssr_hashes(tinted_compact.rule_hashes.iter().map(String::as_str));
    assert_eq!(cache.class_naming(), CssClassNaming::Compact, "{:?}", tinted_compact.rule_hashes);

    let mut bare_store = NodeStore::new();
    let mut btx = bare_store.tx();
    let bare = btx.create();
    btx.edit::<Slider>(bare)
        .value(50.0)
        .vertical(true)
        .disabled(true);
    btx.set_children(NodeId::ROOT, &[bare]);
    btx.commit_into(&mut ChangeSet::default());

    let mut bare_compact_web = WebBackend::new();
    bare_compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(bare_compact_web.table_registry_mut());
    let bare_compact = bare_compact_web.render_ssr(&bare_store);
    assert_eq!(
        bare_compact.rule_hashes,
        vec![
            SLIDER_BASE_CLASS.to_owned(),
            SLIDER_VERTICAL_CLASS.to_owned(),
            SLIDER_DISABLED_CLASS.to_owned(),
        ]
    );
    let mut cache2 = StyleSheetCache::new();
    cache2.seed_ssr_hashes(
        bare_compact
            .rule_hashes
            .iter()
            .map(String::as_str)
            .chain(core::iter::once("_n123456")),
    );
    assert_eq!(
        cache2.class_naming(),
        CssClassNaming::Compact,
        "static nv-slider / nv-slider-h / nv-slider-v / nv-slider-dis classes must never flip Compact hydration"
    );

    // Horizontal standalone slider uses mutually exclusive `.nv-slider-h` (not `.nv-slider-v`)
    // and preserves Compact hydration inference.
    let mut horiz_store = NodeStore::new();
    let mut htx = horiz_store.tx();
    let h_node = htx.create();
    htx.edit::<Slider>(h_node).value(40.0).vertical(false);
    htx.set_children(NodeId::ROOT, &[h_node]);
    htx.commit_into(&mut ChangeSet::default());

    let mut h_compact_web = WebBackend::new();
    h_compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(h_compact_web.table_registry_mut());
    let h_compact = h_compact_web.render_ssr(&horiz_store);
    assert_eq!(
        h_compact.rule_hashes,
        vec![SLIDER_BASE_CLASS.to_owned(), SLIDER_HORIZONTAL_CLASS.to_owned()]
    );
    let mut cache3 = StyleSheetCache::new();
    cache3.seed_ssr_hashes(
        h_compact
            .rule_hashes
            .iter()
            .map(String::as_str)
            .chain(core::iter::once("_n123456")),
    );
    assert_eq!(cache3.class_naming(), CssClassNaming::Compact);
}

#[test]
fn slider_web_handles_non_dividing_step_effective_disabled_committed_value_and_keydown_guard() {
    for k in ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"] {
        assert!(should_prevent_slider_key(k, false, false, false, false), "{k}");
        assert!(!should_prevent_slider_key(k, true, false, false, false), "meta+{k}");
        assert!(!should_prevent_slider_key(k, false, false, false, true), "composing+{k}");
    }
    assert!(!should_prevent_slider_key("Enter", false, false, false, false));
    assert!(!should_prevent_slider_key("Tab", false, false, false, false));

    let sys = SliderWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let non_div = tx.create();
    let div_ok = tx.create();
    tx.edit::<Slider>(non_div)
        .value(9.0)
        .min(0.0)
        .max(10.0)
        .step(3.0);
    tx.edit::<Interaction>(non_div).disabled(true);

    tx.edit::<Slider>(div_ok)
        .value(5.0)
        .min(0.0)
        .max(10.0)
        .step(2.5);
    tx.set_children(NodeId::ROOT, &[non_div, div_ok]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("min=\"0\" max=\"10\" step=\"any\" value=\"9\""), "{}", ssr.html);
    assert!(ssr.html.contains("min=\"0\" max=\"10\" step=\"2.5\" value=\"5\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider-disabled=\"true\""), "{}", ssr.html);

    web.commit(&store, &changes).expect("commit");
    assert_eq!(sys.committed_value(non_div).as_deref(), Some("9"));
    assert_eq!(sys.committed_value(div_ok).as_deref(), Some("5"));
    assert!(web
        .renderer()
        .plugin_attrs(non_div)
        .iter()
        .any(|(k, v)| k == "data-nv-slider-disabled" && v == "true"));

    // Updating value updates committed tracking and clearing Interaction::disabled clears data attr.
    let mut tx2 = store.tx();
    tx2.edit::<Slider>(non_div).value(10.0);
    tx2.edit::<Interaction>(non_div).disabled(false);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("update");
    assert_eq!(sys.committed_value(non_div).as_deref(), Some("10"));
    assert!(!web
        .renderer()
        .plugin_attrs(non_div)
        .iter()
        .any(|(k, _)| k == "data-nv-slider-disabled"));
}
