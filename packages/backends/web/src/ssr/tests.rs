use super::*;
use crate::ssr::ssg::WebSsgDocumentOptions;
use crate::ssr::streaming::{StreamingDocumentOptions, write_document_head};

#[test]
fn stylesheet_links_are_independent_of_head_extra_on_both_paths() {
    let mut opts = SsrDocumentOptions::default().with_stylesheet_link(" \t");
    let mut stream = StreamingDocumentOptions::default().with_stylesheet_link("\n");
    assert_eq!(opts, SsrDocumentOptions::default());
    assert_eq!(stream, StreamingDocumentOptions::default());

    for href in [" /assets/base.css ", "  ", "/theme.css?mode=\"a\"&v=1"] {
        opts = opts.with_stylesheet_link(href);
        stream = stream.with_stylesheet_link(href);
    }
    assert_eq!(opts.stylesheet_links.len(), 2);
    assert_eq!(opts.stylesheet_links, stream.stylesheet_links);
    assert!(opts.head_extra.is_none());
    opts.head_extra = Some("<meta name=\"app\">".into());
    stream.head_extra = opts.head_extra.clone();

    let mut streamed = String::new();
    write_document_head(&stream, "", None, &mut streamed);
    let doc = WebBackend::new().render_ssr_document(&NodeStore::new(), &opts);
    for html in [doc, streamed] {
        assert!(html.contains(concat!(
            "<link rel=\"stylesheet\" href=\"/assets/base.css\">\n",
            "<link rel=\"stylesheet\" href=\"/theme.css?mode=&quot;a&quot;&amp;v=1\">\n",
            "<meta name=\"app\">",
        )));
        assert_eq!(html.matches("rel=\"stylesheet\"").count(), 2);
    }
}

#[test]
fn format_ssr_document_matches_render_ssr_document_byte_for_byte() {
    let mut store = NodeStore::new();
    {
        let mut changes = nativeview_store::ChangeSet::default();
        let mut tx = store.tx();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[child]);
        tx.edit::<TextContent>(child).text("Hello <SSR>");
        tx.commit_into(&mut changes);
    }
    let web = WebBackend::new();
    let opts = SsrDocumentOptions {
        head: Default::default(),
        title: "Docs & Test".to_owned(),
        description: Some("A \"quoted\" description".to_owned()),
        canonical_url: Some("https://nativeview.org/docs/".to_owned()),
        og_image: Some("https://nativeview.org/og.png".to_owned()),
        favicon: Some("/assets/docs/favicon.svg".to_owned()),
        lang: Some("en".to_owned()),
        stylesheet_links: vec!["/site.css".into()],
        external_ssr_css: None,
        head_extra: Some("<style data-extra>body{margin:0}</style>".to_owned()),
        body_scripts: Some("<script>console.log(1)</script>".to_owned()),
        enable_event_replay: true,
        hydration_mode: SsrHydrationMode::Full,
        disable_view_transitions: false,
        style_nonce: Some("abc123".to_owned()),
        ..Default::default()
    };
    let via_render = web.render_ssr_document(&store, &opts);
    let ssr = web.render_ssr(&store);
    let via_format = WebBackend::format_ssr_document(&ssr, &opts);
    assert_eq!(via_format, via_render);
    assert!(via_format.contains("@view-transition{navigation:auto}"));
}

#[test]
fn minify_css_preserves_strings_calc_and_descendant_pseudos() {
    let input = "/* comment */\n.a, .b > :hover {\n  width: calc(100% - 20px);\n  content: \"a : b /* kept */ →\";\n}\n";
    let out = minify_css(input);
    assert_eq!(
        out,
        ".a,.b>:hover{width:calc(100% - 20px);content:\"a : b /* kept */ →\"}"
    );
    assert_eq!(minify_css("div :hover { color: red; }"), "div :hover{color:red}");
}

