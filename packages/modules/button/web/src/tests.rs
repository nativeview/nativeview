use super::*;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_button::ButtonRole;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Display, Layout, TextContent, Typography, Visual};

#[test]
fn button_web_emits_attrs_tint_hash_label_handles_hidden_and_dynamic_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let standalone = tx.create();
    let composite = tx.create();
    let child = tx.create();
    let with_hidden = tx.create();
    let hidden = tx.create();

    tx.edit::<Button>(standalone)
        .label("Save <draft>")
        .variant(ButtonVariant::Destructive)
        .size(ButtonSize::Lg)
        .role(ButtonRole::Submit)
        .loading(true)
        .tint(Some(Rgba::rgb(220, 38, 38)));

    tx.edit::<Button>(composite)
        .label("Fallback")
        .variant(ButtonVariant::Secondary)
        .size(ButtonSize::Sm)
        .role(ButtonRole::Reset);
    tx.edit::<TextContent>(child).text("Custom child");
    tx.set_children(composite, &[child]);

    tx.edit::<Button>(with_hidden).label("With hidden");
    tx.edit::<Layout>(hidden).display(Display::None);
    tx.set_children(with_hidden, &[hidden]);

    tx.set_children(NodeId::ROOT, &[standalone, composite, with_hidden]);

    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert!(ssr.html.contains("<button"), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"submit\""), "{}", ssr.html);
    // Loading emits aria-busy + aria-disabled WITHOUT native `disabled` (preserves focus).
    assert!(ssr.html.contains("aria-busy=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-disabled=\"true\""), "{}", ssr.html);
    assert!(!ssr.html.contains(" disabled"), "loading must not set native disabled: {}", ssr.html);
    assert!(ssr.html.contains("data-nv-button-variant=\"destructive\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-button-size=\"lg\""), "{}", ssr.html);
    assert!(ssr.html.contains("--nv-button-tint:#dc2626;"), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-html-hash="), "SSR_INNER must stamp hash: {}", ssr.html);
    assert!(ssr.html.contains(">Save &lt;draft&gt;</button>"), "{}", ssr.html);
    // Busy is paint only: the label keeps its box and stays in the DOM as the accessible name.
    assert!(ssr.style_css.contains("-webkit-text-fill-color:transparent"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("[aria-busy=\"true\"]::after{content:\"\";position:absolute;"), "{}", ssr.style_css);
    // Safari UA reset present in `@layer nv-base`.
    assert!(ssr.style_css.contains("appearance:none;margin:0;"), "{}", ssr.style_css);

    // Composite button renders its visual child instead of `Button::label`.
    assert!(ssr.html.contains("type=\"reset\""), "{}", ssr.html);
    assert!(ssr.html.contains(">Custom child<"), "{}", ssr.html);
    assert!(!ssr.html.contains(">Fallback<"), "{}", ssr.html);

    // Display::None child keeps `Button::label` in both SSR and live commit.
    assert!(ssr.html.contains(">With hidden</button>"), "{}", ssr.html);

    // Live commit updates attrs and label text cleanly.
    web.commit(&store, &changes).expect("commit");
    assert_eq!(web.renderer().plugin_inner_html(standalone), Some("Save &lt;draft&gt;"));
    assert_eq!(web.renderer().plugin_inner_html(composite), None);
    assert_eq!(web.renderer().plugin_inner_html(with_hidden), Some("With hidden"));

    // Dynamically adding a visual child clears plugin_inner_html via changes.children!
    let mut tx2 = store.tx();
    let dyn_child = tx2.create();
    tx2.edit::<TextContent>(dyn_child).text("Dynamic");
    tx2.set_children(standalone, &[dyn_child]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("commit add child");
    assert_eq!(web.renderer().plugin_inner_html(standalone), None);

    // Removing dynamic child restores Button::label cleanly.
    let mut tx3 = store.tx();
    tx3.set_children(standalone, &[]);
    tx3.edit::<Button>(standalone).loading(false).disabled(true).label("Saved");
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("commit update");

    let attrs = web.renderer().plugin_attrs(standalone);
    assert!(attrs.iter().any(|(k, _)| k == "disabled"), "{attrs:?}");
    assert!(attrs.iter().any(|(k, v)| k == "aria-disabled" && v == "true"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "aria-busy"), "{attrs:?}");
    assert_eq!(web.renderer().plugin_inner_html(standalone), Some("Saved"));
}

#[test]
fn pressable_reset_lives_in_nv_base_preserves_compact_naming_and_guards_non_button_roles() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let press = tx.create();
    let label = tx.create();
    let option_press = tx.create();
    tx.edit::<Pressable>(press).role(ButtonRole::Submit).loading(true);
    tx.edit::<Visual>(press)
        .background(Rgba::rgb(16, 185, 129))
        .border_width(2.0)
        .border_color(Rgba::rgb(5, 150, 105));
    tx.edit::<Layout>(press)
        .padding_top(Length::points(12.0))
        .padding_right(Length::points(20.0))
        .padding_bottom(Length::points(12.0))
        .padding_left(Length::points(20.0))
        .margin_top(Length::points(4.0));
    tx.edit::<Typography>(press)
        .color(Rgba::rgb(255, 255, 255))
        .font_size(18.0);
    tx.edit::<TextContent>(label).text("Click me");
    tx.set_children(press, &[label]);

    // Pressable with non-button AriaRole::Option must NOT force `<button>` or emit `type="..."`.
    tx.edit::<Pressable>(option_press).role(ButtonRole::Button);
    tx.edit::<Accessibility>(option_press).role(Some(AriaRole::Option));
    tx.set_children(NodeId::ROOT, &[press, option_press]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert!(ssr.html.contains("<button"), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-pressable=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"submit\""), "{}", ssr.html);
    assert!(!ssr.html.contains(" disabled"), "loading pressable must not emit disabled: {}", ssr.html);
    assert!(ssr.html.contains("aria-disabled=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-busy=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains("nv-pressable"), "{}", ssr.html);
    assert!(!ssr.html.contains("background:transparent"), "must not emit inline reset: {}", ssr.html);

    // Option pressable stays `<div>`, has `role="option"`, and has NO `type="button"`.
    assert!(ssr.html.contains("role=\"option\""), "{}", ssr.html);
    assert!(!ssr.html.contains("type=\"button\""), "non-button tag must not emit type: {}", ssr.html);

    let base_pos = ssr
        .style_css
        .find("@layer nv-base{.nv-pressable{appearance:none;background:transparent;border:0 solid transparent;padding:0;margin:0;font:inherit;color:inherit;text-align:inherit;}}")
        .unwrap_or_else(|| panic!("expected @layer nv-base pressable reset in: {}", ssr.style_css));
    let struct_pos = ssr
        .style_css
        .find("@layer nv-s{")
        .unwrap_or_else(|| panic!("expected @layer nv-s user rules in: {}", ssr.style_css));
    assert!(base_pos < struct_pos, "nv-base must precede nv-s: {}", ssr.style_css);

    let s_slice = &ssr.style_css[struct_pos..];
    assert!(s_slice.contains("background:#10b981;"), "{s_slice}");
    assert!(s_slice.contains("border:2px solid #059669;"), "{s_slice}");
    assert!(s_slice.contains("padding:12px 20px;"), "{s_slice}");
    assert!(s_slice.contains("color:#ffffff;"), "{s_slice}");
    assert!(s_slice.contains("font-size:18px;"), "{s_slice}");

    // Compact SSR emits static `nv-pressable` without corrupting Compact naming.
    let mut bare_store = NodeStore::new();
    let mut btx = bare_store.tx();
    let bp = btx.create();
    btx.edit::<Pressable>(bp);
    btx.set_children(NodeId::ROOT, &[bp]);
    btx.commit_into(&mut ChangeSet::default());

    let mut compact_web = WebBackend::new();
    compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(compact_web.table_registry_mut());
    let compact_ssr = compact_web.render_ssr(&bare_store);
    assert_eq!(compact_ssr.rule_hashes, vec!["nv-pressable".to_owned()]);

    // WebStoreRenderer::render_ssr must not duplicate aria-busy or aria-disabled.
    let mirror_html = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert_eq!(mirror_html.matches("aria-busy=\"true\"").count(), 1, "{mirror_html}");
    assert_eq!(mirror_html.matches("aria-disabled=\"true\"").count(), 1, "{mirror_html}");

    // Higher-priority `<a>` tag plugin (e.g. Link at prio 100) wins tag; PressableWebSystem
    // must NEVER emit `type="..."` on `<a>` in either SSR or live commit.
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "nv.test.anchor_tag", storage = "sparse")]
    struct AnchorTag {
        #[effect(paint)]
        active: bool,
    }
    struct AnchorSys;
    impl WebTableSystem for AnchorSys {
        fn slot(&self) -> TableSlot { AnchorTag::slot() }
        fn priority(&self) -> u8 { 100 }
        fn capabilities(&self) -> WebTableCaps { WebTableCaps::TAG | WebTableCaps::SSR_ATTRS }
        fn tag_name<'a>(&self, _: &'a NodeStore, _: NodeId) -> Option<&'a str> { Some("a") }
        fn write_ssr_attrs(&self, _: &NodeStore, _: NodeId, _: Option<&str>, out: &mut String) {
            write_attr("href", "https://example.com", out);
        }
    }
    let mut anchor_store = NodeStore::new();
    let mut atx = anchor_store.tx();
    let link_btn = atx.create();
    atx.edit::<AnchorTag>(link_btn).active(true);
    atx.edit::<Pressable>(link_btn).role(ButtonRole::Submit);
    atx.set_children(NodeId::ROOT, &[link_btn]);
    let mut achanges = ChangeSet::default();
    atx.commit_into(&mut achanges);
    let mut anchor_web = WebBackend::new();
    register(anchor_web.table_registry_mut());
    anchor_web.register_table_system(AnchorSys);
    let anchor_ssr = anchor_web.render_ssr(&anchor_store);
    assert!(anchor_ssr.html.contains("<a "), "{}", anchor_ssr.html);
    assert!(!anchor_ssr.html.contains("type=\""), "must not emit type on <a>: {}", anchor_ssr.html);
    anchor_web.commit(&anchor_store, &achanges).expect("anchor commit");
    assert!(
        !anchor_web.renderer().plugin_attrs(link_btn).iter().any(|(k, _)| k == "type"),
        "live commit must not write type on <a>"
    );
}

