use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_mdx::{
    compile_site, highlight_lines_from_tokens, CodeHighlighter, CompileOptions, HighlightedCode,
    HighlightTokenRef, MdxTokenKind, SiteSource,
};
use nativeview_reactive::provide_context;
use nativeview_tables::tables::TextContent;
use nativeview_view::ReactiveSurface;

use super::DocsShell;
use crate::{
    DocsAppState, DocsHostServices, DocsRoute, DocsSiteConfig, DocsState, DocsViewport,
    PlaygroundRegistry,
};

struct TestCounterHighlighter(Arc<AtomicUsize>);

impl CodeHighlighter for TestCounterHighlighter {
    fn highlight(
        &self,
        lang_tag: Option<&str>,
        code: &str,
        highlight_lines: &[usize],
    ) -> Option<HighlightedCode> {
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

#[test]
fn docs_shell_direct_mount_provides_ambient_highlighter_cache() {
    let calls = Arc::new(AtomicUsize::new(0));
    let hl: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&calls)));

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: Shell\n---\n\n<CodeGroup>\n```rust title=\"One\"\nlet a = 1;\n```\n```rust title=\"Two\"\nlet b = 2;\n```\n</CodeGroup>\n",
    );
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let config = DocsSiteConfig::new("Shell")
        .with_docs_prefix("/docs")
        .with_shared_code_highlighter(hl);
    let initial = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs"),
        DocsViewport::desktop_default(),
    );

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (docs_state, _sig) = DocsState::mount_from(initial);
        provide_context(docs_state);
        DocsShell::new()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let find_trigger = |surface: &ReactiveSurface, label: &str| {
        let id = surface
            .store()
            .live_nodes()
            .find(|&id| {
                surface
                    .store()
                    .try_row::<TextContent>(id)
                    .is_some_and(|t| t.text() == label)
            })
            .expect("tab text");
        surface.store().parent(id).unwrap_or(id)
    };
    let press = |surface: &mut ReactiveSurface, id| {
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
        surface.dispatch_events(batch.as_validated());
    };

    let two = find_trigger(&surface, "Two");
    let one = find_trigger(&surface, "One");
    press(&mut surface, two);
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    let after_both = calls.load(Ordering::Relaxed);
    assert!(after_both >= 2);

    press(&mut surface, one);
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    press(&mut surface, two);
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert_eq!(
        calls.load(Ordering::Relaxed),
        after_both,
        "DocsShell direct mount must cache highlight results via AmbientCodeHighlighter"
    );
}

#[test]
fn ambient_highlighter_cache_hits_and_evicts_at_cap() {
    let calls = Arc::new(AtomicUsize::new(0));
    let hl: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&calls)));
    let ambient = crate::render::code_block::AmbientCodeHighlighter::new(Some(hl), false, false);

    // Repeated calls with same input hit cache without invoking highlighter again.
    let _ = ambient.highlight_cached(Some("rust"), "let cached = 1;", &[1]);
    let _ = ambient.highlight_cached(Some("rust"), "let cached = 1;", &[1]);
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    // Filling beyond 256 distinct entries evicts cleanly and stays bounded <= 256.
    for i in 0..300usize {
        let code = format!("let item_{i} = {i};");
        let _ = ambient.highlight_cached(Some("rust"), &code, &[]);
    }
    assert!(ambient.cache_len() <= 256);
}

