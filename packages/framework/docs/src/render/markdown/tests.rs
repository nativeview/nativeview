use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_mdx::Block;
use nativeview_store::{Length, NodeStore};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    Accessibility, AriaRole, Direction, JustifyContent, Layout, Overflow, TextContent, Typography,
    Visual,
};
use nativeview_tables::TestIdExt;
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

use super::{
    MarkdownCallbacks, MarkdownLinkContext, MarkdownView, StreamingMarkdownHandle,
    StreamingMarkdownView,
};

fn collect_all_text(store: &NodeStore) -> String {
    let mut out = String::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            out.push_str(t.text());
            out.push('\n');
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn find_link_node(store: &NodeStore, href: &str) -> NodeId {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<nativeview_linking::Link>(id)
            .is_some_and(|l| l.href() == href)
        {
            return id;
        }
        stack.extend_from_slice(store.children(id));
    }
    panic!("expected link node with href `{href}`");
}

fn find_text_font_size(store: &NodeStore, needle: &str) -> f32 {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains(needle))
            && let Some(typo) = store.try_row::<Typography>(id)
        {
            return typo.font_size();
        }
        stack.extend_from_slice(store.children(id));
    }
    panic!("expected text node containing `{needle}` with Visual font_size");
}

fn press_node(surface: &mut ReactiveSurface, id: NodeId) {
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(batch.as_validated());
}

fn context_menu_node(surface: &mut ReactiveSurface, id: NodeId, x: f32, y: f32) {
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_context_menu(SurfaceId::ROOT, id, TimestampUs::ZERO, x, y);
    surface.dispatch_events(batch.as_validated());
}

#[test]
fn standalone_markdown_view_renders_gfm_callbacks_and_custom_blocks_without_docs_shell() {
    let clicked_links: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let copied_code: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let links_cb = Rc::clone(&clicked_links);
    let copy_cb = Rc::clone(&copied_code);

    let src = r#"# Standalone Title

Visit [NativeView](https://nativeview.org) with **bold**, ~~strike~~, and `code`.

- [x] Done task
- [ ] Open task

| Engine | Status |
| :--- | ---: |
| Skia | Ready |

```rust
fn hello() -> u32 { 42 }
```

:::callout{kind="info" title="Heads Up"}
Works outside DocsShell.
:::

<CustomChart title="Latency" />
"#;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        let cbs = MarkdownCallbacks::new()
            .with_on_link({
                let l = Rc::clone(&links_cb);
                move |href| l.borrow_mut().push(href.to_owned())
            })
            .with_on_copy_code({
                let c = Rc::clone(&copy_cb);
                move |code| c.borrow_mut().push(code.to_owned())
            })
            .with_custom_block(|block| match block {
                Block::Component(comp) if comp.name == "CustomChart" => Some(AnyView::new(
                    Node::new()
                        .test_id("custom-chart-block")
                        .child(Text("Custom Chart Widget")),
                )),
                _ => None,
            });
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned())
                .callbacks(Some(cbs))
                .scope_prefix("standalone".to_owned())
                .test_id(Some("md-article".to_owned())),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit standalone MarkdownView");

    assert!(surface.store().get_by_test_id("md-article").is_ok());
    assert!(surface.store().get_by_test_id("custom-chart-block").is_ok());
    let all_text = collect_all_text(surface.store());
    assert!(all_text.contains("Standalone Title"));
    assert!(all_text.contains("Done task"));
    assert!(all_text.contains("Skia"));
    assert!(all_text.contains("Works outside DocsShell."));
    assert!(all_text.contains("Custom Chart Widget"));

    let copy_btn = surface
        .store()
        .get_by_test_id("docs-code-copy-standalone-4")
        .expect("code copy button");
    press_node(&mut surface, copy_btn);
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit after copy");
    assert_eq!(copied_code.borrow().as_slice(), &["fn hello() -> u32 { 42 }"]);
    assert!(collect_all_text(surface.store()).contains("✓ Copied"));

    let link_node = find_link_node(surface.store(), "https://nativeview.org");
    press_node(&mut surface, link_node);
    assert_eq!(clicked_links.borrow().as_slice(), &["https://nativeview.org"]);
}

