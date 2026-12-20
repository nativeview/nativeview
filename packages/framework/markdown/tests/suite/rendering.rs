use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_markdown::{
    AmbientCodeHighlighter, MarkdownCallbacks, MarkdownLinkContext, MarkdownView,
    StreamingMarkdownHandle, StreamingMarkdownView, syntax_color,
};
use nativeview_mdx::{
    Block, CodeHighlighter, HighlightLine, HighlightTokenRef, MdxTokenKind,
    highlight_lines_from_tokens,
};
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{Direction, Layout, TextContent, Typography};
use nativeview_test_support::text::{TextScope, subtree_texts};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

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
    panic!("expected text node containing `{needle}` with Typography font_size");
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
fn standalone_markdown_view_renders_gfm_callbacks_and_custom_blocks() {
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
    let all_text = subtree_texts(surface.store(), NodeId::ROOT, TextScope::All).join("\n");
    assert!(all_text.contains("Standalone Title"));
    assert!(all_text.contains("Done task"));
    assert!(all_text.contains("Skia"));
    assert!(all_text.contains("Works outside DocsShell."));
    assert!(all_text.contains("Custom Chart Widget"));

    let copy_btn = surface
        .store()
        .get_by_test_id("md-code-copy-standalone-4")
        .expect("code copy button");
    press_node(&mut surface, copy_btn);
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit after copy");
    assert_eq!(
        copied_code.borrow().as_slice(),
        &["fn hello() -> u32 { 42 }"]
    );
    assert!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All)
            .join("\n")
            .contains("✓ Copied")
    );

    let link_node = find_link_node(surface.store(), "https://nativeview.org");
    press_node(&mut surface, link_node);
    assert_eq!(
        clicked_links.borrow().as_slice(),
        &["https://nativeview.org"]
    );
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
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1");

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
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2");
    assert!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All)
            .join("\n")
            .contains("AI Answer")
    );

    let rev_before = handle.committed_revision();
    let tail_before = handle.tail_revision();
    let _ = handle.push_chunk("Streaming **fast");
    let _ = handle.push_chunk(" tokens");
    assert_eq!(handle.committed_revision(), rev_before);
    assert!(handle.tail_revision() > tail_before);
    assert_eq!(handle.committed_len(), 1);
    assert_eq!(handle.tail_len(), 1);

    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("frame 3");
    let mid_text = subtree_texts(surface.store(), NodeId::ROOT, TextScope::All).join("\n");
    assert!(mid_text.contains("Streaming "));
    assert!(mid_text.contains("fast tokens"));

    let _ = handle.push_chunk("** done.");
    let _ = handle.finish();
    assert_eq!(handle.committed_len(), 2);
    assert_eq!(handle.tail_len(), 0);
    surface
        .commit_to(FrameId(4), &mut backend)
        .expect("frame 4");
    assert!(
        subtree_texts(surface.store(), NodeId::ROOT, TextScope::All)
            .join("\n")
            .contains("done.")
    );

    handle.reset();
    assert_eq!(handle.committed_len(), 0);
    assert_eq!(handle.tail_len(), 0);
}

#[test]
fn markdown_view_supports_rtl_dynamic_type_scaling_and_link_context_menu() {
    let src = "## Section One\n\nRead [Guide](https://nativeview.org/guide) or <https://nativeview.org/auto> with `inline_code`.\n\n> Quoted note\n";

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
    assert!(scaled_heading_px > base_heading_px);
    assert_eq!(
        scaled_heading_px,
        scaled_theme.typography.heading.size.round()
    );
    assert!(scaled_body_px > base_body_px);
    assert_eq!(
        scaled_body_px,
        scaled_theme.typography.docs_body.size.round()
    );
    assert!(scaled_code_px > base_code_px);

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
fn markdown_view_pluggable_code_highlighter_overrides_and_falls_back() {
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
    let macro_color = syntax_color(&expected_theme.syntax, MdxTokenKind::Macro);
    // Without `highlight-core` the built-in fallback renders the whole line as one plain run.
    let (fallback_text, fallback_color) = if cfg!(feature = "highlight-core") {
        (
            "let",
            syntax_color(&expected_theme.syntax, MdxTokenKind::Keyword),
        )
    } else {
        ("let fallback_var = 42;", expected_theme.syntax.plain)
    };

    let store = surface.store();
    let mut found_custom_macro = false;
    let mut found_fallback = false;
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(txt) = store.try_row::<TextContent>(id).map(|t| t.text()) {
            let color = store.try_row::<Typography>(id).map(|t| t.color());
            if txt == "SPECIAL_DSL_OP" && color == Some(macro_color.into()) {
                found_custom_macro = true;
            }
            if txt == fallback_text && color == Some(fallback_color.into()) {
                found_fallback = true;
            }
        }
        stack.extend_from_slice(store.children(id));
    }
    assert!(found_custom_macro);
    assert!(
        found_fallback,
        "expected `{fallback_text}` colored {fallback_color:?}"
    );
}

#[test]
fn ambient_highlighter_cache_hits_and_evicts_at_cap() {
    struct CounterHighlighter(Arc<AtomicUsize>);
    impl CodeHighlighter for CounterHighlighter {
        fn highlight(
            &self,
            lang_tag: Option<&str>,
            code: &str,
            highlight_lines: &[usize],
        ) -> Option<Vec<HighlightLine>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            if lang_tag != Some("rust") {
                return None;
            }
            Some(highlight_lines_from_tokens(code, highlight_lines, |emit| {
                emit(HighlightTokenRef {
                    kind: MdxTokenKind::DiffAdd,
                    text: code,
                    start: 0,
                    end: code.len(),
                });
            }))
        }
    }

    let calls = Arc::new(AtomicUsize::new(0));
    let hl: Arc<dyn CodeHighlighter> = Arc::new(CounterHighlighter(Arc::clone(&calls)));
    let ambient = AmbientCodeHighlighter::new(Some(hl), false, false);

    let _ = ambient.highlight_cached(Some("rust"), "let cached = 1;", &[1]);
    let _ = ambient.highlight_cached(Some("rust"), "let cached = 1;", &[1]);
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    for i in 0..300usize {
        let code = format!("let item_{i} = {i};");
        let _ = ambient.highlight_cached(Some("rust"), &code, &[]);
    }
    assert!(ambient.cache_len() <= 256);
}