#[test]
fn external_ssr_stylesheet_links_hashed_css_and_preserves_page_chunk() {
    let ssr = SsrOutput {
        base_css: NV_BASE_RESET_CSS,
        style_css: "@layer nv-s{.n1{color:red}}".to_owned(),
        rule_hashes: vec!["n1".to_owned()],
        html: "<div class=\"nv n1\">hi</div>".to_owned(),
        root_hash: 42,
        discovered_roots: Vec::new(),
    };
    let opts = SsrDocumentOptions {
        title: "External CSS".to_owned(),
        ..Default::default()
    }
    .with_external_ssr_css(ExternalSsrStylesheet {
        href: "/assets/app.0123456789ab.css".to_owned(),
        integrity: Some("sha384-abc".to_owned()),
        rule_hashes: vec!["base1".to_owned(), "base2".to_owned()],
        includes_base_css: true,
    });
    let html = WebBackend::format_ssr_document(&ssr, &opts);
    assert!(!html.contains("<style data-nv-base"), "base CSS is bundled externally");
    assert!(html.contains(
        "<link rel=\"stylesheet\" href=\"/assets/app.0123456789ab.css\" integrity=\"sha384-abc\" crossorigin=\"anonymous\" data-nv-ssr data-nv-hashes=\"base1,base2\">"
    ));
    assert!(html.contains(
        "<style data-nv-ssr-chunk data-nv-hashes=\"n1\">@layer nv-s{.n1{color:red}}</style>"
    ));

    // When all rules are extracted into the external stylesheet (no per-page style_css), zero
    // inline `<style data-nv-ssr*>` tags are emitted.
    let ssr_empty = SsrOutput {
        style_css: String::new(),
        rule_hashes: Vec::new(),
        ..ssr
    };
    let html_empty = WebBackend::format_ssr_document(&ssr_empty, &opts);
    assert!(!html_empty.contains("<style data-nv-ssr"));
    assert!(html_empty.contains("data-nv-ssr data-nv-hashes=\"base1,base2\""));
}

#[test]
fn view_transitions_enabled_by_default_and_opt_out_supported() {
    let store = NodeStore::new();
    let web = WebBackend::new();
    let default_doc = web.render_ssr_document(&store, &SsrDocumentOptions::default());
    assert!(default_doc.contains("@view-transition{navigation:auto}"));
    let opt_out = web.render_ssr_document(
        &store,
        &SsrDocumentOptions {
            disable_view_transitions: true,
            ..Default::default()
        },
    );
    assert!(!opt_out.contains("@view-transition"));
}

#[test]
fn favicon_emits_icon_link_with_inferred_mime_type() {
    let store = NodeStore::new();
    let web = WebBackend::new();

    let svg = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default().with_favicon("/assets/favicon.svg?v=2"),
    );
    assert!(svg.contains("<link rel=\"icon\" type=\"image/svg+xml\" href=\"/assets/favicon.svg?v=2\">"));

    let png = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default().with_favicon("/icon.PNG#top"),
    );
    assert!(png.contains("<link rel=\"icon\" type=\"image/png\" href=\"/icon.PNG#top\">"));

    let ico = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default().with_favicon("/favicon.ico"),
    );
    assert!(ico.contains("<link rel=\"icon\" type=\"image/x-icon\" href=\"/favicon.ico\">"));

    let webp = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default().with_favicon("/icon.webp"),
    );
    assert!(webp.contains("<link rel=\"icon\" type=\"image/webp\" href=\"/icon.webp\">"));

    let unknown = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default().with_favicon("/icon.nvicon"),
    );
    assert!(unknown.contains("<link rel=\"icon\" href=\"/icon.nvicon\">"));

    let blank = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default().with_favicon("   "),
    );
    assert!(!blank.contains("rel=\"icon\""));
}

#[test]
fn ssr_hydration_mode_disables_parent_event_replay_for_islands_only_and_static() {
    let store = NodeStore::new();
    let web = WebBackend::new();

    let full = web.render_ssr_document(
        &store,
        &SsrDocumentOptions {
            enable_event_replay: true,
            ..Default::default()
        },
    );
    assert!(full.contains("data-nv-replay"), "Full mode should emit replay script");

    let islands_only = web.render_ssr_document(
        &store,
        &SsrDocumentOptions {
            enable_event_replay: true,
            ..Default::default()
        }
        .with_hydration_mode(SsrHydrationMode::IslandsOnly),
    );
    assert!(
        !islands_only.contains("data-nv-replay"),
        "IslandsOnly must disable parent #app replay automatically"
    );

    let static_doc = web.render_ssr_document(
        &store,
        &SsrDocumentOptions {
            enable_event_replay: true,
            ..Default::default()
        }
        .with_hydration_mode(SsrHydrationMode::Static),
    );
    assert!(
        !static_doc.contains("data-nv-replay"),
        "Static must disable parent #app replay automatically"
    );
}

