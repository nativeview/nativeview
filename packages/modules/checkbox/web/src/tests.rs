use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaRole, AriaTriState, Display, Layout, TextContent, Visual};

#[test]
fn checkbox_web_renders_tri_state_standalone_and_preserves_composite_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let checked_node = tx.create();
    let mixed_node = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let composite = tx.create();
    let label_child = tx.create();

    tx.edit::<Checkbox>(checked_node)
        .state(CheckboxState::Checked)
        .disabled(true)
        .label("Accept terms")
        .tint(Some(Rgba::rgb(37, 99, 235)));

    tx.edit::<Checkbox>(mixed_node)
        .state(CheckboxState::Indeterminate)
        .label("Select all");

    tx.edit::<Checkbox>(with_hidden)
        .state(CheckboxState::Unchecked)
        .label("Hidden child");
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.edit::<Accessibility>(composite)
        .role(Some(AriaRole::Checkbox))
        .checked(Some(AriaTriState::True))
        .label("Custom checkbox");
    tx.edit::<Checkbox>(composite)
        .state(CheckboxState::Checked)
        .label("Custom checkbox");
    tx.edit::<TextContent>(label_child).text("Custom");
    tx.set_children(composite, &[label_child]);
    tx.set_children(
        NodeId::ROOT,
        &[checked_node, mixed_node, with_hidden, composite],
    );
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert_eq!(
        ssr.html.matches("<input").count(),
        3,
        "standalone + mixed + hidden-child checkboxes emit <input>, composite stays <div>: {}",
        ssr.html
    );
    assert!(ssr.html.contains("type=\"checkbox\""), "{}", ssr.html);
    assert!(ssr.html.contains(" checked"), "{}", ssr.html);
    assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
    assert!(ssr.html.contains("aria-checked=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-checked=\"mixed\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-checked=\"false\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-checkbox-state=\"checked\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-checkbox-state=\"indeterminate\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-checkbox-state=\"unchecked\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Accept terms\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Select all\""), "{}", ssr.html);
    assert!(ssr.html.contains(">Custom<"), "must preserve composite children: {}", ssr.html);
    assert!(!ssr.html.contains("style=\""), "tint must live in @layer nv-base: {}", ssr.html);
    assert!(ssr.style_css.contains("--nv-checkbox-tint:#2563eb;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("accent-color:var(--nv-checkbox-tint);"), "{}", ssr.style_css);
    assert_eq!(
        ssr.html.matches("aria-label=\"Custom checkbox\"").count(),
        1,
        "must not duplicate core Accessibility aria-label: {}",
        ssr.html
    );

    // Live commit transitions checked -> indeterminate -> unchecked and clears disabled.
    web.commit(&store, &changes).expect("initial commit");
    let mut tx2 = store.tx();
    tx2.edit::<Checkbox>(checked_node)
        .state(CheckboxState::Indeterminate)
        .disabled(false);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("indeterminate commit");
    let attrs = web.renderer().plugin_attrs(checked_node);
    assert!(!attrs.iter().any(|(k, _)| k == "checked"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "disabled"), "{attrs:?}");
    assert!(attrs.iter().any(|(k, v)| k == "aria-checked" && v == "mixed"));
    assert!(attrs.iter().any(|(k, v)| k == "data-nv-checkbox-state" && v == "indeterminate"));

    // Core Accessibility + Interaction taking ownership relinquishes plugin-owned attrs.
    let mut tx3 = store.tx();
    tx3.edit::<Accessibility>(checked_node)
        .role(Some(AriaRole::Checkbox))
        .checked(Some(AriaTriState::True))
        .label("Core label");
    tx3.edit::<Interaction>(checked_node).disabled(true);
    tx3.edit::<Checkbox>(checked_node).disabled(true);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("core takes ownership");
    let after_core = web.renderer().plugin_attrs(checked_node);
    assert!(
        !after_core.iter().any(|(k, _)| matches!(
            k.as_str(),
            "role" | "aria-checked" | "aria-disabled" | "aria-label" | "disabled"
        )),
        "core must take clean precedence over plugin attrs: {after_core:?}"
    );

    // Detaching core restores plugin-owned ARIA + disabled.
    let mut tx4 = store.tx();
    tx4.detach::<Accessibility>(checked_node);
    tx4.detach::<Interaction>(checked_node);
    let mut changes4 = ChangeSet::default();
    tx4.commit_into(&mut changes4);
    web.commit(&store, &changes4).expect("core detaches");
    let restored = web.renderer().plugin_attrs(checked_node);
    assert!(restored.iter().any(|(k, v)| k == "aria-checked" && v == "mixed"));
    assert!(restored.iter().any(|(k, v)| k == "aria-disabled" && v == "true"));
    assert!(restored.iter().any(|(k, _)| k == "disabled"));
    assert!(restored.iter().any(|(k, v)| k == "aria-label" && v == "Accept terms"));
}

#[test]
fn checkbox_web_dynamic_visual_child_retag_strips_and_restores_input_attrs() {
    let sys = CheckboxWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let cb = tx.create();
    tx.edit::<Checkbox>(cb)
        .state(CheckboxState::Checked)
        .disabled(true)
        .label("Notifications");
    tx.set_children(NodeId::ROOT, &[cb]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    web.commit(&store, &changes).expect("initial commit");

    assert_eq!(web.renderer().realized(cb).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let initial = web.renderer().plugin_attrs(cb);
    assert!(initial.iter().any(|(k, v)| k == "type" && v == "checkbox"), "{initial:?}");
    assert!(initial.iter().any(|(k, _)| k == "checked"), "{initial:?}");
    assert!(initial.iter().any(|(k, _)| k == "disabled"), "{initial:?}");

    // Adding a visual child retags `<input>` -> `<div>` and strips input-only attrs.
    let mut tx2 = store.tx();
    let child = tx2.create();
    tx2.edit::<TextContent>(child).text("custom mark");
    tx2.set_children(cb, &[child]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("add visual child");

    assert_eq!(web.renderer().realized(cb).unwrap().tag, "div");
    assert_eq!(sys.active_input_count(), 0);
    let as_div = web.renderer().plugin_attrs(cb);
    assert!(!as_div.iter().any(|(k, _)| k == "type"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "checked"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "disabled"), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "role" && v == "checkbox"), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "aria-checked" && v == "true"), "{as_div:?}");

    // Removing the visual child retags `<div>` -> `<input>` and restores input attrs.
    let mut tx3 = store.tx();
    tx3.set_children(cb, &[]);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("remove visual child");

    assert_eq!(web.renderer().realized(cb).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let back = web.renderer().plugin_attrs(cb);
    assert!(back.iter().any(|(k, v)| k == "type" && v == "checkbox"), "{back:?}");
    assert!(back.iter().any(|(k, _)| k == "checked"), "{back:?}");
    assert!(back.iter().any(|(k, _)| k == "disabled"), "{back:?}");

    // Detaching `Checkbox` removes node from `active_inputs`.
    let mut tx4 = store.tx();
    tx4.detach::<Checkbox>(cb);
    let mut changes4 = ChangeSet::default();
    tx4.commit_into(&mut changes4);
    web.commit(&store, &changes4).expect("detach checkbox");
    assert_eq!(sys.active_input_count(), 0);
}

#[test]
fn checkbox_base_layer_diffs_polarities_and_preserves_compact_hydration() {
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let styled = tx.create();
    tx.edit::<Checkbox>(styled)
        .state(CheckboxState::Checked)
        .disabled(true);
    tx.edit::<Layout>(styled)
        .width(Length::points(28.0))
        .height(Length::points(28.0));
    tx.edit::<Visual>(styled).opacity(0.8);
    tx.set_children(NodeId::ROOT, &[styled]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    let base_pos = ssr
        .style_css
        .find("@layer nv-base{.nv-checkbox{")
        .unwrap_or_else(|| panic!("expected @layer nv-base checkbox rule in: {}", ssr.style_css));
    let struct_pos = ssr
        .style_css
        .find("@layer nv-s{")
        .unwrap_or_else(|| panic!("expected @layer nv-s user rules in: {}", ssr.style_css));
    assert!(base_pos < struct_pos, "nv-base must precede nv-s: {}", ssr.style_css);
    let base_slice = &ssr.style_css[base_pos..struct_pos];
    assert!(
        base_slice.contains(".nv-checkbox-dis{cursor:not-allowed;opacity:0.5;}"),
        "{base_slice}"
    );
    assert!(ssr.style_css[struct_pos..].contains("width:28px;height:28px;"));

    // Polarity diffing: hashed `@layer nv-base` tint rules diff cleanly across dark/light themes.
    let make = |tint: Option<Rgba>| {
        let mut s = NodeStore::new();
        let mut t = s.tx();
        let n = t.create();
        t.set_children(NodeId::ROOT, &[n]);
        t.edit::<Checkbox>(n).state(CheckboxState::Checked).tint(tint);
        t.commit_into(&mut ChangeSet::default());
        s
    };
    let dark = make(Some(Rgba::rgb(59, 130, 246)));
    let light = make(Some(Rgba::rgb(37, 99, 235)));
    let mut reg = WebTableRegistry::new();
    register(&mut reg);
    let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
    assert_eq!(overrides.len(), 1, "{overrides:?}");
    let expected_prefix = match CssClassNaming::default() {
        CssClassNaming::Readable => ".nv-cb-",
        CssClassNaming::Compact => "._p",
    };
    assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
    assert_eq!(overrides[0].declarations, "--nv-checkbox-tint:#2563eb;");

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
    btx.edit::<Checkbox>(bare)
        .state(CheckboxState::Checked)
        .disabled(true);
    btx.set_children(NodeId::ROOT, &[bare]);
    btx.commit_into(&mut ChangeSet::default());

    let mut bare_compact_web = WebBackend::new();
    bare_compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(bare_compact_web.table_registry_mut());
    let bare_compact = bare_compact_web.render_ssr(&bare_store);
    assert_eq!(
        bare_compact.rule_hashes,
        vec![CHECKBOX_BASE_CLASS.to_owned(), CHECKBOX_DISABLED_CLASS.to_owned()]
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
        "static nv-checkbox / nv-checkbox-dis classes must never flip Compact hydration to Readable"
    );
}

#[test]
fn checkbox_web_effective_disabled_and_space_keydown_guard() {
    assert!(should_prevent_checkbox_key(" ", false, false, false, false, false));
    assert!(!should_prevent_checkbox_key("Enter", false, false, false, false, false));
    assert!(!should_prevent_checkbox_key(" ", false, false, false, true, false));
    assert!(!should_prevent_checkbox_key(" ", true, false, false, false, false));
    assert!(!should_prevent_checkbox_key(" ", false, false, false, false, true));

    // Core `Interaction::disabled(true)` with `Checkbox::disabled(false)` still sets `data-nv-checkbox-disabled="true"`.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.edit::<Checkbox>(n).state(CheckboxState::Checked).disabled(false);
    tx.edit::<Interaction>(n).disabled(true);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("data-nv-checkbox-disabled=\"true\""), "{}", ssr.html);

    web.commit(&store, &changes).expect("commit");
    assert!(web
        .renderer()
        .plugin_attrs(n)
        .iter()
        .any(|(k, v)| k == "data-nv-checkbox-disabled" && v == "true"));

    let mut tx2 = store.tx();
    tx2.edit::<Interaction>(n).disabled(false);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("clear interaction disabled");
    assert!(!web
        .renderer()
        .plugin_attrs(n)
        .iter()
        .any(|(k, _)| k == "data-nv-checkbox-disabled"));
}