#[test]
fn streaming_markdown_view_updates_tail_without_rebuilding_committed_prefix() {
    let handle = StreamingMarkdownHandle::new();
    let handle_for_view = handle.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        ThemeProvider::new().theme(theme).children(
            StreamingMarkdownView::new(handle_for_view.clone())
                .test_id(Some("stream-article".to_owned()))
                .direction(Some(LayoutDirection::Rtl)),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let stream_root = surface
        .store()
        .get_by_test_id("stream-article")
        .expect("stream article");
    assert_eq!(
        surface
            .store()
            .try_row::<Layout>(stream_root)
            .expect("stream layout")
            .direction(),
        Direction::Rtl
    );

    let d1 = handle.push_chunk("# AI Answer\n");
    assert_eq!(d1.committed_range, 0..1);
    assert_eq!(handle.committed_revision(), 1);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(collect_all_text(surface.store()).contains("AI Answer"));

    let rev_before = handle.committed_revision();
    let tail_before = handle.tail_revision();
    let _ = handle.push_chunk("Streaming **fast");
    let _ = handle.push_chunk(" tokens");
    assert_eq!(handle.committed_revision(), rev_before);
    assert!(handle.tail_revision() > tail_before);
    assert_eq!(handle.committed_len(), 1);
    assert_eq!(handle.tail_len(), 1);

    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    let mid_text = collect_all_text(surface.store());
    assert!(mid_text.contains("Streaming "));
    assert!(mid_text.contains("fast tokens"));

    let _ = handle.push_chunk("** done.");
    let _ = handle.finish();
    assert_eq!(handle.committed_len(), 2);
    assert_eq!(handle.tail_len(), 0);
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert!(collect_all_text(surface.store()).contains("done."));

    handle.reset();
    assert_eq!(handle.committed_len(), 0);
    assert_eq!(handle.tail_len(), 0);
}

#[test]
fn markdown_view_supports_rtl_dynamic_type_scaling_and_link_context_menu() {
    let src = "## Section One\n\nRead [Guide](https://nativeview.org/guide) or <https://nativeview.org/auto> with `inline_code`.\n\n> Quoted note\n";

    // 1. Measure baseline 1.0x Dynamic Type sizes.
    let mut base_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new()
            .theme(theme)
            .children(MarkdownView::new(src.to_owned()))
    });
    let mut base_backend = HeadlessBackend::new();
    base_surface
        .commit_to(FrameId(1), &mut base_backend)
        .expect("baseline commit");
    let base_heading_px = find_text_font_size(base_surface.store(), "Section One");
    let base_body_px = find_text_font_size(base_surface.store(), "Read ");
    let base_code_px = find_text_font_size(base_surface.store(), "inline_code");

    // 2. Render with 1.5x Dynamic Type, explicit RTL direction, and link context-menu callback.
    let ctx_events: Rc<RefCell<Vec<MarkdownLinkContext>>> = Rc::new(RefCell::new(Vec::new()));
    let ctx_cb = Rc::clone(&ctx_events);
    let mut rtl_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default)
            .resolve(Appearance::LIGHT)
            .with_text_scale(1.5);
        let cbs = MarkdownCallbacks::new().with_on_link_context_menu({
            let log = Rc::clone(&ctx_cb);
            move |ctx| log.borrow_mut().push(ctx.clone())
        });
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned())
                .callbacks(Some(cbs))
                .direction(Some(LayoutDirection::Rtl))
                .test_id(Some("rtl-article".to_owned())),
        )
    });
    let mut rtl_backend = HeadlessBackend::new();
    rtl_surface
        .commit_to(FrameId(1), &mut rtl_backend)
        .expect("rtl commit");

    let rtl_root = rtl_surface
        .store()
        .get_by_test_id("rtl-article")
        .expect("rtl article");
    assert_eq!(
        rtl_surface
            .store()
            .try_row::<Layout>(rtl_root)
            .expect("rtl layout")
            .direction(),
        Direction::Rtl
    );

    let scaled_theme = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::LIGHT)
        .with_text_scale(1.5);
    let scaled_heading_px = find_text_font_size(rtl_surface.store(), "Section One");
    let scaled_body_px = find_text_font_size(rtl_surface.store(), "Read ");
    let scaled_code_px = find_text_font_size(rtl_surface.store(), "inline_code");
    assert!(
        scaled_heading_px > base_heading_px,
        "heading should scale with Dynamic Type: base={base_heading_px}, scaled={scaled_heading_px}"
    );
    assert_eq!(scaled_heading_px, scaled_theme.typography.heading.size.round());
    assert!(
        scaled_body_px > base_body_px,
        "body should scale with Dynamic Type: base={base_body_px}, scaled={scaled_body_px}"
    );
    assert_eq!(scaled_body_px, scaled_theme.typography.docs_body.size.round());
    assert!(
        scaled_code_px > base_code_px,
        "inline code should scale with Dynamic Type: base={base_code_px}, scaled={scaled_code_px}"
    );

    // 3. Dispatch ContextMenu (right-click / long-press) on inline link, autolink, and heading anchor.
    let link_node = find_link_node(rtl_surface.store(), "https://nativeview.org/guide");
    let auto_node = find_link_node(rtl_surface.store(), "https://nativeview.org/auto");
    let anchor_node = find_link_node(rtl_surface.store(), "#section-one");
    context_menu_node(&mut rtl_surface, link_node, 48.0, 96.0);
    context_menu_node(&mut rtl_surface, auto_node, 120.0, 96.0);
    context_menu_node(&mut rtl_surface, anchor_node, 18.0, 24.0);

    let events = ctx_events.borrow();
    assert_eq!(events.len(), 3);
    assert_eq!(
        events[0],
        MarkdownLinkContext {
            href: "https://nativeview.org/guide".to_owned(),
            label: "Guide".to_owned(),
            x: 48.0,
            y: 96.0,
        }
    );
    assert_eq!(
        events[1],
        MarkdownLinkContext {
            href: "https://nativeview.org/auto".to_owned(),
            label: "https://nativeview.org/auto".to_owned(),
            x: 120.0,
            y: 96.0,
        }
    );
    assert_eq!(
        events[2],
        MarkdownLinkContext {
            href: "#section-one".to_owned(),
            label: "Section One".to_owned(),
            x: 18.0,
            y: 24.0,
        }
    );
}