#[test]
fn ssg_and_streaming_document_options_share_favicon_helper_and_escaping() {
    let store = NodeStore::new();
    let web = WebBackend::new();

    let ssg = web.render_ssg_app_document(
        &store,
        &WebSsgDocumentOptions::default().with_favicon("/assets/icon.svg?a=1&b=\"2\""),
    );
    assert!(
        ssg.contains("<link rel=\"icon\" type=\"image/svg+xml\" href=\"/assets/icon.svg?a=1&amp;b=&quot;2&quot;\">\n"),
        "{ssg}"
    );

    let ssg_ctl = web.render_ssg_app_document(
        &store,
        &WebSsgDocumentOptions::default().with_favicon("/bad\r\nicon.svg"),
    );
    assert!(!ssg_ctl.contains("rel=\"icon\""), "{ssg_ctl}");

    let stream_opts = StreamingDocumentOptions::default().with_favicon("/favicon.png");
    let mut head = String::new();
    write_document_head(&stream_opts, "", None, &mut head);
    assert!(
        head.contains("<link rel=\"icon\" type=\"image/png\" href=\"/favicon.png\">\n"),
        "{head}"
    );
}

#[test]
fn ssr_emits_css_safe_document_unique_view_transition_names_and_skips_hidden() {
    use nativeview_tables::tables::{
        Display, Layout, SharedTransition, HeroTransitionMode, SharedTransitionRole,
    };
    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    {
        let mut tx = store.tx();
        let hidden_slot = tx.create();
        let hidden_hero = tx.create();
        let first = tx.create();
        let dup = tx.create();
        let unsafe_tag = tx.create();
        let opt_out = tx.create();
        let zoom_dest = tx.create();
        tx.set_children(NodeId::ROOT, &[hidden_slot, first, dup, unsafe_tag, opt_out, zoom_dest]);
        tx.set_children(hidden_slot, &[hidden_hero]);
        tx.edit::<Layout>(hidden_slot).display(Display::None);
        tx.edit::<SharedTransition>(hidden_hero).tag("cover");
        tx.edit::<SharedTransition>(first).tag("cover");
        tx.edit::<SharedTransition>(dup).tag("cover");
        tx.edit::<SharedTransition>(unsafe_tag).tag("photo/42 Hero!");
        tx.edit::<SharedTransition>(opt_out)
            .tag("no-vt")
            .mode(HeroTransitionMode::CrossPlatform);
        tx.edit::<SharedTransition>(zoom_dest)
            .tag("dest-only")
            .role(SharedTransitionRole::ZoomDestination);
        tx.commit_into(&mut changes);
    }

    let web = WebBackend::new();
    let ssr = web.render_ssr(&store);
    // Hidden subtree must not steal the canonical name from the first visible hero.
    assert!(ssr.html.contains("view-transition-name:nv-vt-cover;"), "{}", ssr.html);
    assert!(ssr.html.contains("view-transition-name:nv-vt-cover--dup2;"), "{}", ssr.html);
    assert_eq!(ssr.html.matches("view-transition-name:nv-vt-cover;").count(), 1);
    assert!(ssr.html.contains("view-transition-name:nv-vt-photo-42-hero--"), "{}", ssr.html);
    assert!(!ssr.html.contains("nv-vt-no-vt"), "CrossPlatform opt-out must omit view-transition-name");
    assert!(!ssr.html.contains("nv-vt-dest-only"), "ZoomDestination container must not emit element name");

    // Fragment renderer parity (`WebStoreRenderer::render_ssr`).
    let frag = web.renderer().render_ssr(&store, NodeId::ROOT);
    assert!(frag.contains("view-transition-name:nv-vt-cover;"), "{frag}");
    assert!(frag.contains("view-transition-name:nv-vt-cover--dup2;"), "{frag}");
}

#[test]
fn ssr_document_emits_directional_and_reduced_motion_view_transition_rules() {
    let store = NodeStore::new();
    let web = WebBackend::new();

    // Default (no nonce): emits CSS + `<script data-nv-vt>` directional pageswap/pagereveal handler.
    let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default());
    assert!(doc.contains("@view-transition{navigation:auto}"));
    assert!(doc.contains("prefers-reduced-motion:reduce"));
    assert!(doc.contains(":active-view-transition-type(back)"));
    assert!(doc.contains("html[data-nv-vt-dir=\"back\"]"));
    assert!(doc.contains("<script data-nv-vt>"));

    // Strict-CSP (with `style_nonce`): emits CSS with nonce and omits inline `<script data-nv-vt>`.
    let strict = web.render_ssr_document(
        &store,
        &SsrDocumentOptions::default().with_style_nonce("nonce123"),
    );
    assert!(strict.contains("@view-transition{navigation:auto}"));
    assert!(strict.contains("prefers-reduced-motion:reduce"));
    assert!(!strict.contains("<script data-nv-vt>"));

    // Opt-out disables both CSS and script.
    let disabled = web.render_ssr_document(
        &store,
        &SsrDocumentOptions {
            disable_view_transitions: true,
            ..Default::default()
        },
    );
    assert!(!disabled.contains("@view-transition"));
    assert!(!disabled.contains("<script data-nv-vt>"));
}

