//! Integration tests for pluggable [`CodeHighlighter`] propagation across `DocsSiteConfig` /
//! `DocsShell`, `CodeBlockView`, `<CodeGroup>`, `LiveDemoView`, `ApiSignatureView`, `MarkdownView`,
//! and `StreamingMarkdownView` (including O(1)-per-block call-count verification).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_docs::{
    CodeHighlighter, CustomPageRegistry, DocsAppState, DocsHostServices, DocsNavSection, DocsRoute,
    DocsShell, DocsSiteConfig, DocsStateHandle, DocsViewport, MarkdownCallbacks, MarkdownView,
    PlaygroundMeta, PlaygroundRegistry, StreamingMarkdownHandle, StreamingMarkdownView,
    create_docs_surface_with_pages, create_docs_surface_with_state, syntax_color,
};
use nativeview_docs::render::DocsArticle;
use nativeview_docs::render::code_block::CodeBlockView;
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiMember, ApiMemberKind, CodeBlock, CompileOptions,
    HighlightLine, HighlightTokenRef, MdxTokenKind, SiteSource, StreamOptions, compile_site,
    highlight_lines_from_tokens,
};
use nativeview_reactive::provide_context;
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{TextContent, Typography};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{AnyView, ReactiveSurface, Text};

struct CountingTokenHighlighter {
    target_lang: &'static str,
    kind: MdxTokenKind,
    calls: Arc<AtomicUsize>,
}

impl CodeHighlighter for CountingTokenHighlighter {
    fn highlight(
        &self,
        lang_tag: Option<&str>,
        code: &str,
        highlight_lines: &[usize],
    ) -> Option<Vec<HighlightLine>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if lang_tag != Some(self.target_lang) {
            return None;
        }
        Some(highlight_lines_from_tokens(code, highlight_lines, |emit| {
            emit(HighlightTokenRef {
                kind: self.kind,
                text: code,
                start: 0,
                end: code.len(),
            });
        }))
    }
}

fn press_node(surface: &mut ReactiveSurface, id: NodeId) {
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(batch.as_validated());
}

fn has_colored_text(store: &NodeStore, needle: &str, expected_color: nativeview_abi::ColorRgba) -> bool {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if let Some(txt) = store.try_row::<TextContent>(id).map(|t| t.text())
            && txt.contains(needle)
            && store.try_row::<Typography>(id).map(|t| t.color()) == Some(expected_color.into())
        {
            return true;
        }
        stack.extend_from_slice(store.children(id));
    }
    false
}

fn sample_api_index() -> ApiIndex {
    ApiIndex {
        crates: vec![ApiCrate {
            name: "nativeview-demo".into(),
            lib_name: "nativeview_demo".into(),
            version: "0.1.0-rc.1".into(),
            summary: "Demo crate.".into(),
            docs: "Demo docs.".into(),
            published: true,
        }],
        items: vec![ApiItem {
            crate_idx: 0,
            kind: ApiItemKind::Struct,
            name: "DemoHandle".into(),
            module_path: String::new(),
            signature: "pub struct DemoHandle".into(),
            summary: "Demo handle.".into(),
            docs: "Demo docs.".into(),
            source_file: "packages/demo/src/lib.rs".into(),
            source_line: 1,
            members: vec![ApiMember {
                kind: ApiMemberKind::Method,
                name: "ping".into(),
                signature: "pub fn ping(&self) -> bool".into(),
                summary: "Pings handle.".into(),
                docs: "Returns true.".into(),
            }],
        }],
    }
}

#[test]
fn docs_site_config_highlighter_reaches_code_blocks_code_group_live_demo_and_api_signatures() {
    let calls = Arc::new(AtomicUsize::new(0));
    let highlighter: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&calls),
    });

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        r#"---
title: Highlighter Demo
---

```rust
let shell_block = 1;
```

```rust
```

<CodeGroup>
```rust title="Alpha"
let tab_alpha = 10;
```
```rust title="Beta"
let tab_beta = 20;
```
</CodeGroup>