#[test]
fn docs_shell_does_not_reuse_mutable_ambient_highlighter_even_when_prehighlighted_matches() {
    let h1_calls = Arc::new(AtomicUsize::new(0));
    let h2_calls = Arc::new(AtomicUsize::new(0));
    let h1: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&h1_calls)));
    let h2: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&h2_calls)));

    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: MutableIso\n---\n\n<CodeGroup>\n```rust title=\"One\"\nlet one = 1;\n```\n```rust title=\"Two\"\nlet two = 2;\n```\n</CodeGroup>\n",
    );
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let config = DocsSiteConfig::new("MutableIso")
        .with_docs_prefix("/docs")
        .with_shared_code_highlighter(Arc::clone(&h1));
    let initial = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs"),
        DocsViewport::desktop_default(),
    );

    let outer_ambient_slot: std::rc::Rc<
        std::cell::RefCell<Option<crate::render::code_block::AmbientCodeHighlighter>>,
    > = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_for_mount = std::rc::Rc::clone(&outer_ambient_slot);
    let h1_for_outer = Arc::clone(&h1);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        // Same Arc + same `prehighlighted_at_parse = false`, differing ONLY in `mutable = true`.
        let outer = crate::render::code_block::provide_mutable_ambient_code_highlighter(
            Some(Arc::clone(&h1_for_outer)),
            false,
        );
        *slot_for_mount.borrow_mut() = Some(outer);
        let (docs_state, _sig) = DocsState::mount_from(initial);
        provide_context(docs_state);
        DocsShell::new()
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    assert_eq!(h1_calls.load(Ordering::Relaxed), 1);
    assert_eq!(h2_calls.load(Ordering::Relaxed), 0);

    // Mutate the outer ambient in place to H2 while DocsShell stays mounted.
    outer_ambient_slot
        .borrow()
        .as_ref()
        .expect("outer ambient")
        .sync_highlighter(Some(Arc::clone(&h2)));

    let two = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == "Two")
        })
        .map(|id| surface.store().parent(id).unwrap_or(id))
        .expect("Two tab trigger");
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, two, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    assert_eq!(
        h1_calls.load(Ordering::Relaxed),
        2,
        "DocsShell must keep using its own immutable H1 ambient after outer mutable ambient swaps"
    );
    assert_eq!(
        h2_calls.load(Ordering::Relaxed),
        0,
        "mutating outer mutable ambient to H2 must not affect nested DocsShell"
    );
}

#[test]
fn markdown_view_none_highlighter_isolated_from_outer_mutable_ambient_swap() {
    let h2_calls = Arc::new(AtomicUsize::new(0));
    let h2: Arc<dyn CodeHighlighter> = Arc::new(TestCounterHighlighter(Arc::clone(&h2_calls)));

    let outer_ambient_slot: std::rc::Rc<
        std::cell::RefCell<Option<crate::render::code_block::AmbientCodeHighlighter>>,
    > = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_for_mount = std::rc::Rc::clone(&outer_ambient_slot);
    let source_sig = nativeview_reactive::SharedSignal::new("Initial\n".to_owned());
    let source_for_view = source_sig.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let outer = crate::render::code_block::provide_mutable_ambient_code_highlighter(None, true);
        *slot_for_mount.borrow_mut() = Some(outer);
        let theme = nativeview_ui::ThemeConfig::new(nativeview_ui::Skin::Precision)
            .resolve(nativeview_ui::Appearance::DARK);
        let src_sub = source_for_view.subscribe();
        let callbacks = crate::MarkdownCallbacks::new().with_custom_block(|block| {
            if matches!(
                block,
                nativeview_mdx::Block::Paragraph { content, .. }
                    if matches!(content.as_slice(), [nativeview_mdx::Inline::Text(t)] if t == "PROBE_CODE")
            ) {
                Some(nativeview_view::AnyView::new(
                    crate::render::code_block::CodeBlockView::new(
                        nativeview_mdx::CodeBlock {
                            lang: Some("rust".to_owned()),
                            title: None,
                            code: "let isolated_md = 1;".to_owned(),
                            highlight_lines: Vec::new(),
                            show_line_numbers: false,
                            live: false,
                            meta: String::new(),
                            highlighted: nativeview_mdx::HighlightedCode::new(),
                            line: 1,
                        },
                        "md-none-iso-cb".to_owned(),
                    ),
                ))
            } else {
                None
            }
        });
        nativeview_ui::ThemeProvider::new().theme(theme).children(
            crate::MarkdownView::new(move || src_sub.get())
                .callbacks(Some(callbacks))
                .scope_prefix("md-none-iso".to_owned()),
        )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    assert_eq!(h2_calls.load(Ordering::Relaxed), 0);

    // Mutate the outer mutable ambient from None -> Some(H2) while MarkdownView stays mounted.
    outer_ambient_slot
        .borrow()
        .as_ref()
        .expect("outer ambient")
        .sync_highlighter(Some(Arc::clone(&h2)));

    // Re-render a descendant CodeBlockView inside the still-mounted MarkdownView.
    source_sig.set("PROBE_CODE\n".to_owned());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    assert_eq!(
        h2_calls.load(Ordering::Relaxed),
        0,
        "mutating outer mutable ambient to H2 must not leak into mounted MarkdownView with active_highlighter=None"
    );
}