#[test]
fn markdown_view_and_streaming_render_block_and_inline_math() {
    let src = "\
Pythagoras: $x^2 + y^2 = z^2$ (not $5 or $10).

$$
\\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}
$$
";
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned())
                .scope_prefix("math".to_owned())
                .test_id(Some("md-math-article".to_owned())),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit math MarkdownView");

    let store = surface.store();
    assert!(store.get_by_test_id("md-math-article").is_ok());
    assert!(store.get_by_test_id("docs-math-block-math-1").is_ok());
    assert!(store.get_by_test_id("docs-inline-math").is_ok());

    let all_text = collect_all_text(store);
    assert!(all_text.contains("(not $5 or $10)."));

    #[cfg(feature = "math")]
    {
        let inline_math_id = store
            .get_by_test_id("docs-inline-math")
            .expect("inline MathView node");
        let inline_aria = store
            .try_row::<Accessibility>(inline_math_id)
            .expect("inline MathView accessibility");
        assert_eq!(inline_aria.role(), Some(AriaRole::Image));
        assert!(!inline_aria.hidden());
        assert_eq!(
            inline_aria.label(),
            "x squared plus y squared equals z squared"
        );

        let block_math_id = store
            .get_by_test_id("docs-math-view-math-1")
            .expect("display MathView node");
        let block_aria = store
            .try_row::<Accessibility>(block_math_id)
            .expect("display MathView accessibility");
        assert_eq!(block_aria.role(), Some(AriaRole::Image));
        assert!(!block_aria.hidden());
        assert!(
            block_aria
                .label()
                .contains("square root of b squared minus 4 a c"),
            "unexpected display math aria-label: {:?}",
            block_aria.label()
        );

        // Both inline and display MathView subtrees hide their visual glyph containers from screen readers.
        for math_root in [inline_math_id, block_math_id] {
            let hidden_child = store
                .children(math_root)
                .iter()
                .copied()
                .find(|&cid| {
                    store
                        .try_row::<Accessibility>(cid)
                        .is_some_and(|a| a.hidden())
                });
            assert!(
                hidden_child.is_some(),
                "expected Accessibility::hidden() == true visual subtree under {math_root:?}"
            );
        }
    }

    #[cfg(not(feature = "math"))]
    {
        let block_id = store
            .get_by_test_id("docs-math-block-math-1")
            .expect("fallback math block");
        let block_aria = store
            .try_row::<Accessibility>(block_id)
            .expect("fallback math block aria");
        assert_eq!(block_aria.role(), Some(AriaRole::Code));
        assert!(block_aria.label().contains(r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"));

        let inline_id = store
            .get_by_test_id("docs-inline-math")
            .expect("fallback inline math");
        let inline_aria = store
            .try_row::<Accessibility>(inline_id)
            .expect("fallback inline math aria");
        assert_eq!(inline_aria.role(), Some(AriaRole::Code));
        assert!(all_text.contains("x^2 + y^2 = z^2"));
    }

    // StreamingMarkdownView streams open `$$` blocks and inline `$...$` cleanly.
    let handle = StreamingMarkdownHandle::new();
    let handle_for_view = handle.clone();
    let mut stream_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new()
            .theme(theme)
            .children(StreamingMarkdownView::new(handle_for_view.clone()))
    });
    let mut stream_backend = HeadlessBackend::new();
    let _ = handle.push_chunk("$$\nE = mc^2\n");
    assert_eq!(handle.committed_len(), 0);
    assert_eq!(handle.tail_len(), 1);
    stream_surface
        .commit_to(FrameId(1), &mut stream_backend)
        .expect("stream tail math commit");

    let _ = handle.push_chunk("$$\n\nInline $a^2 + b^2 = c^2$.\n");
    let _ = handle.finish();
    assert_eq!(handle.committed_len(), 2);
    assert_eq!(handle.tail_len(), 0);
    stream_surface
        .commit_to(FrameId(2), &mut stream_backend)
        .expect("stream finished math commit");

    #[cfg(feature = "math")]
    {
        let has_pythagoras_label = stream_surface.store().live_nodes().any(|id| {
            stream_surface
                .store()
                .try_row::<Accessibility>(id)
                .is_some_and(|a| {
                    a.role() == Some(AriaRole::Image)
                        && a.label() == "a squared plus b squared equals c squared"
                })
        });
        assert!(
            has_pythagoras_label,
            "expected StreamingMarkdownView to mount inline MathView with spoken label"
        );
    }
    #[cfg(not(feature = "math"))]
    {
        let text = collect_all_text(stream_surface.store());
        assert!(text.contains("E = mc^2"));
        assert!(text.contains("a^2 + b^2 = c^2"));
    }
}

