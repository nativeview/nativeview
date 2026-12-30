use super::*;

#[cfg(feature = "ssr")]
#[test]
fn web_backend_ssr_dedup_css_composite_fast_lane_hydrate_and_hot_patch() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();

    let mut tx = store.tx();
    let card1 = tx.create();
    let card2 = tx.create();
    let heading = tx.create();
    let action = tx.create();
    tx.set_children(NodeId::ROOT, &[card1, card2]);
    tx.set_children(card1, &[heading, action]);

    // Two cards with identical structural styles should deduplicate to the SAME `.n<hash>` class!
    for c in [card1, card2] {
        tx.edit::<Layout>(c)
            .flex_direction(FlexDirection::Row)
            .padding_top(Length::points(12.0))
            .padding_right(Length::points(12.0))
            .padding_bottom(Length::points(12.0))
            .padding_left(Length::points(12.0));
        tx.edit::<Visual>(c)
            .background(Rgba::rgb(15, 23, 42))
            .border_radius(8.0);
    }
    tx.edit::<Interaction>(card1).cursor(CursorKind::Pointer);
    tx.edit::<Responsive>(card1).style_rules(Some(&StyleRules::new(vec![
        StyleRule::new(
            RulePredicate::state(InteractionState::HOVER),
            RowPatch::new().bg(ColorRgba::rgb(30, 64, 175)),
        ),
        StyleRule::new(
            RulePredicate::media(MediaQuery::expanded()),
            RowPatch::new().gap(24.0),
        ),
    ])));
    tx.edit::<Accessibility>(heading)
        .role(Some(AriaRole::Heading))
        .level(Some(1));
    tx.edit::<TextContent>(heading).text("Hello NV02 Web");
    tx.edit::<Typography>(heading).color(Rgba::WHITE).font_size(24.0);
    tx.edit::<DebugId>(heading).test_id("hero-title");
    tx.edit::<Accessibility>(action).role(Some(AriaRole::Button));
    tx.edit::<TextContent>(action).text("Docs");
    tx.commit_into(&mut changes);

    web.commit(&store, &changes).unwrap();

    // Frame 2: COMPOSITE-only mutation on card1 hits the fast lane!
    let mut tx = store.tx();
    tx.edit::<Visual>(card1).opacity(0.8);
    tx.edit::<Transform>(card1).translate_x(12.0);
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).unwrap();
    assert_eq!(web.composite_fast_lane_hits(), 1);

    // SSR emits semantic tags (`<h1>`, `<button>`) + deduplicated CSS + `@media` + `:hover`.
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("<h1 "));
    assert!(ssr.html.contains("Hello NV02 Web"));
    assert!(ssr.html.contains("<button "));
    assert!(ssr.html.contains("Docs"));
    assert!(ssr.html.contains("data-testid=\"hero-title\""));
    assert!(ssr.style_css.contains("cursor:pointer;"));
    assert!(ssr.style_css.contains(":hover"));
    assert!(ssr.style_css.contains("@media"));

    let doc = web.render_ssr_document(
        &store,
        &SsrDocumentOptions {
            title: "NV02 Test".into(),
            enable_event_replay: true,
            ..Default::default()
        },
    );
    assert!(doc.contains("<!doctype html>"));
    assert!(doc.contains("<style data-nv-base>"));
    assert!(doc.contains("<style data-nv-ssr"));

    #[cfg(all(feature = "hydrate", not(target_arch = "wasm32")))]
    {
        // Hydration seeds rule hashes with zero duplicate CSS rules.
        let hydrated = WebBackend::hydrate_from_ssr(&ssr);
        assert!(hydrated.hydration_report().is_clean());
        assert_eq!(
            hydrated.hydration_report().reused_css_rules as usize,
            ssr.rule_hashes.len()
        );
    }

    // Binary `RowPatch` updates NodeStore tables directly and re-renders through the single store path.
    let mut rp = nativeview_store::RowPatch::new();
    rp.set(Typography::LETTER_SPACING, 1.0);
    let mut words = Vec::new();
    assert!(nativeview_store::FlatResource::write_words(&rp, &mut words));
    let view = nativeview_store::RowPatchView::from_words(&words).unwrap();
    let mut tx = store.tx();
    tx.apply_row_patch(heading, view);
    tx.edit::<TextContent>(heading).text("Patched NV02 Web");
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).unwrap();
    let after = web.render_ssr(&store);
    assert!(after.html.contains("Patched NV02 Web"));
    assert!(after.style_css.contains("letter-spacing:1px;"));
}

