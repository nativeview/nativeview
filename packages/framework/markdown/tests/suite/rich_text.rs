//! Inline rich text: one `NvParagraphSpan` root per text-compatible paragraph, nested formatting
//! runs, interactive link runs, widget-box partitioning, and `selectable` propagation across
//! Headless, Web SSR, and Skia.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    FrameId, NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS, NodeId, NvTextRun, SurfaceId, TextRunFlags,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_linking_web::install_linking_web;
use nativeview_markdown::{
    MarkdownCallbacks, MarkdownHost, MarkdownHostContext, MarkdownLinkContext, MarkdownView,
    provide_markdown_host_context,
};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Accessibility, AriaRole, FontStyle, TextDecoration, UserSelect, WhiteSpace,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{AnyView, Node, Prop, ReactiveSurface, Text};
use nativeview_web_html_web::register_web_html_systems;

use crate::rich_text_support::{
    all_by_test_id, ancestor_where, code_run, compiled_text, context_menu, dfs,
    effective_user_select, mount, mount_markdown, own_user_select, paragraph_root_of, press,
    text_node,
};

const RICH: &str = "Plain **bold** *it* ~~gone~~ `code` [**bold link** and `c`](https://example.com) \
<https://auto.example>  \nnext line\n";

fn run<'a>(backend: &'a HeadlessBackend, root: NodeId, text: &str) -> &'a NvTextRun {
    let paragraphs = backend.scene().paragraphs().expect("paragraph store");
    let slab = paragraphs.text_slab();
    paragraphs
        .paragraph_runs_slice(root)
        .iter()
        .find(|r| {
            let s = r.text_off.0 as usize;
            &slab[s..s + r.text_len.0 as usize] == text.as_bytes()
        })
        .unwrap_or_else(|| panic!("expected compiled run `{text}`"))
}

#[test]
fn text_compatible_paragraph_compiles_to_one_interactive_selectable_paragraph_root() {
    let (surface, backend) = mount_markdown(RICH);
    let store = surface.store();

    let roots = all_by_test_id(store, "md-inlines");
    assert_eq!(roots.len(), 1, "one paragraph → one InlinesView root");
    let root = roots[0];
    assert!(
        store.is_inline_context_root(root),
        "paragraph root must be an inline context"
    );
    assert!(
        all_by_test_id(store, "md-inline-segment").is_empty(),
        "no widget partitioning"
    );
    // Every run (formatting, code, links, autolink, hard break) shares this single root.
    for text in [
        "Plain ",
        "bold",
        "it",
        "gone",
        "code",
        "bold link",
        " and ",
        "c",
        "next line",
    ] {
        assert_eq!(
            paragraph_root_of(store, text),
            root,
            "run `{text}` owned by root"
        );
    }

    let span = *backend
        .scene()
        .paragraphs()
        .and_then(|p| p.paragraph_of(root))
        .expect("compiled NvParagraphSpan");
    assert_ne!(span.flags & NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS, 0);
    assert_eq!(
        span.white_space,
        WhiteSpace::PreLine as u8,
        "hard break keeps `\\n` while CommonMark spaces still collapse"
    );
    assert_eq!(
        compiled_text(&backend, root),
        "Plain bold it gone code bold link and c https://auto.example\nnext line"
    );
    assert_eq!(own_user_select(store, root), UserSelect::Text);

    let plain = run(&backend, root, "Plain ");
    assert_eq!(plain.font_weight, 400);
    assert!(!plain.run_flags.contains(TextRunFlags::INTERACTIVE));
    assert_eq!(run(&backend, root, "bold").font_weight, 700);
    assert_eq!(
        run(&backend, root, "it").font_style,
        FontStyle::Italic as u8
    );
    assert_ne!(
        run(&backend, root, "gone").text_decoration & TextDecoration::LINE_THROUGH.bits(),
        0
    );
    let code = run(&backend, root, "code");
    assert_ne!(code.background, 0, "inline code chip background");
    assert!(
        code.font_size < plain.font_size,
        "inline code is one point smaller"
    );
    assert!(!code.run_flags.contains(TextRunFlags::INTERACTIVE));

    let link_bold = run(&backend, root, "bold link");
    assert_eq!(link_bold.font_weight, 700, "strong inside link keeps bold");
    assert!(link_bold.run_flags.contains(TextRunFlags::INTERACTIVE));
    let link_mid = run(&backend, root, " and ");
    assert_eq!(link_mid.font_weight, 500);
    assert!(link_mid.run_flags.contains(TextRunFlags::INTERACTIVE));
    assert_eq!(link_mid.color, link_bold.color);
    assert_ne!(link_mid.color, plain.color, "link runs use the link color");
    let link_code = run(&backend, root, "c");
    assert!(link_code.run_flags.contains(TextRunFlags::INTERACTIVE));
    assert_ne!(link_code.background, 0);
    assert_eq!(
        link_code.color, link_bold.color,
        "code inside link adopts link color"
    );
    assert!(
        run(&backend, root, "https://auto.example")
            .run_flags
            .contains(TextRunFlags::INTERACTIVE)
    );

    // One link node wraps all three runs: a single accessible link, not one per fragment.
    let links: Vec<NodeId> = dfs(store)
        .into_iter()
        .filter(|&id| {
            store
                .try_row::<Accessibility>(id)
                .is_some_and(|a| a.role() == Some(AriaRole::Link))
        })
        .collect();
    assert_eq!(links.len(), 2, "markdown link + autolink");
    for text in ["bold link", " and ", "c"] {
        let owner = ancestor_where(store, text_node(store, text), |id| links.contains(&id));
        assert_eq!(owner, Some(links[0]));
    }
}

