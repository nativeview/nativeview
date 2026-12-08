use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::WebBackend;
use nativeview_color_picker::ColorPickerValue;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaRole, Display, Layout, TextContent, Visual};

#[test]
fn color_picker_web_renders_native_input_type_color_and_preserves_composite_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let basic = tx.create();
    let with_alpha = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let composite = tx.create();
    let custom_child = tx.create();

    ColorPickerValue {
        value: Rgba::rgb(0x25, 0x63, 0xEB),
        supports_alpha: false,
        disabled: true,
        label: "Brand color".to_owned(),
        tint: Some(Rgba::rgb(0x10, 0xB9, 0x81)),
    }
    .write(&mut tx, basic);

    ColorPickerValue {
        value: Rgba::new(0xEF, 0x44, 0x44, 0x80),
        supports_alpha: true,
        disabled: false,
        label: "Overlay tint".to_owned(),
        tint: None,
    }
    .write(&mut tx, with_alpha);

    ColorPickerValue {
        value: Rgba::BLACK,
        supports_alpha: false,
        disabled: false,
        label: "Hidden child".to_owned(),
        tint: None,
    }
    .write(&mut tx, with_hidden);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.edit::<Accessibility>(composite)
        .role(Some(AriaRole::Group))
        .label("Custom picker");
    ColorPickerValue {
        value: Rgba::WHITE,
        supports_alpha: false,
        disabled: false,
        label: "Custom picker".to_owned(),
        tint: None,
    }
    .write(&mut tx, composite);
    tx.edit::<TextContent>(custom_child).text("Custom swatch");
    tx.set_children(composite, &[custom_child]);

    tx.set_children(
        NodeId::ROOT,
        &[basic, with_alpha, with_hidden, composite],
    );
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert_eq!(ssr.html.matches("<input").count(), 3, "{}", ssr.html);
    assert!(ssr.html.contains("type=\"color\""), "{}", ssr.html);
    assert!(ssr.html.contains("value=\"#2563eb\""), "{}", ssr.html);
    assert!(ssr.html.contains("value=\"#ef4444\""), "{}", ssr.html);
    assert!(ssr.html.contains("value=\"#000000\""), "{}", ssr.html);
    assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-color-picker=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-color-picker-alpha=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-color-picker-disabled=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Brand color\""), "{}", ssr.html);
    assert!(ssr.html.contains(">Custom swatch<"), "{}", ssr.html);
    assert_eq!(ssr.html.matches("aria-label=\"Custom picker\"").count(), 1);
    assert!(!ssr.html.contains("style=\""));
    assert!(ssr.style_css.contains("--nv-color-picker-tint:#10b981;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("accent-color:var(--nv-color-picker-tint);"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("border-color:var(--nv-color-picker-tint);"), "{}", ssr.style_css);
}

#[test]
fn color_picker_web_tracks_live_commits_alpha_parsing_and_compact_hydration() {
    assert_eq!(
        parse_dom_color_change("#123456", 0x80, true),
        Some(Rgba::new(0x12, 0x34, 0x56, 0x80))
    );
    assert_eq!(
        parse_dom_color_change("#123456", 0x80, false),
        Some(Rgba::rgb(0x12, 0x34, 0x56))
    );
    assert_eq!(parse_dom_color_change("invalid", 0xFF, false), None);

    // Input snapback skips mid-drag snapback strictly for enabled on_commit-only pickers.
    assert!(!should_snap_color_input(false, true, false));
    assert!(should_snap_color_input(true, false, false));
    assert!(should_snap_color_input(true, true, false));
    assert!(should_snap_color_input(false, false, false));
    assert!(should_snap_color_input(false, true, true));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    ColorPickerValue {
        value: Rgba::rgb(0x11, 0x22, 0x33),
        supports_alpha: false,
        disabled: false,
        label: "Color".to_owned(),
        tint: None,
    }
    .write(&mut tx, n);
    tx.edit::<Layout>(n).width(Length::points(64.0));
    tx.edit::<Visual>(n).border_radius(8.0);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = ColorPickerWebSystem::new();
    let mut web = WebBackend::new();
    web.table_registry_mut().register(sys.clone());
    web.commit(&store, &changes).expect("commit 1");
    assert_eq!(sys.active_input_count(), 1);
    assert_eq!(sys.committed_hex(n).as_deref(), Some("#112233"));

    let mut compact_web = WebBackend::new();
    compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(compact_web.table_registry_mut());
    let ssr_compact = compact_web.render_ssr(&store);
    let base_pos = ssr_compact.style_css.find("@layer nv-base{").expect("nv-base");
    let struct_pos = ssr_compact.style_css.find("@layer nv-s{").expect("nv-s");
    assert!(base_pos < struct_pos);
    let mut cache = nativeview_backend_web::StyleSheetCache::new();
    cache.seed_ssr_hashes(ssr_compact.rule_hashes.iter().map(String::as_str));
    assert_eq!(cache.class_naming(), CssClassNaming::Compact);

    let mut tx2 = store.tx();
    tx2.edit::<ColorPicker>(n).value(Rgba::rgb(0xAA, 0xBB, 0xCC));
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("commit 2");
    assert_eq!(sys.committed_hex(n).as_deref(), Some("#aabbcc"));

    let mut tx3 = store.tx();
    tx3.set_children(NodeId::ROOT, &[]);
    tx3.remove(n);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("commit 3");
    assert_eq!(sys.active_input_count(), 0);
}
