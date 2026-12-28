//! Inline rich text: one `NvParagraphSpan` root per text-compatible paragraph, nested formatting
//! runs, interactive link runs, widget-box partitioning, and `selectable` propagation across
//! Headless, Web SSR, and Skia.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    FrameId, NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS, NodeId,
    NvTextRun, SurfaceId, TextRunFlags,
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
use nativeview_ui::{Skin, Appearance, ThemeConfig, ThemeProvider};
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
fn widget_boxes_flow_inside_single_placeholder_paragraph() {
    let src = "Before ![logo](/logo.png) middle *words* here <Badge label=\"New\" /> and <Kbd keys=\"Cmd+K\" /> after `Sym`, \
               tail [see ![icon](/i.png)](https://x.dev) end";
    let (surface, backend) = mount(720.0, move || {
        provide_markdown_host_context(MarkdownHostContext::new(SymbolHost));
        MarkdownView::new(src.to_owned())
    });
    let store = surface.store();
    let root = store.get_by_test_id("md-inlines").expect("inline paragraph root");
    assert!(
        store.is_inline_context_root(root),
        "mixed paragraph with inline widgets must compile to ONE wrapping NvParagraphSpan root"
    );
    assert!(
        all_by_test_id(store, "md-inline-segment").is_empty(),
        "no stacked md-inline-segment splits"
    );

    let span = *backend
        .scene()
        .paragraphs()
        .and_then(|p| p.paragraph_of(root))
        .expect("compiled NvParagraphSpan");
    assert_ne!(
        span.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS,
        0,
        "paragraph containing inline widgets must set NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS"
    );
    let runs = backend
        .scene()
        .paragraphs()
        .expect("paragraph store")
        .paragraph_runs_slice(root);
    let placeholders: Vec<NodeId> = runs
        .iter()
        .filter(|r| r.run_flags.contains(TextRunFlags::PLACEHOLDER))
        .map(|r| r.node_id)
        .collect();
    // 4 inline embedded widgets: ![logo], <Badge>, <Kbd>, and boxed [see ![icon]].
    assert_eq!(placeholders.len(), 4, "placeholders: {placeholders:?}");
    for &wid in &placeholders {
        assert!(!store.is_inline(wid), "inline widget {wid:?} must remain a layout box");
        assert!(store.is_inline_box(wid), "inline widget {wid:?} must satisfy is_inline_box");
    }

    // All text runs before, between, and after inline widgets share the SINGLE paragraph root.
    for text in ["Before ", " middle ", "words", " here ", " and ", " after ", ", tail ", " end"] {
        assert_eq!(
            paragraph_root_of(store, text),
            root,
            "run `{text}` must share the single outer paragraph root"
        );
    }
    let sym = store.get_by_test_id("host-sym").expect("host run");
    assert!(store.is_inline(sym));
    assert_eq!(
        ancestor_where(store, sym, |id| store.is_inline_context_root(id)),
        Some(root)
    );
    // The boxed link containing an image stays an accessible Link box positioned inline.
    let boxed = placeholders[3];
    assert_eq!(
        store.try_row::<Accessibility>(boxed).and_then(|a| a.role()),
        Some(AriaRole::Link)
    );
    let see_root = paragraph_root_of(store, "see ");
    assert!(ancestor_where(store, see_root, |id| id == boxed).is_some());
    assert_eq!(own_user_select(store, root), UserSelect::Text);

    // Shortcuts-page regression: wide paragraph with <Kbd> keeps text and keycap on ONE row;
    // narrowing wraps naturally without forcing each <Kbd> onto its own separate block row.
    let (_s_wide, b_wide) = mount(720.0, || {
        MarkdownView::new(
            "Press <Kbd keys=\"Cmd+K\" /> to open command palette or <Kbd keys=\"Esc\" /> to close."
                .to_owned(),
        )
    });
    let wide_root = _s_wide.store().get_by_test_id("md-inlines").expect("shortcuts root");
    let wide_rect = b_wide.scene().layout_of(wide_root).expect("wide rect");
    let (_s_narrow, b_narrow) = mount(180.0, || {
        MarkdownView::new(
            "Press <Kbd keys=\"Cmd+K\" /> to open command palette or <Kbd keys=\"Esc\" /> to close."
                .to_owned(),
        )
    });
    let narrow_root = _s_narrow.store().get_by_test_id("md-inlines").expect("narrow root");
    let narrow_rect = b_narrow.scene().layout_of(narrow_root).expect("narrow rect");
    assert!(
        narrow_rect.height > wide_rect.height,
        "narrow width must wrap mixed text+Kbd onto more lines: wide={wide_rect:?} narrow={narrow_rect:?}"
    );
    let kbd_nodes: Vec<NodeId> = b_wide
        .scene()
        .paragraphs()
        .expect("paragraphs")
        .paragraph_runs_slice(wide_root)
        .iter()
        .filter(|r| r.run_flags.contains(TextRunFlags::PLACEHOLDER))
        .map(|r| r.node_id)
        .collect();
    assert_eq!(kbd_nodes.len(), 2, "two Kbd keycaps");
    let k0 = b_wide.scene().layout_of(kbd_nodes[0]).expect("first kbd rect");
    let k1 = b_wide.scene().layout_of(kbd_nodes[1]).expect("second kbd rect");
    assert!(
        k1.x > k0.x + k0.width,
        "both Kbd keycaps must sit horizontally inline on the wide line: k0={k0:?} k1={k1:?}"
    );
    assert!(
        (k1.y - k0.y).abs() < 4.0,
        "both Kbd keycaps must share the same baseline row when wide: k0={k0:?} k1={k1:?}"
    );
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
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::LIGHT);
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
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::LIGHT);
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