#[cfg(all(feature = "hydrate", feature = "ssr", not(target_arch = "wasm32")))]
#[test]
fn pre_hydration_press_on_child_text_bubbles_to_interactive_parent_and_drops_stale() {
    use nativeview_abi::{EventBatchBuf, InteractionEvent};
    use crate::CapturedPreHydrationEvent;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let btn = tx.create();
    let label = tx.create();
    tx.set_children(NodeId::ROOT, &[btn]);
    tx.set_children(btn, &[label]);
    tx.edit::<Interaction>(btn).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(label).text("Click Me");
    tx.commit_into(&mut changes);

    let mut ssr_web = WebBackend::new();
    ssr_web.commit(&store, &changes).unwrap();
    let ssr = ssr_web.render_ssr(&store);

    let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
    hydrated.queue_pre_hydration_events(vec![
        CapturedPreHydrationEvent::Press {
            node_id: label,
            x: 10.0,
            y: 12.0,
            age_ms: 25,
        },
        CapturedPreHydrationEvent::Press {
            node_id: label,
            x: 10.0,
            y: 12.0,
            age_ms: 60_000,
        },
    ]);
    hydrated.commit(&store, &changes).unwrap();
    let mut drained = EventBatchBuf::new();
    hydrated.drain_events(&mut drained);
    let validated = drained.as_validated();
    assert_eq!(hydrated.hydration_report().replayed_events, 1);
    assert_eq!(validated.len(), 1);
    let ev = validated.get(0).unwrap();
    assert_eq!(ev.interaction(), Some(InteractionEvent::Press));
    assert_eq!(ev.node(), btn);
}

#[test]
fn base_reset_css_keeps_element_defaults_zero_specificity() {
    let css = crate::NV_BASE_RESET_CSS;
    assert!(css.contains(":where(.nv)"));
    assert!(css.contains(":where(span.nv){display:inline;"));
    assert!(css.contains("max-width:100%}"));
    assert!(css.contains(":where(.nv-sx span.nv){max-width:none}"));
    assert!(css.contains(":where(h1.nv,h2.nv,h3.nv,h4.nv,h5.nv,h6.nv,p.nv,pre.nv){margin:0}"));
    assert!(css.contains(":where(h1.nv,h2.nv,h3.nv,h4.nv,h5.nv,h6.nv){font-size:inherit;font-weight:inherit}"));
    assert!(css.contains(":where(a.nv)"));
    assert!(css.contains(":where(button.nv)"));
    assert!(!css.contains("}span.nv{"));
    assert!(!css.contains("}a.nv{"));
    assert!(!css.contains("}button.nv{"));
    assert!(css.starts_with(
        "@layer nv-base,nv-s,nv-m,nv-cq,nv-mcq,nv-st0,nv-st0-m,nv-st0-cq,nv-st0-mcq,nv-st1,nv-st1-m,nv-st1-cq,nv-st1-mcq,nv-st2,nv-st2-m,nv-st2-cq,nv-st2-mcq,nv-st3,nv-st3-m,nv-st3-cq,nv-st3-mcq,nv-st4,nv-st4-m,nv-st4-cq,nv-st4-mcq,nv-st5,nv-st5-m,nv-st5-cq,nv-st5-mcq,nv-st6,nv-st6-m,nv-st6-cq,nv-st6-mcq,nv-st7,nv-st7-m,nv-st7-cq,nv-st7-mcq,nv-st8,nv-st8-m,nv-st8-cq,nv-st8-mcq;"
    ));

    // A regular `view` with `overflow-x: auto` gets `.nv-sx` (without `.nv-s`) so nested
    // `span.nv` text inside horizontal scrollers is never clamped to `max-width: 100%`.
    let mut store = nativeview_store::NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let ox_view = {
        let mut tx = store.tx();
        let ox = tx.create();
        tx.edit::<Visual>(ox)
            .overflow_x(nativeview_tables::tables::Overflow::Auto)
            .overflow_y(nativeview_tables::tables::Overflow::Auto);
        tx.set_children(NodeId::ROOT, &[ox]);
        tx.commit_into(&mut changes);
        ox
    };
    let resolved = crate::stylesheet::resolve_store_node_style(
        &store,
        ox_view,
        &crate::WebTableRegistry::new(),
        true,
        |_| false,
    );
    assert!(
        resolved.classes.split_whitespace().any(|c| c == "nv-sx")
            && resolved.classes.split_whitespace().any(|c| c == "nv-sy"),
        "overflow_x/y(Auto) view must emit .nv-sx and .nv-sy classes, got: {}",
        resolved.classes
    );
    assert!(
        !resolved.classes.split_whitespace().any(|c| c == "nv-s"),
        "overflow_x/y(Auto) non-Scroll view must not emit .nv-s, got: {}",
        resolved.classes
    );
}