<LiveDemo id="counter" title="Counter Demo" />
"#,
    );
    // Compile with default CompileOptions (no compile-time highlighter) to prove DocsSiteConfig
    // reaches DocsShell even for pre-compiled sites.
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));

    let mut playgrounds = PlaygroundRegistry::new();
    playgrounds.register(
        PlaygroundMeta::new("counter", "Counter Demo", "let demo_code = 99;"),
        || AnyView::new(Text("Live preview")),
    );

    let handle = DocsStateHandle::new();
    let config = DocsSiteConfig::new("Test Docs")
        .with_docs_prefix("/docs")
        .with_state_handle(handle.clone())
        .with_shared_code_highlighter(Arc::clone(&highlighter))
        .with_sections(vec![
            DocsNavSection::new("docs", "Docs", "/docs", "/docs"),
            DocsNavSection::new("api", "API", "/docs/api", "/docs/api"),
        ]);

    let state = DocsAppState::new(
        config.clone(),
        Arc::clone(&site),
        Arc::new(playgrounds),
        DocsHostServices::new(),
        DocsRoute::new("/docs"),
        DocsViewport::desktop_default(),
    )
    .with_api_index(Arc::new(sample_api_index()));

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, state);
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let custom_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);

    // 1. Top-level fenced block and initial CodeGroup tab use custom highlighter; empty block skipped.
    assert!(
        has_colored_text(surface.store(), "let shell_block = 1;", custom_color),
        "DocsShell CodeBlockView must use DocsSiteConfig::code_highlighter"
    );
    assert!(
        has_colored_text(surface.store(), "let tab_alpha = 10;", custom_color),
        "CodeGroup initial tab must use DocsSiteConfig::code_highlighter"
    );
    // Only non-empty rendered blocks (`shell_block` + `tab_alpha` + `tab_beta` or lazy) were called,
    // and empty fenced code block was skipped.
    let calls_after_initial = calls.load(Ordering::Relaxed);
    assert!(calls_after_initial <= 3, "unexpected initial calls: {calls_after_initial}");

    // 2. Switching CodeGroup tabs back and forth must NOT repeatedly invoke the custom highlighter.
    let beta_tab = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == "Beta")
        })
        .expect("Beta tab trigger text");
    let beta_trigger = surface.store().parent(beta_tab).unwrap_or(beta_tab);
    let alpha_tab = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == "Alpha")
        })
        .expect("Alpha tab trigger text");
    let alpha_trigger = surface.store().parent(alpha_tab).unwrap_or(alpha_tab);

    press_node(&mut surface, beta_trigger);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(has_colored_text(surface.store(), "let tab_beta = 20;", custom_color));
    let calls_after_beta = calls.load(Ordering::Relaxed);

    press_node(&mut surface, alpha_trigger);
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    press_node(&mut surface, beta_trigger);
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert_eq!(
        calls.load(Ordering::Relaxed),
        calls_after_beta,
        "switching CodeGroup tabs back and forth must not re-invoke CodeHighlighter"
    );

    // 3. LiveDemoView Code tab must use the ambient DocsSiteConfig CodeHighlighter.
    let demo_code_tab = surface
        .store()
        .get_by_test_id("docs-demo-tab-code-counter")
        .expect("LiveDemo Code tab");
    press_node(&mut surface, demo_code_tab);
    surface.commit_to(FrameId(5), &mut backend).expect("frame 5");
    assert!(
        has_colored_text(surface.store(), "let demo_code = 99;", custom_color),
        "LiveDemoView Code tab must use DocsSiteConfig::code_highlighter"
    );

    // 4. ApiSignatureView must use the ambient DocsSiteConfig CodeHighlighter.
    let api_state = DocsAppState::new(
        config.with_state_handle(DocsStateHandle::new()),
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/api/nativeview-demo/struct.DemoHandle"),
        DocsViewport::desktop_default(),
    )
    .with_api_index(Arc::new(sample_api_index()));
    let mut api_surface = create_docs_surface_with_state(SurfaceId::ROOT, api_state);
    let mut api_backend = HeadlessBackend::new();
    api_surface
        .commit_to(FrameId(1), &mut api_backend)
        .expect("api page frame");
    assert!(
        has_colored_text(api_surface.store(), "pub struct DemoHandle", custom_color),
        "ApiSignatureView item signature must use DocsSiteConfig::code_highlighter"
    );
    assert!(
        has_colored_text(api_surface.store(), "pub fn ping(&self) -> bool", custom_color),
        "ApiSignatureView member signature must use DocsSiteConfig::code_highlighter"
    );
}

#[test]
fn streaming_markdown_view_highlights_n_blocks_in_linear_o_n_calls_not_o_n_squared() {
    let calls = Arc::new(AtomicUsize::new(0));
    let highlighter: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "mydsl",
        kind: MdxTokenKind::Macro,
        calls: Arc::clone(&calls),
    });

    let stream = StreamingMarkdownHandle::with_options(StreamOptions {
        close_unclosed_inlines: true,
        highlight_streaming_code: false,
    });
    let stream_for_view = stream.clone();
    let hl_for_view = Arc::clone(&highlighter);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        let callbacks = MarkdownCallbacks::new().with_shared_code_highlighter(Arc::clone(&hl_for_view));
        ThemeProvider::new().theme(theme).children(
            StreamingMarkdownView::new(stream_for_view.clone())
                .callbacks(Some(callbacks))
                .scope_prefix("stream-hl".to_owned()),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("initial frame");

    let block_count = 8usize;
    for i in 0..block_count {
        let _ = stream.push_chunk(&format!("```mydsl\nSTREAM_OP_{i}\n```\n\n"));
        surface
            .commit_to(FrameId((i + 2) as u64), &mut backend)
            .expect("stream commit");
    }
    let _ = stream.finish();
    surface
        .commit_to(FrameId((block_count + 2) as u64), &mut backend)
        .expect("finish commit");

    assert_eq!(
        calls.load(Ordering::Relaxed),
        block_count,
        "StreamingMarkdownView must invoke custom CodeHighlighter O(1) per block ({block_count}), not O(N^2)"
    );

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let macro_color = syntax_color(&dark_theme.syntax, MdxTokenKind::Macro);
    for i in 0..block_count {
        assert!(
            has_colored_text(surface.store(), &format!("STREAM_OP_{i}"), macro_color),
            "streamed block {i} must render custom highlighter color"
        );
    }
}

#[test]
fn markdown_view_code_group_tab_switches_never_reinvoke_highlighter() {
    let calls = Arc::new(AtomicUsize::new(0));
    let highlighter: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "mydsl",
        kind: MdxTokenKind::Attribute,
        calls: Arc::clone(&calls),
    });

    let src = r#"<CodeGroup>
