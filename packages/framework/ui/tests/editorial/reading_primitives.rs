//! Integration and Web SSR tests for persistent layout region modifiers (`persist_region`,
//! `persist_region_with_active_class`, `hard_nav`), `BleedTable`, `FootnoteRef`, and
//! `FootnoteList`.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::{SsrDocumentOptions, SsrHydrationMode, WebBackend};
use nativeview_ui::{
    BleedTable, BleedTableOptions, FootnoteEntry, FootnoteList, FootnoteRef, Table, TableBody,
    TableCell, TableHead, TableHeaderCell, TableRow, Theme, ThemeProvider, bleed_table_modifier,
    footnote_item_modifier, footnote_ref_modifier, hard_nav, persist_region,
    persist_region_with_active_class,
};
use nativeview_view::{Node, ReactiveSurface, Text, View, view};

fn ssr_backend() -> WebBackend {
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_accessibility_web::register_accessibility_web_tables(web.table_registry_mut());
    web
}

fn render_doc<V: View + 'static>(
    mode: SsrHydrationMode,
    build: impl FnOnce() -> V + 'static,
) -> String {
    nativeview_web_html::register_web_html_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, build);
    let mut backend = ssr_backend();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let opts = SsrDocumentOptions {
        title: "Reading Primitives".to_owned(),
        ..Default::default()
    }
    .with_hydration_mode(mode);
    backend.render_ssr_document(surface.store(), &opts)
}