#[test]
fn web_security_sanitizers_block_unsafe_tags_attributes_and_urls() {
    use crate::{is_safe_custom_tag, is_safe_web_attr, is_safe_web_url};

    // URL scheme & control-char smuggling vectors
    assert!(is_safe_web_url("https://example.com/docs"));
    assert!(is_safe_web_url("http://localhost:8080/a"));
    assert!(is_safe_web_url("mailto:hi@example.com"));
    assert!(is_safe_web_url("tel:+15551234567"));
    assert!(is_safe_web_url("/docs/start"));
    assert!(is_safe_web_url("./img.png"));
    assert!(is_safe_web_url("../img.png"));
    assert!(is_safe_web_url("#section"));
    assert!(is_safe_web_url("data:image/png;base64,iVBORw0KGgo="));
    assert!(!is_safe_web_url("javascript:alert(1)"));
    assert!(!is_safe_web_url("java\tscript:alert(1)"));
    assert!(!is_safe_web_url("java\nscript:alert(1)"));
    assert!(!is_safe_web_url("\x01javascript:alert(1)"));
    assert!(!is_safe_web_url("data:image/svg+xml,<svg onload=alert(1)>"));
    assert!(!is_safe_web_url("//evil.example/x.js"));
    assert!(!is_safe_web_url("/\\evil.example/x.js"));
    assert!(!is_safe_web_url("vbscript:msgbox(1)"));

    // Custom tag denylist
    assert!(is_safe_custom_tag("my-widget"));
    assert!(is_safe_custom_tag("article"));
    for bad_tag in [
        "script",
        "SCRIPT",
        "style",
        "iframe",
        "frame",
        "frameset",
        "object",
        "embed",
        "applet",
        "base",
        "meta",
        "link",
        "foreignObject",
        "animate",
        "set",
        "template",
        "noscript",
        "svg",
        "math",
        "1bad",
        "a b",
    ] {
        assert!(!is_safe_custom_tag(bad_tag), "tag {bad_tag} must be rejected");
    }

    // Attribute name & URL-bearing attribute checks
    assert!(is_safe_web_attr("data-state", "open"));
    for tv_attr in [
        "data-nv-focus-group",
        "data-nv-focus-trap",
        "data-nv-spatial-nav",
        "data-nv-next-up",
        "data-nv-next-down",
        "data-nv-next-left",
        "data-nv-next-right",
    ] {
        assert!(is_safe_web_attr(tv_attr, "ks-sidebar"), "{tv_attr}");
    }
    // Non-native focusable elements (`<div role="tab">`, `<a>` without `href`) default to
    // `tabindex="0"` in SSR/DOM; natively focusable `<button>`, `<a href="...">`, and explicit
    // `tab_index(-1)` are unchanged.
    assert_eq!(
        crate::table_system::effective_tab_index("div", false, true, false, None),
        Some(0)
    );
    assert_eq!(
        crate::table_system::effective_tab_index("a", false, true, false, None),
        Some(0)
    );
    assert_eq!(
        crate::table_system::effective_tab_index("a", true, true, false, None),
        None
    );
    assert_eq!(
        crate::table_system::effective_tab_index("button", false, true, false, None),
        None
    );
    assert_eq!(
        crate::table_system::effective_tab_index("div", false, true, true, None),
        None
    );
    assert_eq!(
        crate::table_system::effective_tab_index("div", false, true, false, Some(-1)),
        Some(-1)
    );
    assert!(is_safe_web_attr("aria-label", "Submit"));
    assert!(is_safe_web_attr("href", "https://example.com"));
    assert!(is_safe_web_attr("srcset", "/a.png 1x, https://cdn.example/b.webp 2x"));
    for (k, v) in [
        ("onclick", "alert(1)"),
        ("ONLOAD", "alert(1)"),
        ("is", "x-evil"),
        ("srcdoc", "<script>alert(1)</script>"),
        ("style", "background:url(javascript:alert(1))"),
        ("class", "injected"),
        ("data-nv-id", "999"),
        ("DaTa-Nv-Id", "999"),
        ("data-nv-capture", "1"),
        ("data-nv-ssr", "1"),
        // Island markers and streaming slots come only from their typed tables
        // (`nv.island*`, `StreamBoundary`), never from raw attributes.
        ("data-nv-island", "spoof"),
        ("DATA-NV-ISLAND", "spoof"),
        ("data-nv-hydrate", "load"),
        ("data-nv-hydrated", "true"),
        ("data-nv-island-state", "mounted"),
        ("data-nv-stream-slot", "spoof"),
        ("Data-Nv-Stream-Slot", "spoof"),
        ("attributeName", "href"),
        ("to", "javascript:alert(1)"),
        ("href", "java\tscript:alert(1)"),
        ("src", "data:image/svg+xml,<svg/>"),
        ("formaction", "//evil.com"),
        ("poster", "javascript:alert(1)"),
        ("data", "javascript:alert(1)"),
        ("srcset", "/ok.png 1x, javascript:alert(1) 2x"),
        ("1invalid", "x"),
    ] {
        assert!(
            !is_safe_web_attr(k, v),
            "attr {k}={v} must be rejected"
        );
    }

    // Plain relative paths, query paths, data: srcset, multi-URL ping, data-nv-* prefix,
    // whitespace-padded tags/attrs and raw-text tags.
    assert!(is_safe_web_url("img.png"));
    assert!(is_safe_web_url("docs/guide"));
    assert!(is_safe_web_url("?q=foo:bar"));
    assert!(is_safe_web_attr("srcset", "data:image/png;base64,iVBORw0KGgo= 1x, img.png 2x"));
    assert!(!is_safe_web_attr("srcset", "data:image/png;base64,iVBORw0KGgo=, javascript:alert(1)"));
    assert!(is_safe_web_attr("ping", "https://a.example/p /b/p"));
    assert!(!is_safe_web_attr("ping", "https://a.example/p javascript:alert(1)"));
    assert!(!is_safe_web_attr("ping", "   "));
    assert!(!is_safe_web_attr("data-nv-internal-future", "1"));
    assert!(!is_safe_web_attr(" href", "https://example.com"));
    assert!(!is_safe_web_attr("href ", "https://example.com"));
    for bad in [" div", "div ", "plaintext", "xmp", "textarea", "title"] {
        assert!(!is_safe_custom_tag(bad), "tag {bad:?} must be rejected");
    }
}