#[test]
fn markdown_math_views_enforce_ltr_under_rtl_and_safe_horizontal_scroll() {
    let src = "\
Inline $a + b = c$.

$$
\\sum_{k=1}^{n} a_k + b_k + c_k + d_k = \\int_0^\\infty f(x) \\, dx
$$
";
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned())
                .scope_prefix("rtlmath".to_owned())
                .direction(Some(LayoutDirection::Rtl))
                .test_id(Some("rtl-math-article".to_owned())),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit RTL math MarkdownView");

    let store = surface.store();
    let root_id = store
        .get_by_test_id("rtl-math-article")
        .expect("rtl math article");
    assert_eq!(
        store.try_row::<Layout>(root_id).expect("root layout").direction(),
        Direction::Rtl
    );

    // Block math container forces LTR + Overflow::Auto and avoids unsafe FlexJustify::Center on scrollport.
    let block_id = store
        .get_by_test_id("docs-math-block-rtlmath-1")
        .expect("math block container");
    let block_layout = store.try_row::<Layout>(block_id).expect("math block layout");
    assert_eq!(block_layout.direction(), Direction::Ltr);
    assert_ne!(
        block_layout.justify_content(),
        JustifyContent::Center,
        "scrollport must not use unsafe JustifyContent::Center directly"
    );
    let block_visual = store.try_row::<Visual>(block_id).expect("math block visual");
    assert_eq!(block_visual.overflow_x(), Overflow::Auto);

    // Inner centering wrapper uses auto horizontal margins so narrow equations center while wide ones scroll from left.
    let inner_wrapper = store.children(block_id)[0];
    let inner_layout = store
        .try_row::<Layout>(inner_wrapper)
        .expect("inner wrapper layout");
    assert_eq!(inner_layout.direction(), Direction::Ltr);
    assert_eq!(inner_layout.margin_left(), Length::AUTO);
    assert_eq!(inner_layout.margin_right(), Length::AUTO);

    // Inline math forces LTR even inside an RTL MarkdownView.
    let inline_id = store
        .get_by_test_id("docs-inline-math")
        .expect("inline math node");
    assert_eq!(
        store
            .try_row::<Layout>(inline_id)
            .expect("inline math layout")
            .direction(),
        Direction::Ltr
    );

    #[cfg(feature = "math")]
    {
        let math_view_id = store
            .get_by_test_id("docs-math-view-rtlmath-1")
            .expect("display MathView node");
        assert_eq!(
            store
                .try_row::<Layout>(math_view_id)
                .expect("MathView layout")
                .direction(),
            Direction::Ltr
        );
        // InlineMathView's outer wrapper also forces LTR.
        let inline_wrapper = store.parent(inline_id).expect("inline math wrapper");
        assert_eq!(
            store
                .try_row::<Layout>(inline_wrapper)
                .expect("inline wrapper layout")
                .direction(),
            Direction::Ltr
        );
    }
}

