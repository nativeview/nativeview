use super::*;
use nativeview_backend_web::{CssClassNaming, WebBackend, stylesheet::resolve_store_node_style};
use nativeview_store::ChangeSet;

#[test]
fn classes_compose_with_core_without_owning_attributes_or_registering_rules() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let attrs = WebElementAttrs::from_pairs(vec![
        ("cLaSs".into(), "override".into()),
        ("style".into(), "display:none".into()),
        ("onClick".into(), "alert(1)".into()),
        ("href".into(), "javascript:alert(1)".into()),
        ("data-name".into(), "A&B".into()),
    ]);
    tx.edit::<WebElement>(node)
        .tag("section")
        .attrs(Some(&attrs));
    tx.commit_into(&mut ChangeSet::default());
    let mut web = WebBackend::new();
    web.register_table_system(WebElementWebSystem);
    let before = web.render_ssr(&store);

    let mut tx = store.tx();
    tx.edit::<WebElement>(node)
        .classes("  card\tTitle\ncard\rtitle\x0csm:w-1/2 [color:var(--ink)] café _card _primary  ");
    tx.commit_into(&mut ChangeSet::default());
    let tokens = "card Title title sm:w-1/2 [color:var(--ink)] café _card _primary";
    let fragment = web.renderer().render_ssr(&store, node);
    assert_eq!(
        fragment,
        format!(r#"<section data-nv-id="2" class="{tokens}" data-name="A&amp;B"></section>"#),
    );
    for mode in [CssClassNaming::Readable, CssClassNaming::Compact] {
        web.set_css_class_naming(mode);
        let ssr = web.render_ssr(&store);
        assert_eq!(
            ssr.html,
            before
                .html
                .replace(r#"class="nv""#, &format!(r#"class="nv {tokens}""#))
        );
        assert_eq!(ssr.style_css, before.style_css);
        assert_eq!(ssr.rule_hashes, before.rule_hashes);
        assert_eq!(
            web.render_ssr_streaming_shell(&store).expect("shell").ssr,
            ssr
        );
    }

    // Exhausting the rule budget must not divert app classes into inline styles.
    let resolved =
        resolve_store_node_style(&store, node, web.renderer().registry(), false, |_| false);
    assert_eq!(resolved.classes, format!("nv {tokens}"));
    assert!(resolved.inline_fallback.is_empty());
}

#[test]
fn class_only_rows_keep_the_default_tag_and_cannot_forge_engine_markers_or_markup() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<WebElement>(node)
        .classes("nv nv-r nv-i nv-s n0123abcd _g _c1 _p1K9p2a bad\0token ok\"x'&</style><script>");
    tx.commit_into(&mut ChangeSet::default());
    let mut web = WebBackend::new();
    web.register_table_system(WebElementWebSystem);
    let escaped = "ok&quot;x&#39;&amp;&lt;/style&gt;&lt;script&gt;";
    assert_eq!(
        web.renderer().render_ssr(&store, node),
        format!(r#"<div data-nv-id="2" class="{escaped}"></div>"#),
    );
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains(&format!(
        r#"<div data-nv-id="2" class="nv {escaped}"></div>"#
    )));
    assert!(!ssr.style_css.contains("script"));

    for empty in ["", " \r\n\t", "nv nv-p"] {
        let mut tx = store.tx();
        tx.edit::<WebElement>(node).classes(empty);
        tx.commit_into(&mut ChangeSet::default());
        assert_eq!(
            web.renderer().render_ssr(&store, node),
            r#"<div data-nv-id="2"></div>"#
        );
        assert!(
            web.render_html(&store)
                .contains(r#"<div data-nv-id="2" class="nv"></div>"#)
        );
    }
}

#[test]
fn long_class_lists_preserve_order_and_filter_reserved_names_without_generating_css() {
    let mut store = NodeStore::new();
    let mut web = WebBackend::new();
    web.register_table_system(WebElementWebSystem);
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());
    let base = web.render_ssr(&store);

    for count in [15, 16, 17, 4096] {
        let tokens = (0..count)
            .map(|i| format!("item-{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        for input in [
            tokens.clone(),
            format!("nv {tokens}\titem-0\n_g\rnv-i _p1K9p2a bad\0class {tokens}"),
        ] {
            let mut tx = store.tx();
            tx.edit::<WebElement>(node).classes(&input);
            tx.commit_into(&mut ChangeSet::default());
            assert_eq!(
                web.renderer().render_ssr(&store, node),
                format!(r#"<div data-nv-id="2" class="{tokens}"></div>"#)
            );
            let ssr = web.render_ssr(&store);
            assert!(ssr.html.contains(&format!(r#"class="nv {tokens}""#)));
            assert_eq!(ssr.style_css, base.style_css);
            assert_eq!(ssr.rule_hashes, base.rule_hashes);
        }
    }
}
