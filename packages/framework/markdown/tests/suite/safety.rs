//! Unsafe URL schemes (`javascript:`, `vbscript:`, non-raster `data:`) never become link nodes,
//! `Link` rows, or callback dispatches — from parsed MDX, programmatic ASTs, or host rewrites.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_linking::Link;
use nativeview_linking_web::install_linking_web;
use nativeview_markdown::{
    BlocksView, MarkdownCallbacks, MarkdownHost, MarkdownHostContext, MarkdownView,
    ResolvedMarkdownLink, provide_markdown_host_context,
};
use nativeview_mdx::{Block, Inline, SourcePos};
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, DebugId, Display, Interaction, Layout,
};
use nativeview_ui::{Appearance, Skin, ThemeConfig, ThemeProvider};
use nativeview_view::{AnyView, ReactiveSurface};
use nativeview_web_html_web::register_web_html_systems;

use crate::rich_text_support::{dfs, key_down, mount, press, text_node};

fn link_hrefs(store: &NodeStore) -> Vec<String> {
    dfs(store)
        .into_iter()
        .filter_map(|id| store.try_row::<Link>(id).map(|l| l.href().to_owned()))
        .collect()
}

fn link_roles(store: &NodeStore) -> usize {
    dfs(store)
        .into_iter()
        .filter(|&id| {
            store
                .try_row::<Accessibility>(id)
                .is_some_and(|a| a.role() == Some(AriaRole::Link))
        })
        .count()
}

const CARDS: &str = "\
<Card title=\"Bad\" href=\"javascript:alert(1)\" />

<Cards>
<Card title=\"Vb\" href=\"vbscript:msgbox(1)\" />
<Card title=\"Good\" href=\"https://example.com\" />
</Cards>