#[test]
fn docs_workbench_renders_companion_handoff_download_link_and_qr() {
    use nativeview_linking::Link as LinkTable;
    use nativeview_style::PlatformKind;
    use nativeview_tables::TestIdExt;

    assert!(super::workbench::should_emit_companion_deep_link(false, true, PlatformKind::Macos));
    assert!(super::workbench::should_emit_companion_deep_link(true, true, PlatformKind::Web));
    assert!(!super::workbench::should_emit_companion_deep_link(false, false, PlatformKind::Macos));
    assert!(!super::workbench::should_emit_companion_deep_link(true, false, PlatformKind::Web));
    assert!(!super::workbench::should_emit_companion_deep_link(true, false, PlatformKind::Macos));
    assert!(!super::workbench::should_emit_companion_deep_link(true, true, PlatformKind::Ios));

    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Overview\n---\n\nHello.\n");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let state_handle = crate::DocsStateHandle::new();
    let config = DocsSiteConfig::new("NV")
        .with_docs_prefix("/docs")
        .with_site_url("https://nativeview.org")
        .with_companion_download_url("/download")
        .with_state_handle(state_handle.clone());
    let initial = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs"),
        DocsViewport::desktop_default(),
    );

    let mut surface = crate::create_docs_surface_with_state(SurfaceId::ROOT, initial);
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let toggle = surface
        .store()
        .find_by_test_id("docs-workbench-toggle")
        .expect("workbench toggle");
    let mut press = EventBatchBuf::with_capacity(1, 0);
    press.push_press(SurfaceId::ROOT, toggle, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(press.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    let open_id = surface
        .store()
        .find_by_test_id("docs-workbench-open-companion")
        .expect("open in native view row");
    let open_href = surface
        .store()
        .try_row::<LinkTable>(open_id)
        .expect("link row on open-companion")
        .href();
    assert_eq!(open_href, "nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs");

    let dl_id = surface
        .store()
        .find_by_test_id("docs-workbench-download-companion")
        .expect("download companion row");
    let dl_href = surface
        .store()
        .try_row::<LinkTable>(dl_id)
        .expect("link row on download-companion")
        .href();
    assert_eq!(dl_href, "/download");

    let qr_toggle = surface
        .store()
        .find_by_test_id("docs-workbench-handoff-toggle")
        .expect("inline QR trigger must mount alongside Companion actions in DocsWorkbench");

    // Expanding the inline QR disclosure shows `docs-handoff` without closing the workbench or
    // hiding the Companion action rows above it.
    let mut qr_press = EventBatchBuf::with_capacity(1, 0);
    qr_press.push_press(SurfaceId::ROOT, qr_toggle, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(qr_press.as_validated());
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert!(surface.store().find_by_test_id("docs-workbench-handoff-panel").is_some());
    assert!(surface.store().find_by_test_id("docs-handoff").is_some());
    assert!(surface.store().find_by_test_id("docs-workbench-open-companion").is_some());
    assert!(surface.store().find_by_test_id("docs-workbench-download-companion").is_some());

    // Pressing the internal `/download` row closes the popover and navigates DocsState to `/download`.
    let mut nav_press = EventBatchBuf::with_capacity(1, 0);
    nav_press.push_press(SurfaceId::ROOT, dl_id, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(nav_press.as_validated());
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");

    assert_eq!(
        state_handle.read_with(|s| s.active_route.as_str().to_owned()).as_deref(),
        Some("/download")
    );
    assert!(
        surface.store().find_by_test_id("docs-workbench-panel").is_none(),
        "workbench popover should close after navigating to /download"
    );
}

#[test]
fn docs_workbench_treats_protocol_relative_companion_download_url_as_external() {
    use nativeview_tables::TestIdExt;

    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Overview\n---\n\nHello.\n");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let state_handle = crate::DocsStateHandle::new();
    let config = DocsSiteConfig::new("NV")
        .with_docs_prefix("/docs")
        .with_site_url("https://nativeview.org")
        .with_companion_download_url("//cdn.example.com/companion")
        .with_state_handle(state_handle.clone());
    let initial = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs"),
        DocsViewport::desktop_default(),
    );

    let mut surface = crate::create_docs_surface_with_state(SurfaceId::ROOT, initial);
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let toggle = surface.store().find_by_test_id("docs-workbench-toggle").expect("toggle");
    let mut open_press = EventBatchBuf::with_capacity(1, 0);
    open_press.push_press(SurfaceId::ROOT, toggle, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(open_press.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    let dl_id = surface
        .store()
        .find_by_test_id("docs-workbench-download-companion")
        .expect("download row");
    let mut dl_press = EventBatchBuf::with_capacity(1, 0);
    dl_press.push_press(SurfaceId::ROOT, dl_id, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(dl_press.as_validated());
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");

    // Must not SPA-navigate to `//cdn.example.com/companion` as an internal route.
    assert_eq!(
        state_handle.read_with(|s| s.active_route.as_str().to_owned()).as_deref(),
        Some("/docs")
    );
}