#[test]
fn nested_formatting_composes_and_link_runs_dispatch_press_and_context_menu() {
    let pressed: Rc<RefCell<Vec<String>>> = Rc::default();
    let menus: Rc<RefCell<Vec<MarkdownLinkContext>>> = Rc::default();
    let (p, m) = (Rc::clone(&pressed), Rc::clone(&menus));
    let (mut surface, backend) = mount(720.0, move || {
        let cbs = MarkdownCallbacks::new()
            .with_on_link(move |href| p.borrow_mut().push(href.to_owned()))
            .with_on_link_context_menu(move |cx| m.borrow_mut().push(cx.clone()));
        MarkdownView::new(
            "***both*** ~~**struck bold**~~ [**bold** and `code`](https://example.com)".to_owned(),
        )
        .callbacks(Some(cbs))
    });
    let root = surface.store().get_by_test_id("md-inlines").expect("root");
    let both = run(&backend, root, "both");
    assert_eq!(
        (both.font_weight, both.font_style),
        (700, FontStyle::Italic as u8)
    );
    let struck = run(&backend, root, "struck bold");
    assert_eq!(struck.font_weight, 700);
    assert_ne!(
        struck.text_decoration & TextDecoration::LINE_THROUGH.bits(),
        0
    );
    let link_code = run(&backend, root, "code");
    assert!(link_code.run_flags.contains(TextRunFlags::INTERACTIVE));
    assert_ne!(link_code.background, 0);

    // Hosts hit-test the inner run; press / context-menu bubble to the link node.
    let bold_run = text_node(surface.store(), "bold");
    press(&mut surface, bold_run);
    let code_run = text_node(surface.store(), "code");
    context_menu(&mut surface, code_run, 40.0, 12.0);
    assert_eq!(pressed.borrow().as_slice(), ["https://example.com"]);
    assert_eq!(
        menus.borrow().as_slice(),
        [MarkdownLinkContext {
            href: "https://example.com".to_owned(),
            label: "bold and code".to_owned(),
            x: 40.0,
            y: 12.0,
        }]
    );
}

struct SymbolHost;
impl MarkdownHost for SymbolHost {
    fn render_inline_code(&self, code: &str, _font_size: Prop<u32>) -> Option<AnyView> {
        (code == "Sym").then(|| AnyView::new(Node::new().test_id("host-sym").child(Text("Sym"))))
    }
}