:::cards
::card{title=\"Dir\" href=\"data:text/html,<script>alert(1)</script>\"}
:::
";

#[test]
fn unsafe_card_hrefs_render_inert_regions() {
    let pressed: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = Rc::clone(&pressed);
    let (mut surface, _backend) = mount(720.0, move || {
        let cbs = MarkdownCallbacks::new().with_on_link(move |h| log.borrow_mut().push(h.into()));
        MarkdownView::new(CARDS.to_owned()).callbacks(Some(cbs))
    });
    let store = surface.store();
    assert_eq!(link_hrefs(store), ["https://example.com"]);
    assert_eq!(link_roles(store), 1, "only the safe card is a link");

    for tid in ["md-card-md-0-0", "md-card-md-1-0", "md-card-md-2-0"] {
        let card = store.get_by_test_id(tid).expect(tid);
        let a11y = store.try_row::<Accessibility>(card).expect("card a11y");
        assert_eq!(a11y.role(), Some(AriaRole::Region), "{tid}");
        assert!(
            store
                .try_row::<Interaction>(card)
                .is_none_or(|i| !i.focusable()),
            "{tid} is not focusable"
        );
    }
    for tid in ["md-card-md-0-0", "md-card-md-1-0", "md-card-md-2-0"] {
        let card = surface.store().get_by_test_id(tid).expect(tid);
        press(&mut surface, card);
        key_down(&mut surface, card, "Enter");
    }
    assert!(pressed.borrow().is_empty(), "{:?}", pressed.borrow());

    let good = surface
        .store()
        .get_by_test_id("md-card-md-1-1")
        .expect("good card");
    press(&mut surface, good);
    key_down(&mut surface, good, "Enter");
    assert_eq!(
        pressed.borrow().as_slice(),
        ["https://example.com", "https://example.com"]
    );
}

fn unsafe_ast() -> Vec<Block> {
    vec![Block::Paragraph {
        content: vec![
            Inline::Link {
                text: vec![Inline::Text("js label".into())],
                url: "javascript:alert(1)".into(),
                title: None,
                pos: SourcePos::new(1, 1),
            },
            Inline::Text(" ".into()),
            Inline::Autolink {
                url: "vbscript:msgbox(1)".into(),
                pos: SourcePos::new(1, 20),
            },
            Inline::Text(" ".into()),
            Inline::Image {
                alt: "svg alt".into(),
                url: "data:image/svg+xml,<svg onload=alert(1)/>".into(),
                title: None,
                width: None,
                height: None,
                pos: SourcePos::new(1, 40),
            },
            Inline::Text(" ".into()),
            Inline::Link {
                text: vec![Inline::Text("rewritten".into())],
                url: "/rewrite-me".into(),
                title: None,
                pos: SourcePos::new(1, 60),
            },
        ],
        line: 1,
    }]
}

/// Host rewriting one safe raw href into a `javascript:` target.
struct RewritingHost;
impl MarkdownHost for RewritingHost {
    fn resolve_link(&self, raw_href: &str) -> ResolvedMarkdownLink {
        let href = if raw_href == "/rewrite-me" {
            "JavaScript:alert(2)".to_owned()
        } else {
            raw_href.to_owned()
        };
        ResolvedMarkdownLink::external(href)
    }
}

#[test]
fn programmatic_and_host_rewritten_unsafe_urls_render_as_plain_text() {
    let pressed: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = Rc::clone(&pressed);
    let (mut surface, _backend) = mount(720.0, move || {
        provide_markdown_host_context(MarkdownHostContext::new(RewritingHost));
        let cbs = MarkdownCallbacks::new()
            .with_on_link(move |h| log.borrow_mut().push(h.into()))
            .with_custom_block(|block| {
                matches!(block, Block::ThematicBreak { .. })
                    .then(|| AnyView::new(BlocksView::new(unsafe_ast(), "ast".into())))
            });
        // The custom-block hook swaps the parsed rule for the programmatic AST.
        MarkdownView::new("---".to_owned()).callbacks(Some(cbs))
    });
    let store = surface.store();
    assert!(link_hrefs(store).is_empty(), "{:?}", link_hrefs(store));
    assert_eq!(link_roles(store), 0);
    // Link labels and autolink URLs stay readable as plain text; the unsafe image falls back to
    // its alt text.
    for text in ["js label", "vbscript:msgbox(1)", "svg alt", "rewritten"] {
        let id = text_node(surface.store(), text);
        press(&mut surface, id);
        key_down(&mut surface, id, "Enter");
    }
    assert!(pressed.borrow().is_empty(), "{:?}", pressed.borrow());
}

#[test]
fn sanitized_html_subset_renders_and_toggles_details_while_neutralizing_xss() {
    let md = concat!(
        "Press <kbd onclick=\"alert(1)\">Ctrl+K</kbd>, ",
        "<u>under</u>, <mark>note</mark>, H<sub>2</sub>O, x<sup>2</sup> ",
        "<img src=\"https://example.com/a.png\" alt=\"ok\" width=\"160\" height=\"80\" onerror=\"alert(2)\" /> ",
        "<img src=\"javascript:alert(3)\" alt=\"evil\" />",
        "<script>alert(4)</script>\n\n",
        "<details ontoggle=\"alert(5)\">\n",
        "<summary onclick=\"alert(6)\">Expand me</summary>\n\n",
        "Hidden paragraph.\n\n",
        "<details open>\n<summary>Inner open</summary>\n\nInner text.\n</details>\n",
        "</details>\n"
    );

    let (mut surface, mut backend) = mount(720.0, move || MarkdownView::new(md.to_owned()));
    let store = surface.store();

    // Safe inline HTML elements mount their expected text nodes.
    let _ = text_node(store, "Ctrl+K");
    let _ = text_node(store, "under");
    let _ = text_node(store, "note");
    let _ = text_node(store, "Expand me");

    // XSS payloads never appear anywhere in mounted text nodes or links.
    assert!(link_hrefs(store).is_empty());
    for id in dfs(store) {
        if let Some(tc) = store.try_row::<nativeview_tables::tables::TextContent>(id) {
            let t = tc.text();
            assert!(!t.contains("alert("), "XSS leaked into text node: {t}");
            assert!(!t.contains("javascript:"), "js URL leaked: {t}");
            assert!(!t.contains("onerror"), "handler leaked: {t}");
        }
    }

    // Closed outer `<details>` hides its body until the summary is pressed.
    assert!(
        surface
            .store()
            .get_by_test_id("md-details-body-md-1")
            .is_err(),
        "closed details body should not be mounted initially"
    );
    let summary = surface
        .store()
        .get_by_test_id("md-details-summary-md-1")
        .expect("details summary");
    press(&mut surface, summary);
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit open");
    assert!(
        surface
            .store()
            .get_by_test_id("md-details-body-md-1")
            .is_ok(),
        "details body mounts after toggling summary"
    );
    // Nested `<details open>` inside is already expanded.
    let _ = text_node(surface.store(), "Hidden paragraph.");
    let _ = text_node(surface.store(), "Inner text.");

    // Pressing again collapses it.
    press(&mut surface, summary);
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("commit closed");
    assert!(
        surface
            .store()
            .get_by_test_id("md-details-body-md-1")
            .is_err(),
        "details body unmounts after second toggle"
    );
}

fn opening_tag_for_test_id<'a>(html: &'a str, tid: &str) -> &'a str {
    let needle = format!("data-testid=\"{tid}\"");
    let at = html
        .find(&needle)
        .unwrap_or_else(|| panic!("missing `{needle}` in SSR HTML: {html}"));
    let start = html[..at]
        .rfind('<')
        .unwrap_or_else(|| panic!("missing tag start before `{needle}`: {html}"));
    let end = html[at..]
        .find('>')
        .map(|rel| at + rel + 1)
        .unwrap_or_else(|| panic!("missing tag end after `{needle}`: {html}"));
    &html[start..end]
}