```mydsl title="First"
FIRST_OP
```
```mydsl title="Second"
SECOND_OP
```
</CodeGroup>
"#;
    let hl_for_view = Arc::clone(&highlighter);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        let callbacks = MarkdownCallbacks::new().with_shared_code_highlighter(Arc::clone(&hl_for_view));
        ThemeProvider::new().theme(theme).children(
            MarkdownView::new(src.to_owned())
                .callbacks(Some(callbacks))
                .scope_prefix("cg".to_owned()),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    // Both blocks inside CodeGroup were highlighted once during parse (2 calls total).
    assert_eq!(calls.load(Ordering::Relaxed), 2);

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let attr_color = syntax_color(&dark_theme.syntax, MdxTokenKind::Attribute);
    assert!(has_colored_text(surface.store(), "FIRST_OP", attr_color));

    let second_text = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == "Second")
        })
        .expect("Second tab text");
    let second_trigger = surface.store().parent(second_text).unwrap_or(second_text);

    press_node(&mut surface, second_trigger);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(has_colored_text(surface.store(), "SECOND_OP", attr_color));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        2,
        "switching CodeGroup tabs in MarkdownView must perform zero additional highlight calls"
    );
}

#[test]
fn markdown_callbacks_highlighter_overrides_outer_docs_app_highlighter() {
    let h1_calls = Arc::new(AtomicUsize::new(0));
    let h2_calls = Arc::new(AtomicUsize::new(0));
    let h1: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&h1_calls),
    });
    let h2: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffDel,
        calls: Arc::clone(&h2_calls),
    });

    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Home\n---\n\n# Home\n");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));

    let h2_for_page = Arc::clone(&h2);
    let mut custom_pages = CustomPageRegistry::new();
    custom_pages.register("/override", move || {
        // Provide MarkdownCallbacks(H2) directly inside DocsApp(H1) WITHOUT a MarkdownView wrapper,
        // proving CodeBlockView resolves MarkdownCallbacks before outer AmbientCodeHighlighter(H1).
        provide_context(MarkdownCallbacks::new().with_shared_code_highlighter(Arc::clone(&h2_for_page)));
        AnyView::new(CodeBlockView::new(
            CodeBlock {
                lang: Some("rust".to_owned()),
                title: None,
                code: "let nested_override = 7;".to_owned(),
                highlight_lines: Vec::new(),
                show_line_numbers: false,
                live: false,
                meta: String::new(),
                highlighted: Vec::new(),
                line: 1,
            },
            "override-cb".to_owned(),
        ))
    });

    let config = DocsSiteConfig::new("Override Test")
        .with_docs_prefix("/docs")
        .with_shared_code_highlighter(Arc::clone(&h1));

    let mut surface = create_docs_surface_with_pages(
        SurfaceId::ROOT,
        "/override",
        DocsViewport::desktop_default(),
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(custom_pages),
        DocsHostServices::new(),
    );
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("override frame");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let h1_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    let h2_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffDel);

    assert!(
        has_colored_text(surface.store(), "let nested_override = 7;", h2_color),
        "inner MarkdownCallbacks::code_highlighter (H2) must override outer DocsApp AmbientCodeHighlighter (H1)"
    );
    assert!(
        !has_colored_text(surface.store(), "let nested_override = 7;", h1_color),
        "outer H1 color must not be used when inner MarkdownCallbacks provides H2"
    );
    assert_eq!(h1_calls.load(Ordering::Relaxed), 0);
    assert_eq!(h2_calls.load(Ordering::Relaxed), 1);
}

#[test]
fn streaming_markdown_view_defers_unclosed_fence_highlighting_until_commit() {
    let calls = Arc::new(AtomicUsize::new(0));
    let hl: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "mydsl",
        kind: MdxTokenKind::Macro,
        calls: Arc::clone(&calls),
    });

    let stream = StreamingMarkdownHandle::with_options(StreamOptions {
        close_unclosed_inlines: true,
        highlight_streaming_code: false,
    })
    .with_shared_code_highlighter(Arc::clone(&hl));
    let stream_for_view = stream.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        ThemeProvider::new().theme(theme).children(
            StreamingMarkdownView::new(stream_for_view.clone()).scope_prefix("defer-hl".to_owned()),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let plain_color = dark_theme.syntax.plain;
    let macro_color = syntax_color(&dark_theme.syntax, MdxTokenKind::Macro);

    // Stream an unclosed fenced code block across 4 chunks: 0 highlighter calls while streaming.
    for (idx, chunk) in [
        "```mydsl\n",
        "STEP_ONE\n",
        "STEP_TWO\n",
        "STEP_THREE\n",
    ]
    .into_iter()
    .enumerate()
    {
        let _ = stream.push_chunk(chunk);
        surface
            .commit_to(FrameId((idx + 2) as u64), &mut backend)
            .expect("chunk frame");
        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "highlight_streaming_code=false must make 0 highlighter calls while fence is open (chunk {idx})"
        );
    }
    assert!(
        has_colored_text(surface.store(), "STEP_THREE", plain_color),
        "deferred tail code block must render plain text while streaming"
    );

    // Close and commit the fence -> strictly 1 highlighter call total and custom color renders.
    let _ = stream.push_chunk("```\n\n");
    surface.commit_to(FrameId(10), &mut backend).expect("commit frame");
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "closing deferred fence must invoke highlighter strictly once on commit"
    );
    assert!(
        has_colored_text(surface.store(), "STEP_THREE", macro_color),
        "committed code block must render custom highlighter color"
    );
}

