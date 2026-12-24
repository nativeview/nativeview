use super::*;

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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
        has_colored_text(api_surface.store(), "fn ping(&self) -> ", custom_color),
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
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
                highlighted: nativeview_mdx::HighlightedCode::new(),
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
        ThemeProvider::new().theme(theme).children(
            StreamingMarkdownView::new(stream_for_view.clone()).scope_prefix("defer-hl".to_owned()),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
        ThemeProvider::new().theme(theme).children(
            StreamingMarkdownView::new(stream_for_view.clone()).scope_prefix("swap-hl".to_owned()),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
                    highlighted: nativeview_mdx::HighlightedCode::new(),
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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

