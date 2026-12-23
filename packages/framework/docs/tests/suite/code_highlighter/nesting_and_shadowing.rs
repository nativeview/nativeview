use super::*;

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
        let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
                        highlighted: nativeview_mdx::HighlightedCode::new(),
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
                    highlighted: nativeview_mdx::HighlightedCode::new(),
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
                    highlighted: nativeview_mdx::HighlightedCode::new(),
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
                    highlighted: nativeview_mdx::HighlightedCode::new(),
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

    let dark_theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);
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