#[test]
fn streaming_markdown_view_syncs_set_code_highlighter_after_mount_and_invalidates_cache() {
    let h1_calls = Arc::new(AtomicUsize::new(0));
    let h2_calls = Arc::new(AtomicUsize::new(0));
    let h1: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "mydsl",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&h1_calls),
    });
    let h2: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "mydsl",
        kind: MdxTokenKind::DiffDel,
        calls: Arc::clone(&h2_calls),
    });

    let stream = StreamingMarkdownHandle::new().with_shared_code_highlighter(Arc::clone(&h1));
    let stream_for_view = stream.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        ThemeProvider::new().theme(theme).children(
            StreamingMarkdownView::new(stream_for_view.clone()).scope_prefix("swap-hl".to_owned()),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let h1_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    let h2_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffDel);

    let _ = stream.push_chunk("```mydsl\nSWAP_TOKEN\n```\n\n");
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    assert!(has_colored_text(surface.store(), "SWAP_TOKEN", h1_color));
    assert_eq!(h1_calls.load(Ordering::Relaxed), 1);

    // Swap to H2 after mount: committed block re-highlights and AmbientCodeHighlighter syncs.
    stream.set_code_highlighter(Some(Arc::clone(&h2)));
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert!(
        has_colored_text(surface.store(), "SWAP_TOKEN", h2_color),
        "stream.set_code_highlighter(Some(H2)) must update rendered tokens after mount"
    );
    assert_eq!(h2_calls.load(Ordering::Relaxed), 1);

    // Clear highlighter after mount: must fall back to limn-hl (neither H1 nor H2 color).
    stream.set_code_highlighter(None);
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert!(!has_colored_text(surface.store(), "SWAP_TOKEN", h1_color));
    assert!(!has_colored_text(surface.store(), "SWAP_TOKEN", h2_color));
}

#[test]
fn docs_shell_honors_own_code_highlighter_even_under_outer_ambient() {
    let h1_calls = Arc::new(AtomicUsize::new(0));
    let h2_calls = Arc::new(AtomicUsize::new(0));
    let h1: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&h1_calls),
    });
    let h2: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffDel,
        calls: Arc::clone(&h2_calls),
    });

    let mut site_src = SiteSource::new();
    site_src.insert("index.mdx", "---\ntitle: Root\n---\n\n# Root\n");
    let site = Arc::new(compile_site(&site_src, &CompileOptions::default()));

    // Outer DocsApp provides DocsState with config.code_highlighter = H2.
    // The custom page mounts a StreamingMarkdownView providing AmbientCodeHighlighter(H1)
    // and nests a DocsShell inside it; DocsShell must detect H1 != H2 and re-provide H2.
    let nested_entered = Arc::new(AtomicBool::new(false));
    let h1_for_outer_ambient = Arc::clone(&h1);
    let mut custom_pages = CustomPageRegistry::new();
    custom_pages.register("/nested-shell", move || {
        if !nested_entered.swap(true, Ordering::Relaxed) {
            let stream = StreamingMarkdownHandle::new()
                .with_shared_code_highlighter(Arc::clone(&h1_for_outer_ambient));
            let _ = stream.push_chunk("Outer ambient wrapper\n\n");
            let callbacks = MarkdownCallbacks::new()
                .with_custom_block(|_block| Some(AnyView::new(DocsShell::new())));
            AnyView::new(
                StreamingMarkdownView::new(stream)
                    .callbacks(Some(callbacks))
                    .scope_prefix("outer-ambient".to_owned()),
            )
        } else {
            AnyView::new(CodeBlockView::new(
                CodeBlock {
                    lang: Some("rust".to_owned()),
                    title: None,
                    code: "let inner_shell_code = 42;".to_owned(),
                    highlight_lines: Vec::new(),
                    show_line_numbers: false,
                    live: false,
                    meta: String::new(),
                    highlighted: Vec::new(),
                    line: 1,
                },
                "inner-shell-cb".to_owned(),
            ))
        }
    });

    let config = DocsSiteConfig::new("Shell Override Test")
        .with_docs_prefix("/docs")
        .with_shared_code_highlighter(Arc::clone(&h2));

    let mut surface = create_docs_surface_with_pages(
        SurfaceId::ROOT,
        "/nested-shell",
        DocsViewport::desktop_default(),
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(custom_pages),
        DocsHostServices::new(),
    );
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("nested shell frame");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let h1_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    let h2_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffDel);

    assert!(
        has_colored_text(surface.store(), "let inner_shell_code = 42;", h2_color),
        "DocsShell must honor its own config.code_highlighter (H2) even under a mismatched outer AmbientCodeHighlighter (H1)"
    );
    assert!(
        !has_colored_text(surface.store(), "let inner_shell_code = 42;", h1_color),
        "outer mismatched AmbientCodeHighlighter (H1) must not shadow DocsShell's own highlighter (H2)"
    );
    assert_eq!(h1_calls.load(Ordering::Relaxed), 0);
    assert_eq!(h2_calls.load(Ordering::Relaxed), 1);
}