#[test]
fn document_head_link_directly_rejects_protocol_relative_empty_authority_and_unsafe_urls() {
    let store = NodeStore::new();
    let web = WebBackend::new();

    for bad in [
        "",
        "   ",
        "//evil.example/a",
        "///evil",
        "\t//evil.example",
        "  //evil.example/a",
        "/\\evil.example/a",
        "\\evil.example/a",
        "https://a.example\\@evil.example",
        "https://",
        "http://",
        "https:///path",
        "https://?q=1",
        "https://#frag",
        "https://exa mple.com",
        "https://user@",
        "https://user@/path",
        "https://user@:8080/path",
        "https://user:pass@evil.example/a.js",
        "https://trusted.example@evil.example/manifest.json",
        "https://a@b@evil.example/a.js",
        "https://@evil.example/a.js",
        "https://user:p@ss@host/",
        "https://:8080/path",
        "https://[]/path",
        "https://[:]/",
        "https://[::::]/",
        "https://[1234567890::]/",
        "https://[2001::db8::1]/",
        "https://[::ffff:999.999.999.999]/",
        "https://[1:2:3:4:5:6:7:8:9]/",
        "https://[...:...]/",
        "https://[::1]junk/path",
        "https://<script>/x",
        "https://a|b/x",
        "https://a^b/x",
        "https://a%2fb/x",
        "https://a\"b/x",
        "https://a'b/x",
        "https://a`b/x",
        "https://\u{200B}/a",
        "https://\u{00AD}/a",
        "https://\u{FEFF}/a",
        "https://a\u{200B}b.example/a",
        "https://\u{2060}/a",
        "https://./a",
        "https://../a",
        "https://example.com:+80/path",
        "https://example.com:99999/path",
        "https://example.com:/path",
        "http:example.com",
        "https:/example.com",
        "javascript:alert(1)",
        " JAVASCRIPT:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>",
        "data:image/png;base64,AAAA",
        "data:image/png;",
        "data:image/svg+xml,<svg/>",
        "file:///etc/passwd",
        "mailto:hi@example.com",
        "tel:+15551234567",
        "blob:https://example.com/id",
        "ftp://example.com/a",
        "\r\n/ok",
        "/ok\r\n",
        "\t/ok",
        "/ok\t",
        "\u{00A0}/ok",
        "\u{00A0}https://cdn.example/a",
        "\u{2000}/ok",
        "\u{3000}/ok",
        "/ok\u{2028}",
        "/bad\x00path",
        "/bad\u{0085}path",
        "/bad\u{009F}path",
        "\u{007F}/ok",
    ] {
        let head = DocumentHead::default()
            .canonical(bad)
            .apple_touch_icon(bad)
            .manifest(bad);
        let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default().with_head(head.clone()));
        let mut streamed = String::new();
        write_document_head(
            &StreamingDocumentOptions::default().with_head(head),
            "",
            None,
            &mut streamed,
        );
        for html in [&doc, &streamed] {
            assert!(!html.contains("rel=\"canonical\""), "canonical accepted {bad:?}: {html}");
            assert!(!html.contains("rel=\"apple-touch-icon\""), "apple-touch-icon accepted {bad:?}: {html}");
            assert!(!html.contains("rel=\"manifest\""), "manifest accepted {bad:?}: {html}");
        }
    }

    let ok_head = DocumentHead::default()
        .canonical("  https://docs.example.com:8443/guide?a=1&b=2  ")
        .apple_touch_icon("http://[::1]:8080/icons/touch.png")
        .manifest("https://bücher.example/a/b:c?q=foo:bar#top");
    let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default().with_head(ok_head));
    assert!(doc.contains(r#"<link rel="canonical" href="https://docs.example.com:8443/guide?a=1&amp;b=2">"#), "{doc}");
    assert!(doc.contains(r#"<link rel="apple-touch-icon" href="http://[::1]:8080/icons/touch.png">"#), "{doc}");
    assert!(doc.contains(r#"<link rel="manifest" href="https://bücher.example/a/b:c?q=foo:bar#top">"#), "{doc}");
}

#[test]
fn document_and_streaming_favicon_helpers_enforce_resource_url_policy() {
    let store = NodeStore::new();
    let web = WebBackend::new();

    for bad in [
        "",
        "   ",
        "javascript:alert(1)",
        "//evil.example/icon.ico",
        "///evil/icon.ico",
        "\t//evil.example/icon.ico",
        "/\\evil.example/icon.ico",
        "https://",
        "https://user@",
        "https://exa mple.com/icon.ico",
        "data:text/html,<script>",
        "data:image/png;",
        "data:image/png;base64",
        "data:image/svg+xml,<svg onload=alert(1)>",
        "file:///etc/passwd",
        "mailto:a@b.com",
        "\u{00A0}/icon.png",
        "\r\n/icon.png",
        "/icon.png\r\n",
        "/icon\u{0085}.png",
    ] {
        let doc_builder = web.render_ssr_document(&store, &SsrDocumentOptions::default().with_favicon(bad));
        let doc_direct_opts = SsrDocumentOptions {
            favicon: Some(bad.to_owned()),
            ..Default::default()
        };
        let doc_direct = web.render_ssr_document(&store, &doc_direct_opts);

        let mut stream_builder = String::new();
        write_document_head(&StreamingDocumentOptions::default().with_favicon(bad), "", None, &mut stream_builder);
        let stream_direct_opts = StreamingDocumentOptions {
            favicon: Some(bad.to_owned()),
            ..Default::default()
        };
        let mut stream_direct = String::new();
        write_document_head(&stream_direct_opts, "", None, &mut stream_direct);

        let ssg_builder = web.render_ssg_app_document(&store, &WebSsgDocumentOptions::default().with_favicon(bad));
        let ssg_direct = web.render_ssg_app_document(
            &store,
            &WebSsgDocumentOptions {
                favicon: Some(bad.to_owned()),
                ..Default::default()
            },
        );

        for html in [&doc_builder, &doc_direct, &stream_builder, &stream_direct, &ssg_builder, &ssg_direct] {
            assert!(!html.contains("rel=\"icon\""), "favicon accepted {bad:?}: {html}");
        }
    }

    for (raw, expected_href) in [
        ("  /assets/favicon.svg?v=2  ", "/assets/favicon.svg?v=2"),
        ("https://cdn.example/icon.png", "https://cdn.example/icon.png"),
        ("data:image/png;base64,iVBORw0KGgo=", "data:image/png;base64,iVBORw0KGgo="),
        ("data:image/webp;base64,AAAA", "data:image/webp;base64,AAAA"),
    ] {
        let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default().with_favicon(raw));
        let needle = format!(r#"href="{expected_href}""#);
        assert!(doc.contains("rel=\"icon\"") && doc.contains(&needle), "valid favicon {raw:?} rejected: {doc}");
    }

    assert!(!crate::is_safe_web_url("data:image/png;"));
    assert!(!crate::is_safe_web_url("data:image/png;base64"));
}

#[test]
fn direct_canonical_url_struct_fields_are_sanitized_in_ssr_and_ssg() {
    let store = NodeStore::new();
    let web = WebBackend::new();

    for bad in [
        "javascript:alert(1)",
        "//evil.example/x",
        "https://user:pass@evil.example/x",
        "https://[:]/",
        "\u{00A0}https://example.com/x",
        "https://<script>/x",
    ] {
        let ssr = web.render_ssr_document(
            &store,
            &SsrDocumentOptions {
                canonical_url: Some(bad.to_owned()),
                ..Default::default()
            },
        );
        let ssg = web.render_ssg_app_document(
            &store,
            &WebSsgDocumentOptions {
                canonical_url: Some(bad.to_owned()),
                ..Default::default()
            },
        );
        assert!(!ssr.contains("rel=\"canonical\""), "SsrDocumentOptions accepted {bad:?}: {ssr}");
        assert!(!ssg.contains("rel=\"canonical\""), "WebSsgDocumentOptions accepted {bad:?}: {ssg}");
        assert!(!ssg.contains("property=\"og:url\""), "WebSsgDocumentOptions og:url accepted {bad:?}: {ssg}");
    }

    let ok_ssr = web.render_ssr_document(
        &store,
        &SsrDocumentOptions {
            canonical_url: Some("  https://bücher.example/docs  ".to_owned()),
            ..Default::default()
        },
    );
    assert!(ok_ssr.contains(r#"<link rel="canonical" href="https://bücher.example/docs">"#), "{ok_ssr}");
    let ok_ssg = web.render_ssg_app_document(
        &store,
        &WebSsgDocumentOptions {
            canonical_url: Some("  https://bücher.example/docs  ".to_owned()),
            ..Default::default()
        },
    );
    assert!(ok_ssg.contains(r#"<link rel="canonical" href="https://bücher.example/docs">"#), "{ok_ssg}");
}