#[cfg(feature = "ssr")]
#[test]
fn ssr_sanitizes_font_family_and_clamps_lines() {
    // SSR: font-family CSS injection, </style> breakout, and max_lines clamping
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    let mut tx = store.tx();
    let txt = tx.create();
    let txt_clamped = tx.create();
    let txt_ellipsis = tx.create();
    tx.set_children(NodeId::ROOT, &[txt, txt_clamped, txt_ellipsis]);
    tx.edit::<TextContent>(txt).text("safe");
    tx.edit::<Typography>(txt)
        .font_family(Some(&nativeview_store::TextRes::from("Inter;}</style><script>alert(1)</script>")))
        .max_lines(core::num::NonZeroU16::new(0));
    tx.edit::<TextContent>(txt_clamped).text("clamped");
    tx.edit::<Typography>(txt_clamped).max_lines(core::num::NonZeroU16::new(3));
    tx.edit::<TextContent>(txt_ellipsis).text("single_line_ellipsis_identifier");
    tx.edit::<Typography>(txt_ellipsis)
        .white_space(nativeview_tables::tables::WhiteSpace::NoWrap)
        .max_lines(core::num::NonZeroU16::new(1));
    tx.commit_into(&mut changes);
    web.commit(&store, &changes).unwrap();

    let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default());
    assert!(!doc.contains("<script>alert(1)</script>"));
    assert!(!doc.contains("-webkit-line-clamp:0;"), "None max_lines must not emit broken CSS clamp: {doc}");
    assert_eq!(
        doc.matches("display:-webkit-box").count(),
        1,
        "companion -webkit-box layout CSS must emit only for the multi-line clamped node: {doc}"
    );
    assert!(doc.contains("-webkit-line-clamp:3;"), "Some(3) max_lines must emit clamp: {doc}");
    assert!(
        !doc.contains("-webkit-line-clamp:1;"),
        "max_lines(1) + WhiteSpace::NoWrap must use standard ellipsis instead of -webkit-line-clamp:1: {doc}"
    );
    assert!(
        doc.contains("white-space:nowrap;")
            && doc.contains("display:block;overflow:hidden;text-overflow:ellipsis;"),
        "max_lines(1) + WhiteSpace::NoWrap must emit single-line ellipsis CSS: {doc}"
    );

    // Font-family comments / unbalanced quotes + non-finite flex_grow.
    let mut store2 = NodeStore::new();
    let mut changes2 = ChangeSet::default();
    let mut web2 = WebBackend::new();
    let n2 = {
        let mut tx = store2.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).flex_grow(f32::NAN);
        tx.edit::<Typography>(n)
            .font_family(Some(&nativeview_store::TextRes::from("Inter /* comment */")));
        tx.commit_into(&mut changes2);
        n
    };
    web2.commit(&store2, &changes2).unwrap();
    let css2 = web2.render_ssr(&store2).style_css;
    assert!(!css2.contains("NaN"), "non-finite flex_grow leaked into CSS: {css2}");
    assert!(!css2.contains("/*"), "CSS comment in font_family leaked: {css2}");
    {
        let mut tx = store2.tx();
        tx.edit::<Typography>(n2)
            .font_family(Some(&nativeview_store::TextRes::from("'Unclosed")));
        tx.commit_into(&mut changes2);
    }
    web2.commit(&store2, &changes2).unwrap();
    let css3 = web2.render_ssr(&store2).style_css;
    assert!(!css3.contains("Unclosed"), "unbalanced quote in font_family leaked: {css3}");
}