#[test]
fn button_base_rules_stay_in_nv_base_and_reflect_interaction_disabled() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let btn = tx.create();
    tx.edit::<Button>(btn)
        .label("Custom")
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Md);
    tx.edit::<Interaction>(btn).disabled(true);
    tx.edit::<Visual>(btn)
        .background(Rgba::rgb(124, 58, 237))
        .border_radius(20.0);
    tx.edit::<Typography>(btn)
        .color(Rgba::rgb(254, 240, 138))
        .font_size(20.0);
    tx.set_children(NodeId::ROOT, &[btn]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    let base_pos = ssr.style_css.find("@layer nv-base{").expect("nv-base");
    let struct_pos = ssr.style_css.find("@layer nv-s{").expect("nv-s");
    assert!(base_pos < struct_pos);
    let base_slice = &ssr.style_css[base_pos..struct_pos];
    assert!(base_slice.contains("opacity:0.5;"), "Interaction::disabled must dim button base rule: {base_slice}");
    let s_slice = &ssr.style_css[struct_pos..];
    assert!(s_slice.contains("background:#7c3aed;"), "{s_slice}");
    assert!(s_slice.contains("border-radius:20px;"), "{s_slice}");
    assert!(s_slice.contains("color:#fef08a;"), "{s_slice}");
    assert!(s_slice.contains("font-size:20px;"), "{s_slice}");
}