#[test]
fn widget_boxes_partition_paragraph_into_contiguous_segments() {
    let src = "Before ![logo](/logo.png) middle *words* here <Badge label=\"New\" /> after `Sym`, \
               tail [see ![icon](/i.png)](https://x.dev) end";
    let (surface, _backend) = mount(720.0, move || {
        provide_markdown_host_context(MarkdownHostContext::new(SymbolHost));
        MarkdownView::new(src.to_owned())
    });
    let store = surface.store();
    let row = store.get_by_test_id("md-inlines").expect("mixed row");
    assert!(
        !store.is_inline_context_root(row),
        "mixed paragraph is a wrapping row"
    );

    let segments = all_by_test_id(store, "md-inline-segment");
    let direct: Vec<NodeId> = store.children(row).to_vec();
    // segment, image, segment, badge, segment (with the host run), boxed link, segment
    assert_eq!(direct.len(), 7, "children: {direct:?}");
    for (i, &child) in direct.iter().enumerate() {
        assert_eq!(store.is_inline_context_root(child), i % 2 == 0, "child {i}");
    }
    assert!(segments.iter().all(|&s| store.is_inline_context_root(s)));
    // Words between widgets stay in one segment (never one flex box per word); widget-adjacent
    // edge spaces are pinned as no-break spaces so block layout cannot trim them.
    assert_eq!(
        paragraph_root_of(store, "\u{a0}middle "),
        paragraph_root_of(store, "words")
    );
    assert_eq!(
        paragraph_root_of(store, "words"),
        paragraph_root_of(store, " here\u{a0}")
    );
    // A host inline-code override is a run of the surrounding segment: `after`, `Sym`, and the
    // trailing comma share one paragraph root, so they wrap together.
    let sym = store.get_by_test_id("host-sym").expect("host run");
    assert!(store.is_inline(sym));
    let sym_root = ancestor_where(store, sym, |id| store.is_inline_context_root(id));
    assert_eq!(sym_root, Some(paragraph_root_of(store, "\u{a0}after ")));
    assert_eq!(sym_root, Some(paragraph_root_of(store, ", tail\u{a0}")));
    // A link containing an image renders as one boxed link row with its own text segment.
    let boxed = direct[5];
    assert_eq!(
        store.try_row::<Accessibility>(boxed).and_then(|a| a.role()),
        Some(AriaRole::Link)
    );
    let see_root = paragraph_root_of(store, "see\u{a0}");
    assert!(ancestor_where(store, see_root, |id| id == boxed).is_some());
    for &s in &segments {
        assert_eq!(effective_user_select(store, s), UserSelect::Text);
    }
}

#[test]
fn selectable_false_disables_selection_on_prose_code_and_cells() {
    let (surface, _backend) = mount(720.0, || {
        MarkdownView::new(SELECT_SRC.to_owned()).selectable(false)
    });
    let store = surface.store();
    for text in ["Title", "Body ", "text", "cell", "let"] {
        let id = code_run(store, text);
        assert_eq!(
            effective_user_select(store, id),
            UserSelect::None,
            "`{text}`"
        );
    }
    for root in all_by_test_id(store, "md-inlines") {
        assert_eq!(own_user_select(store, root), UserSelect::None);
    }

    let (surface, _backend) = mount_markdown(SELECT_SRC);
    let store = surface.store();
    for text in ["Title", "Body ", "text", "cell", "let"] {
        let id = code_run(store, text);
        assert_eq!(
            effective_user_select(store, id),
            UserSelect::Text,
            "`{text}`"
        );
    }
}

const SELECT_SRC: &str =
    "# Title\n\nBody *text*.\n\n| A |\n| - |\n| cell |\n\n```rust\nlet x = 1;\n```\n";