#[test]
fn persist_region_and_hard_nav_modifiers_emit_safe_data_attrs_and_compose() {
    let html = render_doc(SsrHydrationMode::Static, || {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {Node::new().with(persist_region("nav-rail")).child(Text("Sidebar"))}
                {Node::new()
                    .with(persist_region_with_active_class("docs-nav", "is-active font-bold"))
                    .with(hard_nav())
                    .child(Text("Combined"))}
                {Node::new().with(persist_region("   ")).child(Text("Blank key ignored"))}
            }
        }
    });

    assert!(html.contains(r#"data-nv-persist="nav-rail""#), "{html}");
    assert!(html.contains(r#"data-nv-persist="docs-nav""#), "{html}");
    assert!(
        html.contains(r#"data-nv-active-class="is-active font-bold""#),
        "{html}"
    );
    assert!(html.contains(r#"data-nv-hard-nav="true""#), "{html}");
    assert!(html.contains("data-nv-soft-nav"), "{html}");
    assert!(html.contains("data-nv-reader-enhance"), "{html}");
}

#[test]
fn bleed_table_and_modifier_emit_scroll_sticky_and_expand_hooks() {
    let opts = BleedTableOptions::new()
        .with_sticky_first_column(true)
        .with_caption("Raw Wrapper")
        .with_close_label(" Fermer ");

    let html = render_doc(SsrHydrationMode::Full, move || {
        view! {
            ThemeProvider(theme: Theme::DARK) {
                {Node::new().with(bleed_table_modifier(&opts)).child(Text("Raw"))}
                BleedTable(
                    test_id: "metrics-bleed",
                    caption: "Quarterly Metrics",
                    sticky_first_column: true,
                    expandable: true,
                    expand_label: "Fullscreen",
                    close_label: "Schließen",
                ) {
                    Table(caption: "Quarterly Metrics") {
                        TableHead {
                            TableRow {
                                TableHeaderCell { "Region" }
                                TableHeaderCell { "Q1" }
                                TableHeaderCell { "Q2" }
                            }
                        }
                        TableBody {
                            TableRow {
                                TableCell { "North" }
                                TableCell { "1240" }
                                TableCell { "1390" }
                            }
                        }
                    }
                }
            }
        }
    });

    assert!(html.contains(r#"data-nv-bleed-table="""#), "{html}");
    assert!(html.contains(r#"data-nv-sticky-first-col="true""#), "{html}");
    assert!(html.contains(r#"data-nv-bleed-title="Quarterly Metrics""#), "{html}");
    assert!(html.contains(r#"data-nv-bleed-title="Raw Wrapper""#), "{html}");
    assert!(html.contains(r#"data-nv-bleed-close-label="Schließen""#), "{html}");
    assert!(html.contains(r#"data-nv-bleed-close-label="Fermer""#), "{html}");
    assert!(html.contains(r#"data-nv-bleed-scroll="""#), "{html}");
    assert!(html.contains(r#"data-nv-bleed-toolbar="""#), "{html}");
    assert!(html.contains(r#"data-nv-bleed-expand="""#), "{html}");
    assert!(html.contains("Fullscreen"), "{html}");
    // Full mode auto-emits reader enhancements on demand when a BleedTable is present.
    assert!(html.contains("<style data-nv-reader>"), "{html}");
    assert!(html.contains("<script data-nv-reader-enhance>"), "{html}");
    assert!(!html.contains("data-nv-soft-nav"), "{html}");
}

#[test]
fn footnote_ref_list_and_modifiers_emit_anchors_backlinks_and_reader_assets() {
    let entries = vec![
        FootnoteEntry::new("1", "1", "Primary specification note."),
        FootnoteEntry::new("2", "2", "Secondary benchmark methodology."),
    ];

    nativeview_web_html::register_web_html_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let raw_ref = Node::new()
            .with(footnote_ref_modifier("2"))
            .child(Text("[2]"));
        let raw_item = Node::new()
            .with(footnote_item_modifier("raw-note"))
            .child(Text("Raw footnote item"));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {raw_ref}
                {raw_item}
                FootnoteRef(
                    id: "1",
                    marker: "1",
                    jump_label: "Jump to reference",
                    test_id: "fn-ref-1",
                )
                FootnoteList(
                    entries: entries,
                    heading: "Notes",
                    jump_label: "Jump to note",
                    test_id: "fn-list",
                )
            }
        }
    });
    let mut backend = ssr_backend();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let link_hrefs: Vec<String> = surface
        .store()
        .live_nodes()
        .filter_map(|id| surface.store().try_row::<nativeview_linking::Link>(id))
        .map(|row| row.href().to_owned())
        .collect();
    assert!(link_hrefs.iter().any(|h| h == "#fn-1"), "{link_hrefs:?}");
    assert!(link_hrefs.iter().any(|h| h == "#fnref-1"), "{link_hrefs:?}");
    assert!(link_hrefs.iter().any(|h| h == "#fnref-2"), "{link_hrefs:?}");

    let opts = SsrDocumentOptions {
        title: "Reading Primitives".to_owned(),
        ..Default::default()
    }
    .with_hydration_mode(SsrHydrationMode::Full);
    let html = backend.render_ssr_document(surface.store(), &opts);

    assert!(html.contains(r#"id="fnref-1""#), "{html}");
    assert!(html.contains(r#"data-nv-fn-ref="1""#), "{html}");
    assert!(html.contains(r#"data-nv-fn-jump-label="Jump to reference""#), "{html}");
    assert!(html.contains(r#"data-nv-fn-ref="2""#), "{html}");
    assert!(html.contains(r#"data-nv-fn-item="raw-note""#), "{html}");
    assert!(html.contains(r#"data-nv-fn-list="""#), "{html}");
    assert!(html.contains(r#"id="fn-1""#), "{html}");
    assert!(html.contains(r#"data-nv-fn-item="1""#), "{html}");
    assert!(html.contains(r#"id="fn-2""#), "{html}");
    assert!(html.contains(r#"data-nv-fn-item="2""#), "{html}");
    assert!(html.contains(r#"data-nv-fn-backref="""#), "{html}");
    assert!(html.contains("Primary specification note."), "{html}");
    assert!(html.contains("<style data-nv-reader>"), "{html}");
    assert!(html.contains("<script data-nv-reader-enhance>"), "{html}");
}