#[test]
fn streaming_markdown_view_resets_defer_context_for_committed_branch_and_syncs_tail_demo_ambient() {
    // Part 1: Nesting StreamingMarkdownView inside an outer deferred tail must NOT leak
    // DeferCodeHighlighting(true) into the inner StreamingMarkdownView's committed branch.
    let inner_calls = Arc::new(AtomicUsize::new(0));
    let inner_hl: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&inner_calls),
    });

    let outer_stream = StreamingMarkdownHandle::with_options(StreamOptions {
        close_unclosed_inlines: true,
        highlight_streaming_code: false,
    });
    let _ = outer_stream.push_chunk("Outer streaming tail paragraph");
    assert_eq!(outer_stream.committed_len(), 0);
    assert!(outer_stream.tail_len() > 0);

    let inner_stream = StreamingMarkdownHandle::new().with_shared_code_highlighter(Arc::clone(&inner_hl));
    let _ = inner_stream.push_chunk("Committed marker\n\n");
    assert!(inner_stream.committed_len() > 0);

    let outer_stream_for_view = outer_stream.clone();
    let inner_stream_for_view = inner_stream.clone();
    let mut nested_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
        let inner_stream_cb = inner_stream_for_view.clone();
        let outer_callbacks = MarkdownCallbacks::new().with_custom_block(move |_block| {
            let inner_callbacks = MarkdownCallbacks::new().with_custom_block(|_inner_block| {
                // Render a CodeBlockView with empty `highlighted` inside the inner committed branch:
                // if outer DeferCodeHighlighting(true) leaked, CodeBlockView would skip highlighting.
                Some(AnyView::new(CodeBlockView::new(
                    CodeBlock {
                        lang: Some("rust".to_owned()),
                        title: None,
                        code: "let committed_nested = 9;".to_owned(),
                        highlight_lines: Vec::new(),
                        show_line_numbers: false,
                        live: false,
                        meta: String::new(),
                        highlighted: Vec::new(),
                        line: 1,
                    },
                    "nested-committed-cb".to_owned(),
                )))
            });
            Some(AnyView::new(
                StreamingMarkdownView::new(inner_stream_cb.clone())
                    .callbacks(Some(inner_callbacks))
                    .scope_prefix("inner-stream".to_owned()),
            ))
        });
        ThemeProvider::new().theme(theme).children(
            StreamingMarkdownView::new(outer_stream_for_view.clone())
                .callbacks(Some(outer_callbacks))
                .scope_prefix("outer-stream".to_owned()),
        )
    });
    let mut nested_backend = HeadlessBackend::new();
    nested_surface
        .commit_to(FrameId(1), &mut nested_backend)
        .expect("nested stream frame");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let diff_add_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    assert!(
        has_colored_text(nested_surface.store(), "let committed_nested = 9;", diff_add_color),
        "inner StreamingMarkdownView committed branch must reset DeferCodeHighlighting(false)"
    );
    assert_eq!(inner_calls.load(Ordering::Relaxed), 1);

    // Part 2: Calling set_code_highlighter when `committed` is empty and `tail` holds a non-CodeBlock
    // consumer (`<LiveDemo />`) must immediately sync AmbientCodeHighlighter and re-render the tail.
    let h1_calls = Arc::new(AtomicUsize::new(0));
    let h2_calls = Arc::new(AtomicUsize::new(0));
    let h1: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&h1_calls),
    });
    let h2: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffDel,
        calls: Arc::clone(&h2_calls),
    });

    let demo_stream = StreamingMarkdownHandle::new().with_shared_code_highlighter(Arc::clone(&h1));
    let _ = demo_stream.push_chunk("<LiveDemo id=\"tail-demo\" title=\"Tail Demo\" />");
    assert_eq!(demo_stream.committed_len(), 0);
    assert!(demo_stream.tail_len() > 0);

    let mut playgrounds = PlaygroundRegistry::new();
    playgrounds.register(
        PlaygroundMeta::new("tail-demo", "Tail Demo", "let tail_demo_code = 77;"),
        || AnyView::new(Text("Demo preview")),
    );
    let mut empty_src = SiteSource::new();
    empty_src.insert("index.mdx", "---\ntitle: Demo\n---\n");
    let demo_site = Arc::new(compile_site(&empty_src, &CompileOptions::default()));
    let demo_stream_for_view = demo_stream.clone();
    let mut demo_pages = CustomPageRegistry::new();
    demo_pages.register("/tail-demo", move || {
        AnyView::new(
            StreamingMarkdownView::new(demo_stream_for_view.clone())
                .scope_prefix("tail-demo-stream".to_owned()),
        )
    });
    let mut demo_surface = create_docs_surface_with_pages(
        SurfaceId::ROOT,
        "/tail-demo",
        DocsViewport::desktop_default(),
        DocsSiteConfig::new("Demo").with_docs_prefix("/docs"),
        demo_site,
        Arc::new(playgrounds),
        Arc::new(demo_pages),
        DocsHostServices::new(),
    );
    let mut demo_backend = HeadlessBackend::new();
    demo_surface
        .commit_to(FrameId(1), &mut demo_backend)
        .expect("tail demo initial frame");

    // Open the Code tab while H1 is active -> H1 highlights the demo code.
    let code_tab = demo_surface
        .store()
        .get_by_test_id("docs-demo-tab-code-tail-demo")
        .expect("tail demo code tab");
    press_node(&mut demo_surface, code_tab);
    demo_surface
        .commit_to(FrameId(2), &mut demo_backend)
        .expect("tail demo code tab frame");
    let h1_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    let h2_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffDel);
    assert!(has_colored_text(
        demo_surface.store(),
        "let tail_demo_code = 77;",
        h1_color
    ));

    // Swap to H2 while `committed` is STILL empty and `tail` holds only `<LiveDemo />`.
    assert_eq!(demo_stream.committed_len(), 0);
    demo_stream.set_code_highlighter(Some(Arc::clone(&h2)));
    demo_surface
        .commit_to(FrameId(3), &mut demo_backend)
        .expect("tail demo swap frame");
    assert!(
        has_colored_text(demo_surface.store(), "let tail_demo_code = 77;", h2_color),
        "set_code_highlighter must sync AmbientCodeHighlighter and re-render non-CodeBlock tail consumers even when committed is empty"
    );
    assert!(
        !has_colored_text(demo_surface.store(), "let tail_demo_code = 77;", h1_color),
        "stale H1 tokens must be invalidated after set_code_highlighter"
    );
    assert_eq!(h2_calls.load(Ordering::Relaxed), 1);
}