#[test]
fn markdown_view_pluggable_code_highlighter_overrides_and_falls_back() {
    use nativeview_mdx::{
        highlight_lines_from_tokens, CodeHighlighter, HighlightLine, HighlightTokenRef,
        MdxTokenKind,
    };

    struct CustomDslHighlighter;
    impl CodeHighlighter for CustomDslHighlighter {
        fn highlight(
            &self,
            lang_tag: Option<&str>,
            code: &str,
            highlight_lines: &[usize],
        ) -> Option<Vec<HighlightLine>> {
            if lang_tag != Some("mydsl") {
                return None;
            }
            Some(highlight_lines_from_tokens(code, highlight_lines, |emit| {
                emit(HighlightTokenRef {
                    kind: MdxTokenKind::Macro,
                    text: code,
                    start: 0,
                    end: code.len(),
                });
            }))
        }
    }

    let src = "\
```mydsl
SPECIAL_DSL_OP
```

```rust
let fallback_var = 42;
```
";
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        let callbacks = MarkdownCallbacks::new().with_code_highlighter(CustomDslHighlighter);
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned())
                .callbacks(Some(callbacks))
                .scope_prefix("hl".to_owned()),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit MarkdownView with custom CodeHighlighter");

    let expected_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let macro_color = crate::theme::syntax_color(&expected_theme.syntax, MdxTokenKind::Macro);
    let keyword_color = crate::theme::syntax_color(&expected_theme.syntax, MdxTokenKind::Keyword);

    let store = surface.store();
    let mut found_custom_macro = false;
    let mut found_rust_keyword = false;
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(txt) = store.try_row::<TextContent>(id).map(|t| t.text()) {
            let color = store.try_row::<Typography>(id).map(|t| t.color());
            if txt == "SPECIAL_DSL_OP" && color == Some(macro_color.into()) {
                found_custom_macro = true;
            }
            if txt == "let" && color == Some(keyword_color.into()) {
                found_rust_keyword = true;
            }
        }
        stack.extend_from_slice(store.children(id));
    }
    assert!(
        found_custom_macro,
        "custom CodeHighlighter must override matching language block"
    );
    assert!(
        found_rust_keyword,
        "unmatched language block must fall back to limn-hl tokens"
    );
}
