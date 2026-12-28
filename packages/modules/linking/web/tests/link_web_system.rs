//! Web DOM & SSR tests for [`LinkWebSystem`] (`nativeview-linking-web`), covering `<a>` tag resolution,
//! sanitized `href`, `target` / `rel` (including automatic `noopener noreferrer` on `_blank`),
//! `effective_tab_index` interaction, inline rich paragraphs, and dirty-word-gated DOM sync.

use std::hint::black_box;

use nativeview_backend_web::{SsrDocumentOptions, WebBackend, WebTableSystem};
use nativeview_engine::StoreBackend;
use nativeview_linking::{Link, LinkRel, LinkTarget};
use nativeview_linking_web::{install_linking_web, LinkWebSystem};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{DebugId, Interaction, TextContent, Typography};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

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
        html.contains("<span data-nv-id=\"2\" class=\"nv nv-p"),
        "multi-run paragraph root must render as `<span class=\"nv nv-p ...\">`, got:\n{html}"
    );
    assert!(
        html.contains("<a data-nv-id=\"5\" class=\"nv nv-i")
            && html.contains("href=\"/docs\""),
        "inline link must render as `<a class=\"nv nv-i ...\" href=\"/docs\">`, got:\n{html}"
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

#[test]
fn link_web_system_row_mutations_dirty_words_and_blank_nofollow_combo() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let link = {
        let mut tx = store.tx();
        let link = tx.create();
        tx.set_children(NodeId::ROOT, &[link]);
        tx.edit::<Link>(link)
            .href("https://example.com/start")
            .target(LinkTarget::Blank)
            .rel(LinkRel::NOFOLLOW);
        tx.commit_into(&mut changes);
        link
    };

    let mut web = WebBackend::new();
    install_linking_web(&mut web);
    web.commit(&store, &changes).expect("initial commit");

    let attr = |web: &WebBackend, name: &str| -> Option<String> {
        web.renderer()
            .plugin_attrs(link)
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };

    // Blank | NOFOLLOW -> "noopener noreferrer nofollow".
    assert_eq!(attr(&web, "href").as_deref(), Some("https://example.com/start"));
    assert_eq!(attr(&web, "target").as_deref(), Some("_blank"));
    assert_eq!(attr(&web, "rel").as_deref(), Some("noopener noreferrer nofollow"));

    // Dirty-word gating: mutate ONLY target/rel (Blank -> Default, clear rel); href remains intact
    // while both target and auto-added noopener noreferrer are removed.
    let mut c_target = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Link>(link)
            .target(LinkTarget::Default)
            .rel(LinkRel::EMPTY);
        tx.commit_into(&mut c_target);
    }
    web.commit(&store, &c_target).expect("target/rel mutation");
    assert_eq!(attr(&web, "href").as_deref(), Some("https://example.com/start"));
    assert_eq!(attr(&web, "target"), None);
    assert_eq!(attr(&web, "rel"), None);

    // Mutate href valid -> "" removes href.
    let mut c_empty = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Link>(link).href("");
        tx.commit_into(&mut c_empty);
    }
    web.commit(&store, &c_empty).expect("empty href mutation");
    assert_eq!(attr(&web, "href"), None);

    // Restore valid href, then mutate to an unsafe URL -> removes href.
    let mut c_restore = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Link>(link).href("https://example.com/ok");
        tx.commit_into(&mut c_restore);
    }
    web.commit(&store, &c_restore).expect("restore href");
    assert_eq!(attr(&web, "href").as_deref(), Some("https://example.com/ok"));

    let mut c_unsafe = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Link>(link).href("javascript:alert(1)");
        tx.commit_into(&mut c_unsafe);
    }
    web.commit(&store, &c_unsafe).expect("unsafe href mutation");
    assert_eq!(attr(&web, "href"), None);
}

#[test]
fn link_web_system_rejects_malformed_and_dangerous_url_matrix() {
    let bad_urls = [
        "data:text/html,<script>alert(1)</script>",
        "data:image/svg+xml,<svg onload=alert(1)>",
        "vbscript:msgbox(1)",
        "file:///etc/passwd",
        "//evil.com",
        "/\\evil.com",
        "java\tscript:alert(1)",
        "   ",
    ];
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let nodes: Vec<NodeId> = {
        let mut tx = store.tx();
        let ids: Vec<NodeId> = bad_urls
            .iter()
            .map(|url| {
                let id = tx.create();
                tx.edit::<Link>(id).href(url);
                id
            })
            .collect();
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
        ids
    };

    let mut web = WebBackend::new();
    install_linking_web(&mut web);
    web.commit(&store, &changes).expect("commit matrix");

    for (id, url) in nodes.into_iter().zip(bad_urls) {
        let href = web
            .renderer()
            .plugin_attrs(id)
            .iter()
            .find(|(k, _)| k == "href");
        assert!(href.is_none(), "unsafe URL {url:?} must never produce href attr");
    }
    let html = web.render_ssr(&store).html;
    assert!(!html.contains("href="), "unsafe URL matrix leaked href into SSR: {html}");
}