#[test]
fn wrapped_inline_kbd_and_badges_hit_test_accurately_across_lines_and_scaled_text() {
    let src = "Press <Kbd keys=\"Cmd+K\" /> to open search, <Badge label=\"Beta\" /> then \
               [docs](https://nativeview.dev) and <Kbd keys=\"Esc\" /> to dismiss.";
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::LIGHT);
        ThemeProvider::new()
            .theme(theme)
            .children(MarkdownView::new(src.to_owned()))
    });
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 220.0,
            height: 400.0,
            scale_factor: 1.0,
        },
    );
    surface.commit_to(FrameId(1), &mut skia).expect("skia commit");
    let store = surface.store();
    let root = store.get_by_test_id("md-inlines").expect("paragraph root");
    let runs = skia.layout_tree().scene().paragraphs().expect("paragraphs").paragraph_runs_slice(root);
    let ph_ids: Vec<NodeId> = runs
        .iter()
        .filter(|r| r.run_flags.contains(TextRunFlags::PLACEHOLDER))
        .map(|r| r.node_id)
        .collect();
    assert_eq!(ph_ids.len(), 3, "expected Kbd + Badge + Kbd inline widgets");

    let r0 = skia.layout_of(ph_ids[0]).expect("first kbd rect");
    let r1 = skia.layout_of(ph_ids[1]).expect("badge rect");
    let r2 = skia.layout_of(ph_ids[2]).expect("second kbd rect");
    let rp = skia.layout_of(root).expect("paragraph rect");
    assert!(r0.width > 10.0 && r1.width > 10.0 && r2.width > 10.0, "nonzero inline boxes: {r0:?} {r1:?} {r2:?}");
    assert!(r2.y > r0.y, "second Kbd must wrap onto a lower line at 220px: r0={r0:?} r2={r2:?}");
    assert!(rp.y + rp.height >= r2.y + r2.height - 1.0, "paragraph height must enclose wrapped widgets: rp={rp:?} r2={r2:?}");

    if !skia.text_engine().has_system_fonts() {
        return;
    }
    // Hit-testing center of each wrapped inline widget must resolve inside that widget's subtree.
    for (label, wid, wr) in [("kbd0", ph_ids[0], r0), ("badge", ph_ids[1], r1), ("kbd1", ph_ids[2], r2)] {
        let hit = skia
            .hit_test_any(store, wr.x + wr.width * 0.5, wr.y + wr.height * 0.5)
            .unwrap_or_else(|| panic!("{label}: hit_test_any missed at center of {wr:?}"));
        let in_widget = hit == wid || ancestor_where(store, hit, |id| id == wid).is_some();
        assert!(in_widget, "{label}: hit {hit:?} must belong to wrapped inline widget {wid:?} ({wr:?})");
    }

    // Hit-testing the inline link alongside wrapped widgets must resolve to the link run.
    let docs_txt = text_node(store, "docs");
    let docs_bounds = skia.inline_node_bounds(store, root, docs_txt).expect("docs bounds");
    let docs_hit = skia
        .hit_test_interaction(store, docs_bounds.x + docs_bounds.width * 0.5, docs_bounds.y + docs_bounds.height * 0.5)
        .expect("docs link hit");
    let docs_link = ancestor_where(store, docs_txt, |id| {
        store.try_row::<Accessibility>(id).is_some_and(|a| a.role() == Some(AriaRole::Link))
    })
    .expect("docs link node");
    assert!(docs_hit == docs_txt || docs_hit == docs_link, "expected docs link hit, got {docs_hit:?}");

    // Scaled viewport (HiDPI 2x) must preserve logical inline widget geometry and hit-testing.
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 220.0,
            height: 400.0,
            scale_factor: 2.0,
        },
    );
    surface.commit_to(FrameId(2), &mut skia).expect("skia commit 2x");
    let store2 = surface.store();
    let r2_hi = skia.layout_of(ph_ids[2]).expect("second kbd rect at 2x");
    let hit_hi = skia
        .hit_test_any(store2, r2_hi.x + r2_hi.width * 0.5, r2_hi.y + r2_hi.height * 0.5)
        .expect("2x kbd hit");
    assert!(
        hit_hi == ph_ids[2] || ancestor_where(store2, hit_hi, |id| id == ph_ids[2]).is_some(),
        "2x hit {hit_hi:?} must resolve to second Kbd {:?}",
        ph_ids[2]
    );
}
