//! Unit, zero-alloc, headless UI, mobile-collapse, RTL, theme, and Web SSR tests for `DocumentReader`.

use std::sync::{Arc, Mutex};

use nativeview_backend_web::WebBackend;
use nativeview_interop::traits::SizeClass;
use nativeview_linking::Link as LinkTable;
use nativeview_tables::tables::{Accessibility, AriaCurrent, AriaRole, Typography};
use nativeview_test_support::count_allocs;
use nativeview_ui::{
    use_document_reader, BadgeVariant, DocumentReader, DocumentReaderAction, DocumentReaderState,
    FontStack, OutlineItem, ReaderBadge, ReaderBlock, ReaderBlockRenderContext, Theme,
    ThemeProvider,
};
use nativeview_view::{component, view, AnyView, Text, View};

use crate::common::{subtree_text, TextScope, UiHarness};

fn sample_blocks() -> Vec<ReaderBlock> {
    vec![
        ReaderBlock::new("sec-intro")
            .with_margin_label("1")
            .with_heading("Introduction")
            .with_level(2)
            .with_body("Overview of the specification and core design invariants.")
            .with_badge(
                ReaderBadge::new("Stable")
                    .with_variant(BadgeVariant::Success)
                    .with_href("/changelog#stable"),
            ),
        ReaderBlock::new("sec-arch")
            .with_margin_label("2")
            .with_heading("Architecture")
            .with_level(2)
            .with_body("Layered module boundaries and deterministic state transitions.")
            .with_anchor_href("/rfc/042#sec-arch")
            .with_highlighted(true),
        ReaderBlock::new("sec-notes")
            .with_margin_label("2.1")
            .with_heading("Implementation Notes")
            .with_level(3)
            .with_body("Additional notes covering edge cases and memory budgets."),
    ]
}

#[test]
fn document_reader_state_navigation_highlights_and_zero_alloc_lookups() {
    let mut state = DocumentReaderState::from_blocks(sample_blocks());
    assert_eq!(state.outline().len(), 3);
    assert_eq!(state.active_id(), Some("sec-intro"));
    assert!(state.show_margin_rail());
    assert!(!state.outline_expanded());

    // Zero-alloc pure lookups
    let ((), allocs) = count_allocs(|| {
        assert_eq!(state.block_index("sec-arch"), Some(1));
        assert_eq!(state.outline_index("sec-notes"), Some(2));
        assert!(state.block_by_id("sec-intro").is_some());
        assert!(state.block_by_id("missing").is_none());
        assert!(state.active_block().is_some());
        assert!(state.is_active("sec-intro"));
        assert!(!state.is_active("sec-arch"));
    });
    assert_eq!(allocs, 0, "document_reader_pure_lookups must perform 0 allocs");

    // Section jumping clamps cleanly at boundaries
    assert_eq!(state.prev_section(), None);
    assert_eq!(state.next_section(), Some("sec-arch"));
    assert_eq!(state.next_section(), Some("sec-notes"));
    assert_eq!(state.next_section(), None);
    assert_eq!(state.first_section(), Some("sec-intro"));
    assert_eq!(state.last_section(), Some("sec-notes"));

    // Invalid IDs are rejected
    assert!(!state.set_active("non-existent"));
    assert!(state.set_active("sec-arch"));
    assert_eq!(state.active_id(), Some("sec-arch"));

    // Margin rail & outline toggles
    assert!(state.apply(DocumentReaderAction::ToggleMarginRail));
    assert!(!state.show_margin_rail());
    assert!(state.apply(DocumentReaderAction::ToggleOutline));
    assert!(state.outline_expanded());

    // Highlight manipulation
    assert!(state.set_highlighted("sec-intro", true));
    assert!(state.block_by_id("sec-intro").unwrap().highlighted);
    state.clear_highlights();
    assert!(!state.block_by_id("sec-arch").unwrap().highlighted);

    // Empty state
    let mut empty = DocumentReaderState::from_blocks(Vec::new());
    assert_eq!(empty.active_id(), None);
    assert_eq!(empty.next_section(), None);
    assert_eq!(empty.prev_section(), None);
}