#[test]
fn headings_lists_quotes_and_cells_share_inline_paragraph_roots() {
    let (surface, backend) = mount_markdown(
        "## Head **strong** [ref](https://r.dev)\n\n- item *em* `c`\n\n> quote ~~s~~\n\n| H |\n| - |\n| cell **b** |\n",
    );
    let store = surface.store();
    for (a, b) in [
        ("Head ", "strong"),
        ("item ", "em"),
        ("quote ", "s"),
        ("cell ", "b"),
    ] {
        let root = paragraph_root_of(store, a);
        assert_eq!(root, paragraph_root_of(store, b));
        assert_eq!(own_user_select(store, root), UserSelect::Text);
    }
    let head = paragraph_root_of(store, "Head ");
    assert_eq!(
        run(&backend, head, "Head ").font_weight,
        700,
        "headings are bold"
    );
    let span = backend
        .scene()
        .paragraphs()
        .and_then(|p| p.paragraph_of(head))
        .copied();
    assert_ne!(
        span.expect("heading span").flags & NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS,
        0
    );
    let anchor = store
        .get_by_test_id("md-heading-anchor-head-strong-ref")
        .expect("anchor");
    assert_eq!(
        own_user_select(store, anchor),
        UserSelect::None,
        "`#` anchor is chrome"
    );
}

#[test]
fn web_ssr_emits_inline_paragraph_semantics_and_user_select() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new()
            .theme(theme)
            .children(MarkdownView::new(RICH.to_owned()))
    });
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    install_linking_web(&mut web);
    surface.commit_to(FrameId(1), &mut web).expect("web commit");
    let ssr = web.render_ssr(surface.store());
    let html = &ssr.html;
    assert!(html.contains("href=\"https://example.com\""), "{html}");
    assert!(html.contains("href=\"https://auto.example\""));
    assert!(html.contains("<strong"), "strong semantics on bold runs");
    assert!(html.contains("<em"), "em semantics on italic runs");
    assert!(html.contains("data-testid=\"md-inline-code\""));
    assert!(
        ssr.style_css.contains("user-select:text"),
        "{}",
        ssr.style_css
    );
    // Both link fragments live inside one anchor element.
    let a_start = html.find("href=\"https://example.com\"").expect("anchor");
    let a_end = a_start + html[a_start..].find("</a>").expect("closing anchor");
    let anchor = &html[a_start..a_end];
    assert!(anchor.contains("bold link") && anchor.contains(" and ") && anchor.contains(">c<"));
}

#[test]
fn skia_compiles_markdown_paragraph_and_hit_tests_link_run() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new()
            .theme(theme)
            .children(MarkdownView::new(
                "Read the [**guide** now](https://example.com) for details.".to_owned(),
            ))
    });
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 640.0,
            height: 240.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut skia)
        .expect("skia commit");
    let store = surface.store();
    let root = store.get_by_test_id("md-inlines").expect("paragraph root");
    assert_eq!(
        skia.paragraph_text(store, root),
        Some("Read the guide now for details.")
    );
    let rect = skia.layout_of(root).expect("paragraph rect");
    assert!(rect.width > 100.0 && rect.height > 0.0, "{rect:?}");
    if !skia.text_engine().has_system_fonts() {
        return;
    }
    let guide = text_node(store, "guide");
    let bounds = skia
        .inline_node_bounds(store, root, guide)
        .expect("run bounds");
    let hit = skia
        .hit_test_interaction(
            store,
            bounds.x + bounds.width * 0.5,
            bounds.y + bounds.height * 0.5,
        )
        .expect("link run hit");
    let link = ancestor_where(store, guide, |id| {
        store
            .try_row::<Accessibility>(id)
            .is_some_and(|a| a.role() == Some(AriaRole::Link))
    })
    .expect("link node");
    assert!(
        hit == guide || hit == link,
        "hit {hit:?} must resolve to the link run"
    );
    let plain = text_node(store, "Read the ");
    let pb = skia
        .inline_node_bounds(store, root, plain)
        .expect("plain bounds");
    let plain_hit = skia.hit_test_interaction(store, pb.x + 4.0, pb.y + pb.height * 0.5);
    assert!(plain_hit != Some(guide) && plain_hit != Some(link));
}