#[test]
fn pressable_web_renders_button_tag_for_trigger_roles_in_ssr_and_live_commit() {
    let roles = [
        (AriaRole::Checkbox, "checkbox"),
        (AriaRole::Switch, "switch"),
        (AriaRole::Radio, "radio"),
        (AriaRole::Tab, "tab"),
        (AriaRole::MenuItem, "menuitem"),
    ];

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let mut nodes = Vec::new();
    for (role, _) in roles {
        let id = tx.create();
        tx.edit::<Pressable>(id).role(ButtonRole::Button);
        tx.edit::<Accessibility>(id).role(Some(role));
        nodes.push(id);
    }
    tx.set_children(NodeId::ROOT, &nodes);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert_eq!(
        ssr.html.matches("<button ").count(),
        roles.len(),
        "every trigger role must render as <button>: {}",
        ssr.html
    );
    assert_eq!(
        ssr.html.matches("data-nv-pressable=\"\"").count(),
        roles.len(),
        "{}",
        ssr.html
    );
    assert_eq!(
        ssr.html.matches("type=\"button\"").count(),
        roles.len(),
        "{}",
        ssr.html
    );
    for (_, role_str) in roles {
        assert!(
            ssr.html.contains(&format!("role=\"{role_str}\"")),
            "missing role={role_str}: {}",
            ssr.html
        );
    }

    web.commit(&store, &changes).expect("live commit");
    for &id in &nodes {
        let attrs = web.renderer().plugin_attrs(id);
        assert!(
            attrs.iter().any(|(k, v)| k == "type" && v == "button"),
            "live commit must set type=button on trigger role button: {attrs:?}"
        );
        assert!(
            attrs.iter().any(|(k, v)| k == "data-nv-pressable" && v.is_empty()),
            "live commit must set data-nv-pressable: {attrs:?}"
        );
    }
}