fn has_open_attr(opening_tag: &str) -> bool {
    opening_tag.contains(" open ") || opening_tag.ends_with(" open>")
}

#[test]
fn details_web_ssr_emits_open_attribute_initially_and_after_toggle() {
    let md = concat!(
        "<details>\n<summary>Closed one</summary>\n\nClosed body.\n</details>\n\n",
        "<details open>\n<summary>Open one</summary>\n\nOpen body.\n</details>\n"
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::LIGHT);
        ThemeProvider::new()
            .theme(theme)
            .children(MarkdownView::new(md.to_owned()))
    });
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    install_linking_web(&mut web);
    surface
        .commit_to(FrameId(1), &mut web)
        .expect("initial web commit");

    let ssr1 = web.render_ssr(surface.store()).html;
    let closed_tag = opening_tag_for_test_id(&ssr1, "md-details-md-0");
    let open_tag = opening_tag_for_test_id(&ssr1, "md-details-md-1");
    assert!(closed_tag.starts_with("<details "), "{closed_tag}");
    assert!(open_tag.starts_with("<details "), "{open_tag}");
    assert!(
        !has_open_attr(closed_tag),
        "closed <details> must omit open attr: {closed_tag}"
    );
    assert!(
        has_open_attr(open_tag),
        "initially-open <details open> must emit open attr: {open_tag}"
    );

    // Toggling the closed `<details>` open must emit `open` on Web SSR.
    let summary = surface
        .store()
        .get_by_test_id("md-details-summary-md-0")
        .expect("closed summary");
    press(&mut surface, summary);
    surface
        .commit_to(FrameId(2), &mut web)
        .expect("toggled open web commit");
    let ssr2 = web.render_ssr(surface.store()).html;
    let toggled_open_tag = opening_tag_for_test_id(&ssr2, "md-details-md-0");
    assert!(
        has_open_attr(toggled_open_tag),
        "expanded <details> must emit open attr after toggle: {toggled_open_tag}"
    );

    // Toggling back closed must remove `open` again.
    press(&mut surface, summary);
    surface
        .commit_to(FrameId(3), &mut web)
        .expect("toggled closed web commit");
    let ssr3 = web.render_ssr(surface.store()).html;
    let toggled_closed_tag = opening_tag_for_test_id(&ssr3, "md-details-md-0");
    assert!(
        !has_open_attr(toggled_closed_tag),
        "collapsed <details> must omit open attr after closing: {toggled_closed_tag}"
    );
}