#[cfg(feature = "ssr")]
#[test]
fn web_typography_explicit_default_color_and_empty_font_family_reset_emit_css() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();

    let mut tx = store.tx();
    let parent = tx.create();
    let child = tx.create();
    tx.set_children(NodeId::ROOT, &[parent]);
    tx.set_children(parent, &[child]);

    tx.edit::<Typography>(parent)
        .color(Rgba::WHITE)
        .font_family(Some(&nativeview_store::TextRes::from("Inter")));
    tx.edit::<TextContent>(child).text("reset");
    // Explicitly write table-default BLACK color and empty font-family to override parent!
    tx.edit::<Typography>(child)
        .color(Rgba::BLACK)
        .font_family(None);
    tx.commit_into(&mut changes);

    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("color:#000000;"),
        "explicit default BLACK color must emit CSS to override parent: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("font-family:initial;"),
        "explicit empty font_family must emit font-family:initial; to reset inherited parent font: {}",
        ssr.style_css
    );
}

#[test]
fn plugin_table_detach_automatically_clears_owned_attrs_and_inner_html() {
    use nativeview_store::{NvTable, TableSlot};
    use crate::{WebSystemCommitCtx, WebTableSystem};

    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.plug", storage = "sparse")]
    struct TestPlug {
        #[effect(paint)]
        flag: u32,
    }

    struct PlugSys;
    impl WebTableSystem for PlugSys {
        fn slot(&self) -> TableSlot {
            TestPlug::slot()
        }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _: &NodeStore, node: NodeId, _: u32) {
            ctx.set_attr(node, "data-plug", "on");
            ctx.set_inner_html(node, "<b>hi</b>".into());
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    web.register_table_system(PlugSys);
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TestPlug>(n).flag(1);
        tx.commit_into(&mut changes);
        n
    };
    web.commit(&store, &changes).unwrap();
    assert_eq!(web.renderer().plugin_attrs(n), &[("data-plug".to_string(), "on".to_string())]);
    assert_eq!(web.renderer().plugin_inner_html(n), Some("<b>hi</b>"));

    // Detaching the plugin table without a custom remove_node impl must still clear all owned state.
    {
        let mut tx = store.tx();
        tx.detach::<TestPlug>(n);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert!(web.renderer().plugin_attrs(n).is_empty());
    assert!(web.renderer().plugin_inner_html(n).is_none());
}

#[cfg(feature = "ssr")]
#[test]
fn css_visibility_emits_visible_hidden_and_omits_inherit() {
    use nativeview_tables::tables::{Visibility, Visual};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).visibility(Visibility::Inherit);
        tx.commit_into(&mut changes);
        n
    };
    web.commit(&store, &changes).unwrap();
    let ssr_inh = web.render_ssr(&store);
    assert!(!ssr_inh.style_css.contains("visibility:"), "Inherit must omit visibility: {}", ssr_inh.style_css);

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(n).visibility(Visibility::Visible);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let ssr_vis = web.render_ssr(&store);
    assert!(ssr_vis.style_css.contains("visibility:visible;"), "Visible must emit visibility:visible: {}", ssr_vis.style_css);

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(n).visibility(Visibility::Hidden);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let ssr_hid = web.render_ssr(&store);
    assert!(ssr_hid.style_css.contains("visibility:hidden;"), "Hidden must emit visibility:hidden: {}", ssr_hid.style_css);

    // Transitioning Hidden -> Inherit must drop `visibility:hidden;`.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(n).visibility(Visibility::Inherit);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    let ssr_back = web.render_ssr(&store);
    assert!(
        !ssr_back.style_css.contains("visibility:"),
        "Hidden -> Inherit must clear visibility: {}",
        ssr_back.style_css
    );

}


