//! Web DOM & SSR tests for [`LinkWebSystem`] (`nve-linking-web`), covering `<a>` tag resolution,
//! sanitized `href`, `target` / `rel` (including automatic `noopener noreferrer` on `_blank`),
//! `effective_tab_index` interaction, inline rich paragraphs, and dirty-word-gated DOM sync.

use nve_backend_web::{SsrDocumentOptions, WebBackend};
use nve_engine::StoreBackend;
use nve_linking::{Link, LinkRel, LinkTarget};
use nve_linking_web::{install_linking_web, LinkWebSystem};
use nve_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nve_tables::tables::{DebugId, Interaction, TextContent, Typography};

#[test]
fn link_web_system_emits_anchor_attrs_target_blank_rel_and_sanitizes_urls() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (safe, blank, parent_rel, unsafe_link) = {
        let mut tx = store.tx();
        let safe = tx.create();
        let blank = tx.create();
        let parent_rel = tx.create();
        let unsafe_link = tx.create();
        tx.set_children(NodeId::ROOT, &[safe, blank, parent_rel, unsafe_link]);

        tx.edit::<Link>(safe).href("https://example.com");
        tx.edit::<TextContent>(safe).text("Docs");

        tx.edit::<Link>(blank)
            .href("https://example.com/new")
            .target(LinkTarget::Blank);
        tx.edit::<TextContent>(blank).text("External");

        tx.edit::<Link>(parent_rel)
            .href("/guide")
            .target(LinkTarget::Parent)
            .rel(LinkRel::NOFOLLOW);

        tx.edit::<Link>(unsafe_link).href("javascript:alert(1)");
        tx.commit_into(&mut changes);
        (safe, blank, parent_rel, unsafe_link)
    };

    let mut web = WebBackend::new();
    install_linking_web(&mut web);
    web.commit(&store, &changes).expect("commit");

    assert_eq!(web.table_registry().resolve_tag(&store, safe), ("a", None));
    assert_eq!(web.table_registry().resolve_tag(&store, blank), ("a", None));
    assert_eq!(web.table_registry().resolve_tag(&store, parent_rel), ("a", None));
    assert_eq!(web.table_registry().resolve_tag(&store, unsafe_link), ("a", None));

    let attr = |web: &WebBackend, id: NodeId, name: &str| -> Option<String> {
        web.renderer()
            .plugin_attrs(id)
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(attr(&web, safe, "href").as_deref(), Some("https://example.com"));
    assert_eq!(attr(&web, safe, "target"), None);
    assert_eq!(attr(&web, safe, "rel"), None);

    assert_eq!(attr(&web, blank, "href").as_deref(), Some("https://example.com/new"));
    assert_eq!(attr(&web, blank, "target").as_deref(), Some("_blank"));
    assert_eq!(attr(&web, blank, "rel").as_deref(), Some("noopener noreferrer"));

    assert_eq!(attr(&web, parent_rel, "href").as_deref(), Some("/guide"));
    assert_eq!(attr(&web, parent_rel, "target").as_deref(), Some("_parent"));
    assert_eq!(attr(&web, parent_rel, "rel").as_deref(), Some("nofollow"));

    assert_eq!(attr(&web, unsafe_link, "href"), None);

    let doc = web.render_ssr_document(&store, &SsrDocumentOptions::default());
    assert!(doc.contains("<a "), "expected <a> in SSR: {doc}");
    assert!(doc.contains("href=\"https://example.com\""), "missing safe href: {doc}");
    assert!(doc.contains("target=\"_blank\""), "missing _blank target: {doc}");
    assert!(doc.contains("rel=\"noopener noreferrer\""), "missing blank rel: {doc}");
    assert!(doc.contains("target=\"_parent\""), "missing _parent target: {doc}");
    assert!(doc.contains("rel=\"nofollow\""), "missing nofollow rel: {doc}");
    assert!(!doc.contains("javascript:"), "unsafe href leaked into SSR: {doc}");

    // Detaching Link removes href/target/rel from mirror attrs.
    let mut detach = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.detach::<Link>(blank);
        tx.commit_into(&mut detach);
    }
    web.commit(&store, &detach).expect("detach");
    assert_eq!(attr(&web, blank, "href"), None);
    assert_eq!(attr(&web, blank, "target"), None);
    assert_eq!(attr(&web, blank, "rel"), None);
}