#[test]
fn details_space_key_toggles_and_chevron_is_aria_hidden() {
    let md = "<details>\n<summary>Keyboard toggle</summary>\n\nHidden details.\n</details>\n";
    let (mut surface, mut backend) = mount(720.0, move || MarkdownView::new(md.to_owned()));
    let store = surface.store();

    let chevron = dfs(store)
        .into_iter()
        .find(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == "md-details-chevron")
        })
        .expect("details chevron node");
    assert!(
        store
            .try_row::<Accessibility>(chevron)
            .is_some_and(|a| a.hidden()),
        "decorative disclosure chevron must be aria-hidden"
    );

    let summary = store
        .get_by_test_id("md-details-summary-md-0")
        .expect("details summary");
    assert_eq!(
        store
            .try_row::<Accessibility>(summary)
            .and_then(|a| a.expanded()),
        Some(AriaTriState::False)
    );
    assert!(store.get_by_test_id("md-details-body-md-0").is_err());

    key_down(&mut surface, summary, " ");
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit space open");
    assert!(
        surface
            .store()
            .get_by_test_id("md-details-body-md-0")
            .is_ok(),
        "Space key must expand <summary> on native hosts"
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(summary)
            .and_then(|a| a.expanded()),
        Some(AriaTriState::True)
    );

    key_down(&mut surface, summary, " ");
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("commit space close");
    assert!(
        surface
            .store()
            .get_by_test_id("md-details-body-md-0")
            .is_err(),
        "second Space key must collapse <summary>"
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Accessibility>(summary)
            .and_then(|a| a.expanded()),
        Some(AriaTriState::False)
    );
}

#[test]
fn sub_and_sup_produce_nonzero_opposite_baseline_shifts_and_kbd_is_inline_box() {
    let md = "H<sub>2</sub>O and x<sup>3</sup> plus <kbd>Ctrl+K</kbd>\n";
    let (surface, backend) = mount(720.0, move || MarkdownView::new(md.to_owned()));
    let store = surface.store();
    let root = store
        .get_by_test_id("md-inlines")
        .expect("inline paragraph root");
    let paragraphs = backend.scene().paragraphs().expect("paragraph store");
    let slab = paragraphs.text_slab();
    let runs = paragraphs.paragraph_runs_slice(root);
    let find_run = |needle: &str| {
        runs.iter()
            .find(|r| {
                let s = r.text_off.0 as usize;
                &slab[s..s + r.text_len.0 as usize] == needle.as_bytes()
            })
            .unwrap_or_else(|| panic!("missing compiled run `{needle}`"))
    };

    let sub_run = find_run("2");
    let sup_run = find_run("3");
    assert!(
        sub_run.baseline_shift < 0.0,
        "<sub> must produce a negative baseline_shift, got {}",
        sub_run.baseline_shift
    );
    assert!(
        sup_run.baseline_shift > 0.0,
        "<sup> must produce a positive baseline_shift, got {}",
        sup_run.baseline_shift
    );

    let kbd = dfs(store)
        .into_iter()
        .find(|&id| {
            store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == "md-kbd")
        })
        .expect("<kbd> box node");
    assert!(
        !store.is_inline(kbd) && store.is_inline_box(kbd),
        "<kbd> must render as an inline layout box so border/padding/radius apply on native hosts"
    );
}

#[test]
fn clicking_link_inside_summary_navigates_without_toggling_details() {
    let pressed: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = Rc::clone(&pressed);
    let md = "<details>\n<summary>See [the guide](https://example.com/guide)</summary>\n\nSecret body.\n</details>\n";
    let (mut surface, mut backend) = mount(720.0, move || {
        let cbs = MarkdownCallbacks::new().with_on_link(move |h| log.borrow_mut().push(h.into()));
        MarkdownView::new(md.to_owned()).callbacks(Some(cbs))
    });

    let link_text = text_node(surface.store(), "the guide");
    let link_node = dfs(surface.store())
        .into_iter()
        .find(|&id| {
            surface
                .store()
                .try_row::<Accessibility>(id)
                .is_some_and(|a| a.role() == Some(AriaRole::Link))
        })
        .expect("link node inside summary");
    press(&mut surface, link_text);
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit link click");
    assert_eq!(
        pressed.borrow().as_slice(),
        ["https://example.com/guide"],
        "link callback must fire"
    );
    assert!(
        surface
            .store()
            .get_by_test_id("md-details-body-md-0")
            .is_err(),
        "clicking a link inside <summary> must not toggle <details>"
    );

    // Space on a focused link inside `<summary>` must not bubble and toggle `<details>`.
    key_down(&mut surface, link_node, " ");
    key_down(&mut surface, link_text, " ");
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("commit link space");
    assert!(
        surface
            .store()
            .get_by_test_id("md-details-body-md-0")
            .is_err(),
        "Space on a nested link inside <summary> must keep <details> closed"
    );

    let summary = surface
        .store()
        .get_by_test_id("md-details-summary-md-0")
        .expect("details summary");
    press(&mut surface, summary);
    surface
        .commit_to(FrameId(4), &mut backend)
        .expect("commit summary click");
    assert!(
        surface
            .store()
            .get_by_test_id("md-details-body-md-0")
            .is_ok(),
        "clicking <summary> outside the link still opens <details>"
    );
    assert_eq!(pressed.borrow().as_slice(), ["https://example.com/guide"]);
}

