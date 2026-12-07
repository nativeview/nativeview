use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaRole, AriaTriState, Display, Layout, TextContent, Visual};

#[test]
fn toggle_web_renders_native_input_standalone_and_preserves_composite_switch_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let standalone = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let switch_node = tx.create();
    let thumb_child = tx.create();

    tx.edit::<Toggle>(standalone)
        .checked(true)
        .disabled(true)
        .label("Wi-Fi")
        .tint(Some(Rgba::rgb(52, 199, 89)));

    // Display::None child still qualifies as standalone `<input type="checkbox">`.
    tx.edit::<Toggle>(with_hidden).checked(false).label("Bluetooth");
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    // Emulate `nativeview-ui::Switch` attaching `Accessibility` + visual child + `Toggle`.
    tx.edit::<Accessibility>(switch_node)
        .role(Some(AriaRole::Switch))
        .checked(Some(AriaTriState::False))
        .label("Dark mode");
    tx.edit::<Toggle>(switch_node)
        .checked(false)
        .disabled(false)
        .label("Dark mode");
    tx.edit::<TextContent>(thumb_child).text("thumb");
    tx.set_children(switch_node, &[thumb_child]);
    tx.set_children(NodeId::ROOT, &[standalone, with_hidden, switch_node]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert!(ssr.html.contains("<input"), "standalone toggle must emit <input>: {}", ssr.html);
    assert!(ssr.html.contains("type=\"checkbox\""), "{}", ssr.html);
    assert!(ssr.html.contains("role=\"switch\""), "{}", ssr.html);
    assert!(ssr.html.contains(" checked"), "{}", ssr.html);
    assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
    assert!(ssr.html.contains("aria-checked=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-disabled=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Wi-Fi\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-toggle-checked=\"true\""), "{}", ssr.html);
    assert!(
        !ssr.html.contains("style=\""),
        "tint must live in hashed @layer nv-base class rule, not inline style: {}",
        ssr.html
    );
    assert!(ssr.style_css.contains("--nv-toggle-tint:#34c759;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("accent-color:var(--nv-toggle-tint);"), "{}", ssr.style_css);
    assert!(ssr.html.contains("aria-label=\"Bluetooth\""), "{}", ssr.html);
    assert!(ssr.html.contains(">thumb<"), "must preserve Switch fallback children: {}", ssr.html);
    assert_eq!(
        ssr.html.matches("<input").count(),
        2,
        "standalone + hidden-child switches emit <input>, composite Switch stays <div>: {}",
        ssr.html
    );
    assert_eq!(
        ssr.html.matches("aria-label=\"Dark mode\"").count(),
        1,
        "must not duplicate Accessibility aria-label in SSR: {}",
        ssr.html
    );

    // Live commit updates checked & clears disabled cleanly.
    web.commit(&store, &changes).expect("commit");
    assert!(web
        .renderer()
        .plugin_attrs(standalone)
        .iter()
        .any(|(k, _)| k == "checked"));
    assert!(web
        .renderer()
        .plugin_attrs(standalone)
        .iter()
        .any(|(k, _)| k == "disabled"));

    let mut tx2 = store.tx();
    tx2.edit::<Toggle>(standalone).checked(false).disabled(false);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("commit toggle update");
    let attrs = web.renderer().plugin_attrs(standalone);
    assert!(!attrs.iter().any(|(k, _)| k == "checked"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "disabled"), "{attrs:?}");
    assert!(attrs.iter().any(|(k, v)| k == "aria-checked" && v == "false"));
    assert!(attrs.iter().any(|(k, v)| k == "data-nv-toggle-checked" && v == "false"));
    assert!(!attrs.iter().any(|(k, _)| k == "aria-disabled"));

    // Core `Accessibility` on `switch_node` owns role/aria-checked/aria-label (not in plugin_attrs).
    let sw_attrs = web.renderer().plugin_attrs(switch_node);
    assert!(!sw_attrs
        .iter()
        .any(|(k, _)| k == "role" || k == "aria-checked" || k == "aria-label" || k == "type"));

    // Core `Accessibility` + `Interaction` taking ownership relinquishes plugin-owned attrs.
    let mut tx3 = store.tx();
    tx3.edit::<Accessibility>(standalone)
        .role(Some(AriaRole::Checkbox))
        .checked(Some(AriaTriState::Mixed))
        .label("Core Wi-Fi");
    tx3.edit::<Interaction>(standalone).disabled(true);
    tx3.edit::<Toggle>(standalone).disabled(true);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("core takes ownership");
    let after_core = web.renderer().plugin_attrs(standalone);
    assert!(
        !after_core.iter().any(|(k, _)| matches!(
            k.as_str(),
            "role" | "aria-checked" | "aria-disabled" | "aria-label" | "disabled"
        )),
        "core must take clean precedence over plugin attrs: {after_core:?}"
    );
    let html_after = web.render_html(&store);
    assert_eq!(html_after.matches("role=\"checkbox\"").count(), 1, "{html_after}");
    assert_eq!(html_after.matches("aria-checked=\"mixed\"").count(), 1, "{html_after}");
    assert_eq!(html_after.matches("aria-disabled=\"true\"").count(), 1, "{html_after}");

    // Detaching core `Accessibility` + `Interaction` restores plugin-owned ARIA + disabled.
    let mut tx4 = store.tx();
    tx4.detach::<Accessibility>(standalone);
    tx4.detach::<Interaction>(standalone);
    let mut changes4 = ChangeSet::default();
    tx4.commit_into(&mut changes4);
    web.commit(&store, &changes4).expect("core detaches");
    let restored = web.renderer().plugin_attrs(standalone);
    assert!(restored.iter().any(|(k, v)| k == "role" && v == "switch"));
    assert!(restored.iter().any(|(k, v)| k == "aria-checked" && v == "false"));
    assert!(restored.iter().any(|(k, v)| k == "aria-disabled" && v == "true"));
    assert!(restored.iter().any(|(k, _)| k == "disabled"));
    assert!(restored.iter().any(|(k, v)| k == "aria-label" && v == "Wi-Fi"));
}

#[test]
fn toggle_web_dynamic_visual_child_retag_strips_and_restores_input_attrs_and_active_tracking() {
    let sys = ToggleWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let sw = tx.create();
    tx.edit::<Toggle>(sw).checked(true).disabled(true).label("VPN");
    tx.set_children(NodeId::ROOT, &[sw]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    web.commit(&store, &changes).expect("initial commit");

    assert_eq!(web.renderer().realized(sw).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let initial = web.renderer().plugin_attrs(sw);
    assert!(initial.iter().any(|(k, v)| k == "type" && v == "checkbox"), "{initial:?}");
    assert!(initial.iter().any(|(k, _)| k == "checked"), "{initial:?}");
    assert!(initial.iter().any(|(k, _)| k == "disabled"), "{initial:?}");

    // Adding a visual child dynamically retags `<input>` -> `<div>` and MUST strip input-only attrs.
    let mut tx2 = store.tx();
    let child = tx2.create();
    tx2.edit::<TextContent>(child).text("custom thumb");
    tx2.set_children(sw, &[child]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("add visual child");

    assert_eq!(web.renderer().realized(sw).unwrap().tag, "div");
    assert_eq!(sys.active_input_count(), 0);
    let as_div = web.renderer().plugin_attrs(sw);
    assert!(!as_div.iter().any(|(k, _)| k == "type"), "div must not keep type: {as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "checked"), "div must not keep checked: {as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "disabled"), "div must not keep disabled: {as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "role" && v == "switch"), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "aria-checked" && v == "true"), "{as_div:?}");

    // Removing the visual child retags `<div>` -> `<input>` and restores input attrs cleanly.
    let mut tx3 = store.tx();
    tx3.set_children(sw, &[]);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("remove visual child");

    assert_eq!(web.renderer().realized(sw).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let back_to_input = web.renderer().plugin_attrs(sw);
    assert!(back_to_input.iter().any(|(k, v)| k == "type" && v == "checkbox"), "{back_to_input:?}");
    assert!(back_to_input.iter().any(|(k, _)| k == "checked"), "{back_to_input:?}");
    assert!(back_to_input.iter().any(|(k, _)| k == "disabled"), "{back_to_input:?}");

    // Detaching `Toggle` removes node from `active_inputs`.
    let mut tx4 = store.tx();
    tx4.detach::<Toggle>(sw);
    let mut changes4 = ChangeSet::default();
    tx4.commit_into(&mut changes4);
    web.commit(&store, &changes4).expect("detach toggle");
    assert_eq!(sys.active_input_count(), 0);
}

#[test]
fn toggle_base_layer_stays_below_user_styles_diffs_polarities_and_preserves_compact_hydration() {
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let styled = tx.create();
    tx.edit::<Toggle>(styled).checked(true).disabled(true);
    tx.edit::<Layout>(styled)
        .width(Length::points(64.0))
        .height(Length::points(32.0));
    tx.edit::<Visual>(styled).opacity(0.8);
    tx.set_children(NodeId::ROOT, &[styled]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    let base_pos = ssr
        .style_css
        .find("@layer nv-base{.nv-toggle{")
        .unwrap_or_else(|| panic!("expected @layer nv-base toggle rule in: {}", ssr.style_css));
    let struct_pos = ssr
        .style_css
        .find("@layer nv-s{")
        .unwrap_or_else(|| panic!("expected @layer nv-s user rules in: {}", ssr.style_css));
    assert!(base_pos < struct_pos, "nv-base must precede nv-s: {}", ssr.style_css);
    let base_slice = &ssr.style_css[base_pos..struct_pos];
    assert!(base_slice.contains(".nv-toggle-dis{cursor:not-allowed;opacity:0.5;}"), "{base_slice}");
    let user_slice = &ssr.style_css[struct_pos..];
    assert!(user_slice.contains("width:64px;height:32px;"), "{user_slice}");

    // Polarity diffing: hashed `@layer nv-base` tint rules diff cleanly across dark/light themes.
    let make = |tint: Option<Rgba>| {
        let mut s = NodeStore::new();
        let mut t = s.tx();
        let n = t.create();
        t.set_children(NodeId::ROOT, &[n]);
        t.edit::<Toggle>(n).checked(true).tint(tint);
        t.commit_into(&mut ChangeSet::default());
        s
    };
    let dark = make(Some(Rgba::rgb(52, 199, 89)));
    let light = make(Some(Rgba::rgb(22, 163, 74)));
    let mut reg = WebTableRegistry::new();
    register(&mut reg);
    let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
    assert_eq!(overrides.len(), 1, "{overrides:?}");
    let expected_prefix = match CssClassNaming::default() {
        CssClassNaming::Readable => ".nv-t-",
        CssClassNaming::Compact => "._p",
    };
    assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
    assert_eq!(overrides[0].declarations, "--nv-toggle-tint:#16a34a;");

    // Compact SSR + hydration seed must NOT flip Compact naming to Readable (static or tinted).
    let mut compact_web = WebBackend::new();
    compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(compact_web.table_registry_mut());
    let tinted_compact = compact_web.render_ssr(&dark);
    let mut cache = StyleSheetCache::new();
    cache.seed_ssr_hashes(tinted_compact.rule_hashes.iter().map(String::as_str));
    assert_eq!(
        cache.class_naming(),
        CssClassNaming::Compact,
        "Compact tinted toggle hashes {:?} must infer Compact",
        tinted_compact.rule_hashes
    );

    let mut bare_store = NodeStore::new();
    let mut btx = bare_store.tx();
    let bare = btx.create();
    btx.edit::<Toggle>(bare).checked(true).disabled(true);
    btx.set_children(NodeId::ROOT, &[bare]);
    btx.commit_into(&mut ChangeSet::default());

    let mut bare_compact_web = WebBackend::new();
    bare_compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(bare_compact_web.table_registry_mut());
    let bare_compact = bare_compact_web.render_ssr(&bare_store);
    assert_eq!(
        bare_compact.rule_hashes,
        vec![TOGGLE_BASE_CLASS.to_owned(), TOGGLE_DISABLED_CLASS.to_owned()]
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
        "static nv-toggle / nv-toggle-dis classes must never flip Compact hydration to Readable"
    );
}