#[test]
fn ssr_effective_tab_index_skips_tabindex_for_href_anchor_and_adds_for_bare_anchor() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    web.register_table_system(LinkWebSystem);

    {
        let mut tx = store.tx();
        let valid_link = tx.create();
        let bare_link = tx.create();
        tx.set_children(NodeId::ROOT, &[valid_link, bare_link]);

        tx.edit::<DebugId>(valid_link).id("valid-link");
        tx.edit::<Link>(valid_link).href("https://example.com");
        tx.edit::<Interaction>(valid_link).focusable(true);

        tx.edit::<DebugId>(bare_link).id("bare-link");
        tx.edit::<Link>(bare_link).href("");
        tx.edit::<Interaction>(bare_link).focusable(true);

        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("commit");
    let html = web.render_ssr(&store).html;

    let open_tag = |id: &str| -> String {
        let marker = format!("id=\"{id}\"");
        let idx = html.find(&marker).unwrap_or_else(|| panic!("missing {id} in {html}"));
        let start = html[..idx].rfind('<').unwrap();
        let end = html[idx..].find('>').unwrap() + idx + 1;
        html[start..end].to_owned()
    };

    let valid_link_tag = open_tag("valid-link");
    assert!(
        valid_link_tag.starts_with("<a ")
            && valid_link_tag.contains("href=\"https://example.com\"")
            && !valid_link_tag.contains("tabindex="),
        "natively focusable <a href=...> must not emit redundant tabindex: {valid_link_tag}"
    );
    let bare_link_tag = open_tag("bare-link");
    assert!(
        bare_link_tag.starts_with("<a ")
            && !bare_link_tag.contains("href=")
            && bare_link_tag.contains("tabindex=\"0\""),
        "bare <a> without href is not natively focusable and must emit tabindex=0: {bare_link_tag}"
    );
}

#[test]
fn inline_link_inside_multi_run_paragraph_emits_inline_anchor() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    install_linking_web(&mut web);

    {
        let mut tx = store.tx();
        let para = tx.create();
        let plain = tx.create();
        let bold = tx.create();
        let link = tx.create();
        let link_text = tx.create();
        let single = tx.create();

        tx.set_children(NodeId::ROOT, &[para, single]);
        tx.set_children(para, &[plain, bold, link]);
        tx.set_children(link, &[link_text]);

        tx.edit::<TextContent>(para).text("");
        tx.edit::<TextContent>(plain).text("Hello ");
        tx.edit::<Typography>(bold).font_weight(700);
        tx.edit::<TextContent>(bold).text("bold ");
        tx.edit::<Link>(link).href("/docs");
        tx.edit::<Typography>(link).color(Rgba::rgb(37, 99, 235));
        tx.edit::<TextContent>(link_text).text("docs");

        tx.edit::<TextContent>(single).text("Solo");
        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).expect("commit web backend");
    let html = web.render_html(&store);

    assert!(
        html.contains("<span data-nve-id=\"2\" class=\"nve nve-p"),
        "multi-run paragraph root must render as `<span class=\"nve nve-p ...\">`, got:\n{html}"
    );
    assert!(
        html.contains("<a data-nve-id=\"5\" class=\"nve nve-i")
            && html.contains("href=\"/docs\""),
        "inline link must render as `<a class=\"nve nve-i ...\" href=\"/docs\">`, got:\n{html}"
    );
    assert!(
        !html.contains("<p ") && !html.contains("<p>"),
        "must never emit `<p>` tags, got:\n{html}"
    );
    assert!(
        html.contains("Hello ") && html.contains("bold ") && html.contains("docs") && html.contains("Solo"),
        "all inline text runs must appear in SSR markup, got:\n{html}"
    );
}
