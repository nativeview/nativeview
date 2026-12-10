//! Keyboard activation of links / heading anchors, struck-link decoration, empty-label links,
//! widget-adjacent whitespace, inline-code host overrides, code gutters, and Web SSR markup.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, SurfaceId, TimestampUs,
};
use nativeview_backend_web::WebBackend;
use nativeview_linking_web::install_linking_web;
use nativeview_markdown::{
    BlocksView, MarkdownCallbacks, MarkdownHost, MarkdownHostContext, MarkdownView,
    provide_markdown_host_context,
};
use nativeview_mdx::{Block, Inline, SourcePos};
use nativeview_reactive::LocalSignal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Layout, TextDecoration};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{AnyView, Node, Prop, ReactiveSurface, Text, View};
use nativeview_web_html_web::register_web_html_systems;

use crate::rich_text_support::{
    all_by_test_id, ancestor_where, compiled_text, dfs, key_down, mount, paragraph_root_of,
    text_node,
};

type Log = Rc<RefCell<Vec<String>>>;

fn key_down_with(surface: &mut ReactiveSurface, id: NodeId, key: &str, flags: EventFlags) {
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: id,
        timestamp: TimestampUs(1),
        key,
        code: "",
        flags,
        key_code: 0,
    });
    surface.dispatch_events(batch.as_validated());
}

fn link_of(store: &nativeview_store::NodeStore, text: &str) -> NodeId {
    let run = text_node(store, text);
    ancestor_where(store, run, |id| {
        store
            .try_row::<Accessibility>(id)
            .is_some_and(|a| a.role() == Some(AriaRole::Link))
    })
    .unwrap_or_else(|| panic!("`{text}` inside a link"))
}

#[test]
fn enter_activates_focused_links_and_heading_anchors() {
    let log: Log = Rc::default();
    let sink = Rc::clone(&log);
    let (mut surface, _backend) = mount(720.0, move || {
        let cbs = MarkdownCallbacks::new().with_on_link(move |h| sink.borrow_mut().push(h.into()));
        MarkdownView::new(
            "## Intro\n\nSee [the guide](https://g.dev) or <https://a.dev>.\n".to_owned(),
        )
        .callbacks(Some(cbs))
    });
    let guide = link_of(surface.store(), "the guide");
    let auto = link_of(surface.store(), "https://a.dev");
    let anchor = surface
        .store()
        .get_by_test_id("md-heading-anchor-intro")
        .expect("anchor");

    key_down_with(&mut surface, guide, "Enter", EventFlags::MOD_SHIFT);
    key_down(&mut surface, guide, " ");
    key_down(&mut surface, guide, "a");
    assert!(log.borrow().is_empty(), "only unmodified Enter activates");

    key_down(&mut surface, guide, "Enter");
    key_down(&mut surface, auto, "Enter");
    key_down(&mut surface, anchor, "Enter");
    assert_eq!(
        log.borrow().as_slice(),
        ["https://g.dev", "https://a.dev", "#intro"]
    );
}

#[test]
fn struck_links_keep_underline_and_empty_labels_fall_back_to_url() {
    // `[](url)` parses with empty text; a formatting-only label (`Strong([])`) comes from
    // programmatic ASTs, swapped in for the rule via the custom-block hook.
    let formatted_only = vec![Block::Paragraph {
        content: vec![Inline::Link {
            text: vec![
                Inline::Strong(Vec::new()),
                Inline::Emphasis(vec![Inline::Text(String::new())]),
            ],
            url: "https://formatted.dev".into(),
            title: None,
            pos: SourcePos::new(1, 1),
        }],
        line: 1,
    }];
    let (surface, backend) = mount(720.0, move || {
        let cbs = MarkdownCallbacks::new().with_custom_block(move |b| {
            matches!(b, Block::ThematicBreak { .. })
                .then(|| AnyView::new(BlocksView::new(formatted_only.clone(), "ast".into())))
        });
        MarkdownView::new(
            "[~~old~~ api](https://x.dev) and [](https://empty.dev)\n\n---\n".to_owned(),
        )
        .callbacks(Some(cbs))
    });
    let store = surface.store();
    let root = paragraph_root_of(store, "old");
    let paragraphs = backend.scene().paragraphs().expect("paragraphs");
    let slab = paragraphs.text_slab();
    let old = paragraphs
        .paragraph_runs_slice(root)
        .iter()
        .find(|r| {
            let s = r.text_off.0 as usize;
            &slab[s..s + r.text_len.0 as usize] == b"old"
        })
        .expect("struck link run");
    let both = TextDecoration::LINE_THROUGH
        .union(TextDecoration::UNDERLINE)
        .bits();
    assert_eq!(
        old.text_decoration & both,
        both,
        "struck link keeps its underline"
    );
    assert_eq!(
        compiled_text(&backend, root),
        "old api and https://empty.dev"
    );

    for url in ["https://empty.dev", "https://formatted.dev"] {
        let link = link_of(store, url);
        assert_eq!(
            store
                .try_row::<Accessibility>(link)
                .map(|a| a.label().to_owned()),
            Some(url.to_owned()),
            "{url}"
        );
    }
}

