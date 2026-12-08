//! Integration tests for pluggable [`CodeHighlighter`] propagation across `DocsSiteConfig` /
//! `DocsShell`, `CodeBlockView`, `<CodeGroup>`, `LiveDemoView`, `ApiSignatureView`, `MarkdownView`,
//! and `StreamingMarkdownView` (including O(1)-per-block call-count verification).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_docs::{
    CodeHighlighter, DocsAppState, DocsHostServices, DocsNavSection, DocsRoute, DocsSiteConfig,
    DocsStateHandle, DocsViewport, MarkdownCallbacks, MarkdownView, PlaygroundMeta,
    PlaygroundRegistry, StreamingMarkdownHandle, StreamingMarkdownView,
    create_docs_surface_with_state, syntax_color,
};
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiMember, ApiMemberKind, CompileOptions,
    HighlightLine, HighlightTokenRef, MdxTokenKind, SiteSource, StreamOptions, compile_site,
    highlight_lines_from_tokens,
};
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