#[test]
fn docs_shell_nested_in_markdown_view_with_same_highlighter_invokes_config_highlighter() {
    let calls = Arc::new(AtomicUsize::new(0));
    let shared_hl: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&calls),
    });

    // `compile_site` pre-populates `block.highlighted` using `limn-hl` at compile time.
    let mut site_src = SiteSource::new();
    site_src.insert(
        "index.mdx",
        "---\ntitle: Nested\n---\n\n```rust\nlet shell_prehighlighted = 123;\n```\n",
    );
    let site = Arc::new(compile_site(&site_src, &CompileOptions::default()));
    let compiled_page = site.pages[0].clone();
    assert!(
        !compiled_page.blocks.is_empty(),
        "compiled docs page must contain pre-highlighted code block"
    );

    let nested_entered = Arc::new(AtomicBool::new(false));
    let hl_for_outer = Arc::clone(&shared_hl);
    let mut custom_pages = CustomPageRegistry::new();
    custom_pages.register("/nested-md", move || {
        if !nested_entered.swap(true, Ordering::Relaxed) {
            let callbacks = MarkdownCallbacks::new()
                .with_shared_code_highlighter(Arc::clone(&hl_for_outer))
                .with_custom_block(|block| {
                    if matches!(
                        block,
                        nativeview_mdx::Block::Paragraph { content, .. }
                            if matches!(content.as_slice(), [nativeview_mdx::Inline::Text(t)] if t == "OUTER_SHELL_HOST")
                    ) {
                        Some(AnyView::new(DocsShell::new()))
                    } else {
                        None
                    }
                });
            AnyView::new(
                MarkdownView::new("OUTER_SHELL_HOST\n\n".to_owned())
                    .callbacks(Some(callbacks))
                    .scope_prefix("outer-md-same-arc".to_owned()),
            )
        } else {
            AnyView::new(DocsArticle::new(compiled_page.clone()))
        }
    });

    let config = DocsSiteConfig::new("Nested Docs")
        .with_docs_prefix("/docs")
        .with_shared_code_highlighter(Arc::clone(&shared_hl));
    let mut surface = create_docs_surface_with_pages(
        SurfaceId::ROOT,
        "/nested-md",
        DocsViewport::desktop_default(),
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(custom_pages),
        DocsHostServices::new(),
    );
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("nested docs shell in MarkdownView frame");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let hl_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    assert!(
        has_colored_text(surface.store(), "let shell_prehighlighted = 123;", hl_color),
        "DocsShell nested inside MarkdownView with the same Arc highlighter must not inherit prehighlighted_at_parse=true"
    );
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "DocsShell must invoke config.code_highlighter once on its compiled page code block"
    );
}