/// WCAG 2 relative luminance of an sRGB color.
fn luminance(c: Rgba) -> f64 {
    let ch = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.039_28 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

fn contrast(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

const VARIANTS: [ButtonVariant; 5] = [
    ButtonVariant::Primary,
    ButtonVariant::Secondary,
    ButtonVariant::Ghost,
    ButtonVariant::Destructive,
    ButtonVariant::Outline,
];

#[test]
fn every_variant_label_meets_wcag_aa_on_light_and_dark_surfaces() {
    // Transparent variants sit on the surface canvas: white in light, slate/zinc 950 in dark.
    for (dark, canvases) in [
        (false, [Rgba::WHITE, Rgba::rgb(0xF8, 0xFA, 0xFC)]),
        (true, [Rgba::rgb(0x09, 0x09, 0x0B), Rgba::rgb(0x0F, 0x17, 0x2A)]),
    ] {
        for variant in VARIANTS {
            let fill = button_variant_fill(variant, dark);
            let fg = button_variant_fg(variant, dark);
            for canvas in canvases {
                let bg = if fill.a() > 0 { fill } else { canvas };
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.5, "{variant:?} dark={dark}: label contrast {ratio:.2} < 4.5 on {bg:?}");
            }
        }
    }
}

#[test]
fn variant_colors_follow_the_inherited_color_scheme_via_light_dark() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let nodes: Vec<NodeId> = VARIANTS
        .iter()
        .map(|&variant| {
            let n = tx.create();
            tx.edit::<Button>(n).label("Go").variant(variant);
            n
        })
        .collect();
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let css = web.render_ssr(&store).style_css;

    // Outline / Ghost / Secondary labels: light ink first (fallback), then the scheme-aware pair.
    assert!(css.contains("color:#0f172a;color:light-dark(#0f172a,#f1f5f9);"), "{css}");
    assert!(css.contains("border:1px solid;border-color:#cbd5e1;border-color:light-dark(#cbd5e1,#475569);"), "{css}");
    assert!(css.contains("border-color:light-dark(#cbd5e1,#3a4458);"), "{css}");
    assert!(css.contains("background:light-dark(#e2e8f0,#273142);"), "{css}");
    // Primary / Destructive are identical in both schemes: no `light-dark()` noise.
    assert!(css.contains("background:#2563eb;color:#ffffff;border:0 solid transparent;"), "{css}");
    assert!(!css.contains("light-dark(#2563eb"), "{css}");
    // One shared hover / press state layer, in `@layer nv-base`.
    assert_eq!(css.matches(":hover:not(:disabled)").count(), 1, "{css}");
    assert!(css.contains(BUTTON_STATES_CSS), "{css}");
}

#[test]
fn tint_keeps_overriding_scheme_colors() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.edit::<Button>(n)
        .label("Tinted")
        .variant(ButtonVariant::Outline)
        .tint(Some(Rgba::rgb(14, 165, 233)));
    tx.set_children(NodeId::ROOT, &[n]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let css = web.render_ssr(&store).style_css;
    assert!(css.contains("color:var(--nv-button-tint);border:1px solid var(--nv-button-tint);"), "{css}");
    assert!(!css.contains("light-dark(#0f172a"), "{css}");
}