#[test]
fn starting_style_class_rules_apply_the_class_and_wrap_a_doubled_selector() {
    use crate::{CssClassNaming, ResolvedNodeStyle};
    let mut out = ResolvedNodeStyle::with_naming(CssClassNaming::Readable);
    out.push_class_rule("nv-a".into(), "opacity:1;".into());
    out.push_starting_style_class_rule("nv-ss-1".into(), "opacity:0;".into());
    assert_eq!(out.classes, "nv-a nv-ss-1");
    assert_eq!(
        out.class_rules[1],
        ("nv-ss-1".to_owned(), "@starting-style{.nv-ss-1.nv-ss-1{opacity:0;}}".to_owned())
    );
}

#[test]
fn dynamic_style_churn_falls_back_to_inline_without_growing_stylesheet() {
    use crate::StyleSheetCache;
    use crate::table_system::WebTableRegistry;
    use nativeview_store::Length;
    use nativeview_tables::tables::{Layout, register_core_tables};

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let spacer = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let registry = WebTableRegistry::new();
    let mut sheet = StyleSheetCache::new();
    let mut inline_hits = 0usize;
    for step in 0..50u32 {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(34.0 * (step as f32 + 1.0)));
        tx.commit_into(&mut changes);
        let res = sheet.resolve_node(&store, spacer, &registry);
        if !res.inline_fallback.is_empty() {
            inline_hits += 1;
        }
    }
    assert!(
        sheet.rule_count() <= 3,
        "continuously mutating spacer height must stop inserting rules after churn threshold, got {} rules",
        sheet.rule_count()
    );
    assert!(
        inline_hits >= 45,
        "subsequent dynamic height mutations must route to inline_fallback, got {inline_hits}"
    );
}