#[test]
fn docs_shell_nested_in_streaming_markdown_view_with_same_highlighter_isolated_from_swap() {
    let h1_calls = Arc::new(AtomicUsize::new(0));
    let h2_calls = Arc::new(AtomicUsize::new(0));
    let h1: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&h1_calls),
    });
    let h2: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffDel,
        calls: Arc::clone(&h2_calls),
    });

    let mut site_src = SiteSource::new();
    site_src.insert(
        "index.mdx",
        "---\ntitle: StreamNested\n---\n\n<CodeGroup>\n```rust title=\"Alpha\"\nlet alpha_code = 1;\n```\n```rust title=\"Beta\"\nlet beta_code = 2;\n```\n</CodeGroup>\n",
    );
    let site = Arc::new(compile_site(&site_src, &CompileOptions::default()));
    let compiled_page = site.pages[0].clone();

    let stream = StreamingMarkdownHandle::new().with_shared_code_highlighter(Arc::clone(&h1));
    let _ = stream.push_chunk("OUTER_SHELL_HOST\n\n");
    let _ = stream.finish();

    let nested_entered = Arc::new(AtomicBool::new(false));
    let stream_for_view = stream.clone();
    let mut custom_pages = CustomPageRegistry::new();
    custom_pages.register("/nested-stream", move || {
        if !nested_entered.swap(true, Ordering::Relaxed) {
            let callbacks = MarkdownCallbacks::new().with_custom_block(|block| {
                if matches!(
                    block,
                    nativeview_mdx::Block::Paragraph { content, .. }
                        if matches!(content.as_slice(), [nativeview_mdx::Inline::Text(t)] if t == "OUTER_SHELL_HOST")
                ) {
                    Some(AnyView::new(DocsShell::new()))
                } else {
                    None
                }
            });
            AnyView::new(
                StreamingMarkdownView::new(stream_for_view.clone())
                    .callbacks(Some(callbacks))
                    .scope_prefix("outer-stream-same-arc".to_owned()),
            )
        } else {
            AnyView::new(DocsArticle::new(compiled_page.clone()))
        }
    });

    let config = DocsSiteConfig::new("Stream Nested Docs")
        .with_docs_prefix("/docs")
        .with_shared_code_highlighter(Arc::clone(&h1));
    let mut surface = create_docs_surface_with_pages(
        SurfaceId::ROOT,
        "/nested-stream",
        DocsViewport::desktop_default(),
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(custom_pages),
        DocsHostServices::new(),
    );
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let h1_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    let h2_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffDel);
    assert!(
        has_colored_text(surface.store(), "let alpha_code = 1;", h1_color),
        "initial DocsShell tab must use H1 even when nested in StreamingMarkdownView sharing the same Arc"
    );
    assert_eq!(h1_calls.load(Ordering::Relaxed), 1);
    assert_eq!(h2_calls.load(Ordering::Relaxed), 0);

    // Swap the outer StreamingMarkdownHandle's highlighter to H2 after mount.
    stream.set_code_highlighter(Some(Arc::clone(&h2)));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("frame 2");

    // Switch to tab "Beta" inside DocsShell: it must STILL render with H1, not H2!
    let beta_tab = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == "Beta")
        })
        .map(|id| surface.store().parent(id).unwrap_or(id))
        .expect("Beta tab trigger");
    press_node(&mut surface, beta_tab);
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("frame 3");

    assert!(
        has_colored_text(surface.store(), "let beta_code = 2;", h1_color),
        "DocsShell ambient highlighter must stay isolated from outer stream.set_code_highlighter swaps"
    );
    assert!(
        !has_colored_text(surface.store(), "let beta_code = 2;", h2_color),
        "outer StreamingMarkdownView swap to H2 must not leak into nested DocsShell"
    );
    // Frame 1 highlighted Alpha (1), frame 2's committed_rev remounted DocsShell with Alpha (2),
    // and frame 3 switched to Beta (3) — every call used H1 and zero calls leaked to H2.
    assert_eq!(h1_calls.load(Ordering::Relaxed), 3);
    assert_eq!(h2_calls.load(Ordering::Relaxed), 0);
}

#[test]
fn docs_shell_none_highlighter_shadows_outer_markdown_view_and_streaming_swap() {
    let h1_calls = Arc::new(AtomicUsize::new(0));
    let h2_calls = Arc::new(AtomicUsize::new(0));
    let h1: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&h1_calls),
    });
    let h2: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffDel,
        calls: Arc::clone(&h2_calls),
    });

    let mut site_src = SiteSource::new();
    site_src.insert("index.mdx", "---\ntitle: Root\n---\n\n# Root\n");
    let site = Arc::new(compile_site(&site_src, &CompileOptions::default()));

    // Part 1: DocsShell(config.code_highlighter=None) nested inside MarkdownView(H1) must shadow H1.
    let md_entered = Arc::new(AtomicBool::new(false));
    let h1_for_md = Arc::clone(&h1);
    let mut md_pages = CustomPageRegistry::new();
    md_pages.register("/shell-under-md", move || {
        if !md_entered.swap(true, Ordering::Relaxed) {
            let callbacks = MarkdownCallbacks::new()
                .with_shared_code_highlighter(Arc::clone(&h1_for_md))
                .with_custom_block(|_block| Some(AnyView::new(DocsShell::new())));
            AnyView::new(
                MarkdownView::new("OUTER_MD_HOST\n\n".to_owned())
                    .callbacks(Some(callbacks))
                    .scope_prefix("outer-md-h1".to_owned()),
            )
        } else {
            AnyView::new(CodeBlockView::new(
                CodeBlock {
                    lang: Some("rust".to_owned()),
                    title: None,
                    code: "let under_md_shell = 1;".to_owned(),
                    highlight_lines: Vec::new(),
                    show_line_numbers: false,
                    live: false,
                    meta: String::new(),
                    highlighted: Vec::new(),
                    line: 1,
                },
                "under-md-cb".to_owned(),
            ))
        }
    });

    let mut md_surface = create_docs_surface_with_pages(
        SurfaceId::ROOT,
        "/shell-under-md",
        DocsViewport::desktop_default(),
        DocsSiteConfig::new("MD Shadow").with_docs_prefix("/docs"),
        Arc::clone(&site),
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(md_pages),
        DocsHostServices::new(),
    );
    let mut backend = HeadlessBackend::new();
    md_surface
        .commit_to(FrameId(1), &mut backend)
        .expect("md shadow frame");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let h1_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    let h2_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffDel);
    assert_eq!(h1_calls.load(Ordering::Relaxed), 0);
    assert!(!has_colored_text(md_surface.store(), "under_md_shell", h1_color));

    // Part 2: DocsShell(None) nested inside StreamingMarkdownView(None -> H2) stays isolated after swap.
    let stream = StreamingMarkdownHandle::new();
    let _ = stream.push_chunk("OUTER_STREAM_HOST\n\n");
    let _ = stream.finish();
    let stream_entered = Arc::new(AtomicBool::new(false));
    let stream_for_page = stream.clone();
    let mut stream_pages = CustomPageRegistry::new();
    stream_pages.register("/shell-under-stream", move || {
        if !stream_entered.swap(true, Ordering::Relaxed) {
            let callbacks = MarkdownCallbacks::new()
                .with_custom_block(|_block| Some(AnyView::new(DocsShell::new())));
            AnyView::new(
                StreamingMarkdownView::new(stream_for_page.clone())
                    .callbacks(Some(callbacks))
                    .scope_prefix("outer-stream-none".to_owned()),
            )
        } else {
            AnyView::new(CodeBlockView::new(
                CodeBlock {
                    lang: Some("rust".to_owned()),
                    title: None,
                    code: "let under_stream_shell = 2;".to_owned(),
                    highlight_lines: Vec::new(),
                    show_line_numbers: false,
                    live: false,
                    meta: String::new(),
                    highlighted: Vec::new(),
                    line: 1,
                },
                "under-stream-cb".to_owned(),
            ))
        }
    });

    let mut stream_surface = create_docs_surface_with_pages(
        SurfaceId::ROOT,
        "/shell-under-stream",
        DocsViewport::desktop_default(),
        DocsSiteConfig::new("Stream Shadow").with_docs_prefix("/docs"),
        site,
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(stream_pages),
        DocsHostServices::new(),
    );
    stream_surface
        .commit_to(FrameId(1), &mut backend)
        .expect("stream shadow frame 1");
    stream.set_code_highlighter(Some(Arc::clone(&h2)));
    stream_surface
        .commit_to(FrameId(2), &mut backend)
        .expect("stream shadow frame 2");

    assert_eq!(
        h2_calls.load(Ordering::Relaxed),
        0,
        "DocsShell(None) must shadow outer StreamingMarkdownView highlighter even after swap to H2"
    );
    assert!(!has_colored_text(
        stream_surface.store(),
        "under_stream_shell",
        h2_color
    ));
}

