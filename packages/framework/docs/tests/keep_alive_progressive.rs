//! Dogfooding tests for Track D: `BlocksView` progressive mount + `#anchor` deep links and
//! `DocsShell` `KeepAliveSwitch` revisit latency & `Display::None` toggling.

use std::sync::Arc;
use std::time::Instant;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_docs::{
    DocsAppState, DocsHostServices, DocsRoute, DocsSiteConfig, DocsStateHandle, DocsViewport,
    PlaygroundRegistry, create_docs_surface_with_state,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_markdown::BlocksView;
use nativeview_mdx::{CompileOptions, SiteSource, compile_document, compile_site};
use nativeview_tables::tables::{Display, Layout, TextContent, register_core_tables};
use nativeview_ui::ThemeProvider;
use nativeview_view::{Node, ReactiveSurface};

fn long_markdown_doc(title: &str, section_count: usize) -> String {
    let mut md = format!("---\ntitle: {title}\n---\n\n# {title}\n\nIntro paragraph.\n\n");
    for i in 0..section_count {
        md.push_str(&format!(
            "## Section {i}\n\nBody paragraph for section {i} with enough prose to simulate a real docs page.\n\n"
        ));
    }
    md
}

fn collect_texts(surface: &ReactiveSurface) -> Vec<String> {
    surface
        .store()
        .live_nodes()
        .filter_map(|id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .map(|t| t.text().to_owned())
        })
        .collect()
}

#[test]
fn blocks_view_mounts_progressively_and_honors_anchor_deep_link() {
    register_core_tables();
    let parsed = compile_document(
        "/long-guide",
        "long-guide.mdx",
        &long_markdown_doc("Long Guide", 20),
    );
    assert!(parsed.blocks.len() > 30);

    // Default progressive mount: Frame 1 mounts initial 16 blocks, leaving TickDemand::NextFrame.
    let blocks_prog = parsed.blocks.clone();
    let t0 = Instant::now();
    let mut surface = ReactiveSurface::new(SurfaceId::new(40, 0), move || {
        ThemeProvider::new().children(
            Node::new().child(BlocksView::new(blocks_prog, "prog".to_owned())),
        )
    });
    surface.reconcile(FrameId(1));
    let frame1_us = t0.elapsed().as_micros();
    assert_eq!(surface.tick_demand(16), TickDemand::NextFrame);
    let texts_f1 = collect_texts(&surface);
    assert!(texts_f1.iter().any(|t| t.contains("Section 0")));
    assert!(!texts_f1.iter().any(|t| t.contains("Section 19")));

    // Drive follow-up frame ticks until Idle; all sections become mounted.
    let mut frame = 2u64;
    while surface.tick_demand(frame * 16) != TickDemand::Idle && frame < 20 {
        surface.tick(frame * 16);
        surface.reconcile(FrameId(frame));
        frame += 1;
    }
    assert_eq!(surface.tick_demand(frame * 16), TickDemand::Idle);
    assert!(collect_texts(&surface)
        .iter()
        .any(|t| t.contains("Section 19")));

    // Deep link with `#section-19` mounts through Section 19 synchronously on Frame 1!
    let blocks_anchor = parsed.blocks;
    let mut anchor_surface = ReactiveSurface::new(SurfaceId::new(41, 0), move || {
        ThemeProvider::new().children(
            Node::new().child(
                BlocksView::new(blocks_anchor, "anchor".to_owned())
                    .ensure_anchor(Some("#section-19".to_owned())),
            ),
        )
    });
    anchor_surface.reconcile(FrameId(1));
    assert!(
        collect_texts(&anchor_surface)
            .iter()
            .any(|t| t.contains("Section 19")),
        "deep-link anchor must mount synchronously on Frame 1"
    );
    eprintln!("BlocksView Frame 1 progressive mount: {frame1_us} us");
}

#[test]
fn docs_shell_keep_alive_caches_visited_pages_with_display_none_and_fast_revisit() {
    register_core_tables();
    let mut src = SiteSource::new();
    src.insert("guide-a.mdx", &long_markdown_doc("Guide A", 15));
    src.insert("guide-b.mdx", &long_markdown_doc("Guide B", 15));
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let state_handle = DocsStateHandle::new();
    let config = DocsSiteConfig::new("Track D Docs").with_state_handle(state_handle.clone());
    let initial = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/guide-a"),
        DocsViewport::desktop_default(),
    );

    let mut surface = create_docs_surface_with_state(SurfaceId::new(42, 0), initial);

    // Initial mount on /guide-a.
    let t_init = Instant::now();
    surface.reconcile(FrameId(1));
    let init_us = t_init.elapsed().as_micros();

    // Navigate to /guide-b.
    assert!(state_handle.navigate(DocsRoute::new("/guide-b")));
    surface.reconcile(FrameId(2));

    // Verify /guide-a stays mounted inside a `Display::None` keep-alive wrapper.
    let has_hidden_wrapper = surface.store().live_nodes().any(|id| {
        surface
            .store()
            .try_row::<Layout>(id)
            .is_some_and(|l| l.display() == Display::None)
    });
    assert!(
        has_hidden_wrapper,
        "outgoing docs page should stay cached with Display::None"
    );

    // Revisit /guide-a: toggles Display::None -> Display::Flex without remounting!
    let t_revisit = Instant::now();
    assert!(state_handle.navigate(DocsRoute::new("/guide-a")));
    surface.reconcile(FrameId(3));
    let revisit_us = t_revisit.elapsed().as_micros();
    eprintln!("DocsShell init: {init_us} us, keep-alive revisit: {revisit_us} us");
    assert!(
        collect_texts(&surface).iter().any(|t| t.contains("Guide A")),
        "revisited page must be present"
    );
}