#[test]
fn document_reader_desktop_mobile_custom_render_links_and_ssr() {
    let picks = Arc::new(Mutex::new(Vec::<String>::new()));
    let picks_cb = Arc::clone(&picks);

    #[component]
    fn ReaderApp(dark: bool, custom: bool, picks_cb: Arc<Mutex<Vec<String>>>) -> impl View {
        let blocks = sample_blocks();
        let outline = OutlineItem::from_blocks(&blocks);
        let handle = use_document_reader(blocks, outline);
        let theme = if dark { Theme::DARK } else { Theme::LIGHT };
        if custom {
            AnyView::new(view! {
                ThemeProvider(theme: theme) {
                    DocumentReader(
                        test_id: "reader-root",
                        handle: handle,
                        document_title: "RFC 042: Architecture Guide",
                        render_block: move |ctx: ReaderBlockRenderContext| {
                            AnyView::new(
                                Text(format!("CUSTOM: {}", ctx.block.body))
                                    .test_id(format!("custom-body-{}", ctx.block.id)),
                            )
                        },
                        on_select_block: move |id: String| picks_cb.lock().unwrap().push(id),
                    )
                }
            })
        } else {
            AnyView::new(view! {
                ThemeProvider(theme: theme) {
                    DocumentReader(
                        test_id: "reader-root",
                        handle: handle,
                        document_title: "RFC 042: Architecture Guide",
                        on_select_block: move |id: String| picks_cb.lock().unwrap().push(id),
                    )
                }
            })
        }
    }

    let mut h = UiHarness::new(move || {
        ReaderApp::builder()
            .dark(false)
            .custom(false)
            .picks_cb(picks_cb)
            .build()
    });

    // UiHarness defaults TraitStore SizeClass to Compact; initialize desktop size class first.
    let traits = h.traits.clone();
    let _ = h
        .surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    // Desktop mounts sticky outline <nav> and <article> with serif prose.
    let outline_nav = h.find("document-reader-outline");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(outline_nav)
            .and_then(|a| a.role()),
        Some(AriaRole::Navigation)
    );
    let article = h.find("document-reader-article");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(article)
            .and_then(|a| a.role()),
        Some(AriaRole::Article)
    );

    // First outline entry has aria-current="location" and shareable anchor href.
    let item0 = h.find("document-reader-outline-item-sec-intro");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(item0)
            .and_then(|a| a.current()),
        Some(AriaCurrent::Location)
    );
    let margin_arch = h.find("document-reader-margin-sec-arch");
    assert_eq!(
        h.surface
            .store()
            .try_row::<LinkTable>(margin_arch)
            .expect("margin anchor link")
            .href(),
        "/rfc/042#sec-arch"
    );

    // Serif prose typography applied to body.
    let block_intro = h.find("document-reader-block-sec-intro");
    let prose_node = h
        .surface
        .store()
        .live_nodes()
        .find(|&n| {
            h.surface
                .store()
                .try_row::<Typography>(n)
                .is_some_and(|t| h.surface.store().text_res(t.font_family()) == FontStack::Serif.css())
        })
        .expect("serif prose typography");
    assert!(prose_node != block_intro);

    // Next section button advances active section sec-intro -> sec-arch.
    h.press("document-reader-next-section");
    assert_eq!(*picks.lock().unwrap(), vec!["sec-arch".to_owned()]);
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(h.find("document-reader-outline-item-sec-arch"))
            .and_then(|a| a.current()),
        Some(AriaCurrent::Location)
    );

    // Margin toggle hides margin-number gutter.
    h.press("document-reader-toggle-margin");
    assert!(h.maybe_find("document-reader-margin-sec-intro").is_none());
    h.press("document-reader-toggle-margin");
    assert!(h.maybe_find("document-reader-margin-sec-intro").is_some());

    // Web SSR HTML contains <nav>, <article>, anchorable id="sec-arch", and readable prose.
    let ssr = WebBackend::new().render_html(h.surface.store());
    assert!(ssr.contains("<nav"), "missing <nav> in SSR: {ssr}");
    assert!(ssr.contains("<article"), "missing <article> in SSR: {ssr}");
    assert!(ssr.contains("id=\"sec-arch\""), "missing anchor id in SSR: {ssr}");
    assert!(
        ssr.contains("Layered module boundaries"),
        "missing readable prose in SSR: {ssr}"
    );

    // Mobile (SizeClass::Compact) swaps desktop sticky outline for collapsible header.
    let traits = h.traits.clone();
    let _ = h.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Compact));
    h.render();
    assert!(h.maybe_find("document-reader-outline").is_none());
    assert!(h.maybe_find("document-reader-mobile-outline-trigger").is_some());
    assert!(h.maybe_find("document-reader-outline-item-sec-intro").is_none());
    h.press("document-reader-mobile-outline-trigger");
    assert!(h.maybe_find("document-reader-outline-item-sec-intro").is_some());

    // Custom block renderer works cleanly in Dark theme.
    let custom_h = UiHarness::new(|| {
        ReaderApp::builder()
            .dark(true)
            .custom(true)
            .picks_cb(Arc::new(Mutex::new(Vec::new())))
            .build()
    });
    assert_eq!(
        subtree_text(
            custom_h.surface.store(),
            custom_h.find("custom-body-sec-intro"),
            TextScope::All
        ),
        "CUSTOM: Overview of the specification and core design invariants."
    );
}