#[test]
fn web_backend_without_link_web_system_degrades_gracefully() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Link>(n)
            .href("https://example.com")
            .target(LinkTarget::Blank);
        tx.edit::<TextContent>(n).text("Fallback");
        tx.commit_into(&mut changes);
        n
    };

    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit without LinkWebSystem");
    assert_ne!(web.table_registry().resolve_tag(&store, node).0, "a");
    assert!(web.renderer().plugin_attrs(node).is_empty());
    let html = web.render_ssr(&store).html;
    assert!(!html.contains("<a "), "no <a> without LinkWebSystem: {html}");
    assert!(!html.contains("href="), "no href without LinkWebSystem: {html}");
    assert!(html.contains("Fallback"), "text content still renders: {html}");
}

#[test]
fn link_web_system_write_ssr_attrs_is_zero_alloc_on_preallocated_buffer() {
    // Positive control: CountingAlloc must detect a real heap allocation.
    let (_, probe) = count_allocs(|| {
        let v = black_box(vec![1u8; 64]);
        assert_eq!(v.len(), 64);
    });
    assert!(probe >= 1, "CountingAlloc positive probe must observe >= 1 alloc");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (safe, blank_nofollow, unsafe_link) = {
        let mut tx = store.tx();
        let safe = tx.create();
        let blank_nofollow = tx.create();
        let unsafe_link = tx.create();
        tx.set_children(NodeId::ROOT, &[safe, blank_nofollow, unsafe_link]);
        tx.edit::<Link>(safe).href("https://example.com/docs");
        tx.edit::<Link>(blank_nofollow)
            .href("https://example.com/ext")
            .target(LinkTarget::Blank)
            .rel(LinkRel::NOFOLLOW);
        tx.edit::<Link>(unsafe_link).href("javascript:alert(1)");
        tx.commit_into(&mut changes);
        (safe, blank_nofollow, unsafe_link)
    };

    let mut buf = String::with_capacity(512);
    let sys = LinkWebSystem::new();
    let (_, allocs) = count_allocs(|| {
        for id in [safe, blank_nofollow, unsafe_link] {
            buf.clear();
            sys.write_ssr_attrs(&store, id, None, &mut buf);
            black_box(buf.len());
        }
    });
    assert_eq!(
        allocs, 0,
        "LinkWebSystem::write_ssr_attrs must perform 0 heap allocations into a preallocated buffer"
    );

    buf.clear();
    sys.write_ssr_attrs(&store, blank_nofollow, None, &mut buf);
    assert!(buf.contains("href=\"https://example.com/ext\""), "buf={buf}");
    assert!(buf.contains("target=\"_blank\""), "buf={buf}");
    assert!(buf.contains("rel=\"noopener noreferrer nofollow\""), "buf={buf}");
}

#[test]
fn link_web_system_scopes_same_document_fragment_hrefs_with_id_scope() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (skip, ext, main) = {
        let mut tx = store.tx();
        let skip = tx.create();
        let ext = tx.create();
        let main = tx.create();
        tx.set_children(NodeId::ROOT, &[skip, ext, main]);
        tx.edit::<Link>(skip).href("#main-content");
        tx.edit::<TextContent>(skip).text("Skip to content");
        tx.edit::<Link>(ext).href("https://example.com/#section");
        tx.edit::<TextContent>(ext).text("External");
        tx.edit::<DebugId>(main).id("main-content");
        tx.commit_into(&mut changes);
        (skip, ext, main)
    };
    let _ = (skip, ext, main);

    let mut scoped = WebBackend::new().with_id_scope("island-a");
    install_linking_web(&mut scoped);
    let ssr_scoped = scoped.render_ssr(&store);
    assert!(
        ssr_scoped.html.contains("href=\"#island-a--main-content\""),
        "same-document fragment href must match scoped DOM id: {}",
        ssr_scoped.html
    );
    assert!(
        ssr_scoped.html.contains("id=\"island-a--main-content\""),
        "target landmark must carry scoped DOM id: {}",
        ssr_scoped.html
    );
    assert!(
        ssr_scoped.html.contains("href=\"https://example.com/#section\""),
        "external URLs with fragments must remain untouched: {}",
        ssr_scoped.html
    );

    let mut unscoped = WebBackend::new();
    install_linking_web(&mut unscoped);
    let ssr_unscoped = unscoped.render_ssr(&store);
    assert!(
        ssr_unscoped.html.contains("href=\"#main-content\""),
        "unscoped surface must emit raw fragment href: {}",
        ssr_unscoped.html
    );
}
