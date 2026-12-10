//! Unsafe URL schemes (`javascript:`, `vbscript:`, non-raster `data:`) never become link nodes,
//! `Link` rows, or callback dispatches — from parsed MDX, programmatic ASTs, or host rewrites.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_linking::Link;
use nativeview_markdown::{
    BlocksView, MarkdownCallbacks, MarkdownHost, MarkdownHostContext, MarkdownView,
    ResolvedMarkdownLink, provide_markdown_host_context,
};
use nativeview_mdx::{Block, Inline, SourcePos};
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction};
use nativeview_view::AnyView;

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