#[test]
fn docs_shell_none_highlighter_shadows_outer_ambient_and_resets_deferred_tail() {
    let outer_calls = Arc::new(AtomicUsize::new(0));
    let outer_hl: Arc<dyn CodeHighlighter> = Arc::new(CountingTokenHighlighter {
        target_lang: "rust",
        kind: MdxTokenKind::DiffAdd,
        calls: Arc::clone(&outer_calls),
    });

    let mut site_src = SiteSource::new();
    site_src.insert("index.mdx", "---\ntitle: Root\n---\n\n# Root\n");
    let site = Arc::new(compile_site(&site_src, &CompileOptions::default()));

    // Outer StreamingMarkdownView has highlight_streaming_code=false + an unclosed tail paragraph
    // (providing BOTH DeferCodeHighlighting(true) AND AmbientCodeHighlighter(Some(outer_hl))).
    // Inside that deferred tail, mount DocsShell whose config.code_highlighter == None.
    let outer_stream = StreamingMarkdownHandle::with_options(StreamOptions {
        close_unclosed_inlines: true,
        highlight_streaming_code: false,
    })
    .with_shared_code_highlighter(Arc::clone(&outer_hl));
    let _ = outer_stream.push_chunk("DEFERRED_TAIL_HOST");
    assert_eq!(outer_stream.committed_len(), 0);
    assert!(outer_stream.tail_len() > 0);

    let nested_entered = Arc::new(AtomicBool::new(false));
    let stream_for_page = outer_stream.clone();
    let mut custom_pages = CustomPageRegistry::new();
    custom_pages.register("/shell-none-tail", move || {
        if !nested_entered.swap(true, Ordering::Relaxed) {
            let callbacks = MarkdownCallbacks::new()
                .with_custom_block(|_block| Some(AnyView::new(DocsShell::new())));
            AnyView::new(
                StreamingMarkdownView::new(stream_for_page.clone())
                    .callbacks(Some(callbacks))
                    .scope_prefix("outer-deferred-hl".to_owned()),
            )
        } else {
            AnyView::new(CodeBlockView::new(
                CodeBlock {
                    lang: Some("rust".to_owned()),
                    title: None,
                    code: "let docs_shell_none_tail = 42;".to_owned(),
                    highlight_lines: Vec::new(),
                    show_line_numbers: false,
                    live: false,
                    meta: String::new(),
                    highlighted: Vec::new(),
                    line: 1,
                },
                "shell-none-tail-cb".to_owned(),
            ))
        }
    });

    let config = DocsSiteConfig::new("None Shell").with_docs_prefix("/docs");
    let mut surface = create_docs_surface_with_pages(
        SurfaceId::ROOT,
        "/shell-none-tail",
        DocsViewport::desktop_default(),
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        Arc::new(custom_pages),
        DocsHostServices::new(),
    );
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let dark_theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    let outer_color = syntax_color(&dark_theme.syntax, MdxTokenKind::DiffAdd);
    let kw_color = syntax_color(&dark_theme.syntax, MdxTokenKind::Keyword);

    assert_eq!(
        outer_calls.load(Ordering::Relaxed),
        0,
        "DocsShell with config.code_highlighter=None must shadow outer AmbientCodeHighlighter"
    );
    assert!(
        !has_colored_text(surface.store(), "docs_shell_none_tail", outer_color),
        "outer StreamingMarkdownView highlighter must not leak into DocsShell(None)"
    );
    assert!(
        has_colored_text(surface.store(), "let", kw_color),
        "DocsShell must reset DeferCodeHighlighting(false) so limn-hl highlights code blocks instead of leaving them plain"
    );
}