fn declared_css_for_node(html: &str, style_css: &str, node_id: u32) -> String {
    let needle = format!("data-nv-id=\"{node_id}\"");
    let at = html
        .find(&needle)
        .unwrap_or_else(|| panic!("missing `{needle}` in SSR HTML: {html}"));
    let start = html[..at]
        .rfind('<')
        .unwrap_or_else(|| panic!("missing tag start before `{needle}`"));
    let end = html[at..]
        .find('>')
        .map(|rel| at + rel + 1)
        .unwrap_or_else(|| panic!("missing tag end after `{needle}`"));
    let tag = &html[start..end];
    let mut out = String::new();
    if let Some(s) = tag.find("style=\"") {
        let rest = &tag[s + 7..];
        if let Some(e) = rest.find('"') {
            out.push_str(&rest[..e]);
            out.push(';');
        }
    }
    if let Some(c) = tag.find("class=\"") {
        let rest = &tag[c + 7..];
        if let Some(e) = rest.find('"') {
            for cls in rest[..e].split_ascii_whitespace() {
                let selector = format!(".{cls}{{");
                if let Some(pos) = style_css.find(&selector) {
                    let body = &style_css[pos + selector.len()..];
                    if let Some(close) = body.find('}') {
                        out.push_str(&body[..close]);
                        out.push(';');
                    }
                }
            }
        }
    }
    out
}

#[test]
fn link_containing_kbd_uses_inline_block_and_preserves_spaces_on_web_ssr() {
    let md = "[Press <kbd>Esc</kbd> now](https://example.com) and <kbd>Ctrl + **K**</kbd>\n";
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::LIGHT);
        ThemeProvider::new()
            .theme(theme)
            .children(MarkdownView::new(md.to_owned()))
    });
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    install_linking_web(&mut web);
    surface
        .commit_to(FrameId(1), &mut web)
        .expect("web commit for link+kbd");

    let ssr = web.render_ssr(surface.store());
    for expected in ["Press ", " now", "Ctrl + ", "Esc", "K"] {
        assert!(
            ssr.html.contains(expected),
            "Web SSR must preserve `{expected}`: {}",
            ssr.html
        );
    }

    let store = surface.store();
    let nested_rows: Vec<_> = dfs(store)
        .into_iter()
        .filter(|&id| {
            let is_inline_text = store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.slot() == "md-inline-text");
            let parent_is_boxed = store.parent(id).is_some_and(|p| {
                store
                    .try_row::<DebugId>(p)
                    .is_some_and(|d| matches!(d.slot(), "md-link" | "md-kbd"))
            });
            is_inline_text && parent_is_boxed
        })
        .collect();
    assert!(
        nested_rows.len() >= 2,
        "expected nested inline-text rows inside boxed link and <kbd>, found {}",
        nested_rows.len()
    );
    for id in nested_rows {
        assert_eq!(
            store.try_row::<Layout>(id).map(|l| l.display()),
            Some(Display::InlineBlock),
            "nested mixed_row must use Display::InlineBlock"
        );
        let decls = declared_css_for_node(&ssr.html, &ssr.style_css, id.raw());
        assert!(
            decls.contains("display:inline-block"),
            "Web SSR for nested mixed_row must emit display:inline-block, got `{decls}`"
        );
        assert!(
            !decls.contains("display:inline-flex"),
            "Web SSR for nested mixed_row must not emit display:inline-flex, got `{decls}`"
        );
    }
}