#[cfg(feature = "ssr")]
#[test]
fn base_compositor_moves_to_stylesheet_when_layered_rules_override_compositor() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let web = WebBackend::new();

    let (group, card, hover_fade, media_shift, plain) = {
        let mut tx = store.tx();
        let group = tx.create();
        let card = tx.create();
        let hover_fade = tx.create();
        let media_shift = tx.create();
        let plain = tx.create();
        tx.set_children(NodeId::ROOT, &[group, hover_fade, media_shift, plain]);
        tx.set_children(group, &[card]);

        // Group container + child card with base rotate(1deg) and group-hover rotate(5deg).
        tx.edit::<Interaction>(group).is_group(true);
        tx.edit::<Transform>(card).rotate_deg(1.0);
        tx.edit::<Responsive>(card).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::state(InteractionState::GROUP_HOVER),
                RowPatch::new().rotate(5.0),
            ),
        ])));

        // Node with base opacity(0.6) and :hover opacity(1.0).
        tx.edit::<Visual>(hover_fade).opacity(0.6);
        tx.edit::<Responsive>(hover_fade).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                RowPatch::new().opacity(1.0),
            ),
        ])));

        // Node with base translate_x(4) and @media translate_x(20).
        tx.edit::<Transform>(media_shift).translate_x(4.0);
        tx.edit::<Responsive>(media_shift).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::media(MediaQuery::expanded()),
                RowPatch::new().translate_x(20.0),
            ),
        ])));

        // Plain node with base rotate(2deg) and NO compositor override stays inline for 120 Hz fast lane.
        tx.edit::<Transform>(plain).rotate_deg(2.0);
        tx.edit::<Responsive>(plain).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                RowPatch::new().bg(ColorRgba::rgb(10, 20, 30)),
            ),
        ])));

        tx.commit_into(&mut changes);
        (group, card, hover_fade, media_shift, plain)
    };

    let ssr = web.render_ssr(&store);

    // Helper to extract the opening tag for a node id.
    let opening_tag = |id: NodeId| -> &str {
        let needle = format!("data-nv-id=\"{}\"", id.raw());
        let start = ssr.html.find(&needle).expect("node in html");
        let end = ssr.html[start..].find('>').expect("tag close") + start;
        &ssr.html[start..end]
    };

    let _ = group;
    let card_tag = opening_tag(card);
    assert!(
        !card_tag.contains("style=\""),
        "card with group-hover transform must NOT emit inline style: {card_tag}"
    );
    assert!(
        ssr.style_css.contains("transform:rotate(1deg);"),
        "base rotate(1deg) must be emitted in stylesheet: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("transform:rotate(5deg);"),
        "group-hover rotate(5deg) must be emitted in stylesheet: {}",
        ssr.style_css
    );

    let fade_tag = opening_tag(hover_fade);
    assert!(
        !fade_tag.contains("opacity:"),
        "hover_fade with :hover opacity must NOT emit inline opacity: {fade_tag}"
    );
    assert!(
        ssr.style_css.contains("opacity:0.6;"),
        "base opacity:0.6 must be emitted in stylesheet: {}",
        ssr.style_css
    );

    let media_tag = opening_tag(media_shift);
    assert!(
        !media_tag.contains("transform:"),
        "media_shift with @media transform must NOT emit inline transform: {media_tag}"
    );
    assert!(
        ssr.style_css.contains("transform:translate(4px,0);"),
        "base translate(4px,0) must be emitted in stylesheet: {}",
        ssr.style_css
    );

    let plain_tag = opening_tag(plain);
    assert!(
        plain_tag.contains("style=\"transform:rotate(2deg);\""),
        "node without compositor override keeps inline transform for fast lane: {plain_tag}"
    );
}