#[test]
fn widget_adjacent_edge_spaces_survive_on_headless_and_web() {
    let src = "Before ![logo](/logo.png) after\n";
    let (surface, _backend) = mount(720.0, move || MarkdownView::new(src.to_owned()));
    let store = surface.store();
    let segments = all_by_test_id(store, "md-inline-segment");
    assert_eq!(segments.len(), 2);
    assert_eq!(paragraph_root_of(store, "Before\u{a0}"), segments[0]);
    assert_eq!(paragraph_root_of(store, "\u{a0}after"), segments[1]);

    let html = web_ssr(move || MarkdownView::new(src.to_owned())).0;
    for edge in ["Before\u{a0}", "\u{a0}after"] {
        let escaped = edge.replace('\u{a0}', "&nbsp;");
        let numeric = edge.replace('\u{a0}', "&#160;");
        assert!(
            html.contains(edge) || html.contains(&escaped) || html.contains(&numeric),
            "`{edge}` must keep its no-break space: {html}"
        );
    }
}

/// Host overriding inline code only once its "index" has loaded, tracked via a revision signal.
struct LazyIndexHost {
    loaded: Rc<Cell<bool>>,
    rev: LocalSignal<u64>,
}
impl MarkdownHost for LazyIndexHost {
    fn render_inline_code(&self, code: &str, _font_size: Prop<u32>) -> Option<AnyView> {
        (self.loaded.get() && code == "Sym")
            .then(|| AnyView::new(Node::new().test_id("host-sym").child(Text("Sym"))))
    }

    fn inline_code_revision(&self) -> u64 {
        self.rev.get()
    }
}

#[test]
fn unresolved_inline_code_stays_in_the_paragraph_until_the_host_resolves_it() {
    let loaded = Rc::new(Cell::new(false));
    let rev_holder: Rc<Cell<Option<LocalSignal<u64>>>> = Rc::default();
    let (host_loaded, rev_in) = (Rc::clone(&loaded), Rc::clone(&rev_holder));
    let (mut surface, mut backend) = mount(720.0, move || {
        let rev = LocalSignal::new(0u64);
        rev_in.set(Some(rev));
        provide_markdown_host_context(MarkdownHostContext::new(LazyIndexHost {
            loaded: host_loaded,
            rev,
        }));
        MarkdownView::new("Use `Sym` and `plain` here.\n".to_owned())
    });
    let root = surface
        .store()
        .get_by_test_id("md-inlines")
        .expect("paragraph");
    assert!(
        surface.store().is_inline_context_root(root),
        "one paragraph, no split"
    );
    assert!(surface.store().get_by_test_id("host-sym").is_err());

    loaded.set(true);
    let rev = rev_holder.get().expect("revision signal");
    surface.in_root_scope(|| rev.set(1));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2");
    let store = surface.store();
    assert!(
        store.get_by_test_id("host-sym").is_ok(),
        "re-rendered with override"
    );
    let row = store.get_by_test_id("md-inlines").expect("row");
    assert!(
        !store.is_inline_context_root(row),
        "override splits into a mixed row"
    );
    assert_eq!(
        paragraph_root_of(store, "plain"),
        paragraph_root_of(store, "\u{a0}and "),
        "unresolved code stays a run"
    );
}

#[test]
fn line_number_gutter_widens_for_four_digit_line_counts() {
    let code: String = (1..=1000).map(|i| format!("x{i}\n")).collect();
    let src = format!("```text showLineNumbers\n{code}```\n");
    let short = "```text showLineNumbers\na\nb\n```\n";
    let gutter = |src: String| {
        let (surface, _backend) = mount(720.0, move || MarkdownView::new(src));
        let store = surface.store();
        let widths: Vec<f32> = dfs(store)
            .into_iter()
            .filter(|&id| {
                store
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.slot() == "md-code-line-number")
            })
            .map(|id| {
                store
                    .try_row::<Layout>(id)
                    .expect("layout")
                    .min_width()
                    .value()
            })
            .collect();
        assert!(widths.windows(2).all(|w| w[0] == w[1]), "uniform gutter");
        widths[0]
    };
    let (wide, narrow) = (gutter(src), gutter(short.to_owned()));
    assert_eq!(narrow, 26.0, "short snippets keep the default gutter");
    assert!(wide > narrow, "4-digit gutter {wide} > {narrow}");
}

fn web_ssr<V: View + 'static>(build: impl FnOnce() -> V + 'static) -> (String, String) {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new().theme(theme).children(build())
    });
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    install_linking_web(&mut web);
    surface.commit_to(FrameId(1), &mut web).expect("web commit");
    let ssr = web.render_ssr(surface.store());
    (ssr.html, ssr.style_css)
}

#[test]
fn web_ssr_emits_scrollable_code_and_task_checkbox_markup() {
    let src = "- [x] done\n- [ ] open\n\n```rust\nlet a_very_long_line = 1;\n```\n";
    let (html, css) = web_ssr(move || {
        let cbs = MarkdownCallbacks::new().with_on_toggle_task(|_, _| {});
        MarkdownView::new(src.to_owned()).callbacks(Some(cbs))
    });
    assert!(css.contains("overflow-x:auto"), "{css}");
    assert!(css.contains("white-space:pre;"), "{css}");
    for (idx, state) in [(0, "true"), (1, "false")] {
        let tid = format!("data-testid=\"md-task-checkbox-{idx}\"");
        let at = html.find(&tid).unwrap_or_else(|| panic!("{tid}: {html}"));
        let tag_start = html[..at].rfind('<').expect("tag start");
        let tag = &html[tag_start..at + html[at..].find('>').expect("tag end")];
        assert!(tag.contains("role=\"checkbox\""), "{tag}");
        assert!(tag.contains(&format!("aria-checked=\"{state}\"")), "{tag}");
    }
}
