//! Verification tests for `nve_ui::Table` across Web SSR/DOM, Headless/Taffy layout,
//! Dynamic Type scaling, and AccessKit table semantics.

use nve_abi::{FrameId, SurfaceId};
use nve_backend_headless::HeadlessBackend;
use nve_backend_web::{WebBackend, NVE_BASE_RESET_CSS};
use nve_dioxus::dioxus_elements::backend::{StoreBackend, Viewport};
use nve_dioxus::prelude::*;
use nve_store::{Length, NodeId};
use nve_tables::tables::{Layout, TableSemantics, TableSortDirection};
use nve_tables::TestIdExt;
use nve_ui::{
    Table, TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell,
    TableHeaderScope, TableRow, Theme, ThemeProvider,
};
use nve_web_html_web::register_web_html_systems;

fn render_surface(app: fn() -> Element) -> (DioxusSurface, HeadlessBackend, WebBackend) {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, app);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 960.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut headless)
        .expect("headless commit");

    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    web.commit(surface.store(), surface.last_changes())
        .expect("web commit");
    (surface, headless, web)
}

#[test]
fn table_emits_semantic_html5_aria_and_aligns_columns_without_width_zero() {
    fn app() -> Element {
        let mut sort_clicks = use_signal(|| 0usize);
        let mut row_clicks = use_signal(|| 0usize);
        let dir = if sort_clicks() % 2 == 0 {
            TableSortDirection::Ascending
        } else {
            TableSortDirection::Descending
        };
        rsx! {
            ThemeProvider {
                Table {
                    wrapper_test_id: Some("tbl-wrap".to_owned()),
                    test_id: Some("tbl-root".to_owned()),
                    caption: Some("Quarterly Metrics".to_owned()),
                    striped: true,
                    sticky_header: true,
                    row_count: Some(4),
                    col_count: Some(3),
                    TableHead {
                        TableRow {
                            row_index: Some(1),
                            TableHeaderCell {
                                test_id: Some("th-name".to_owned()),
                                scope: TableHeaderScope::Col,
                                col_index: Some(1),
                                sort: Some(dir),
                                abbr: Some("Metric".to_owned()),
                                on_sort: move |_| sort_clicks += 1,
                                text { "Metric Name" }
                            }
                            TableHeaderCell {
                                test_id: Some("th-q1".to_owned()),
                                scope: TableHeaderScope::Col,
                                align: TableAlign::Right,
                                col_index: Some(2),
                                text { "Q1" }
                            }
                            TableHeaderCell {
                                test_id: Some("th-q2".to_owned()),
                                scope: TableHeaderScope::Col,
                                align: TableAlign::Right,
                                col_index: Some(3),
                                text { "Q2" }
                            }
                        }
                    }
                    TableBody {
                        TableRow {
                            test_id: Some("row-1".to_owned()),
                            row_index: Some(2),
                            selected: true,
                            on_press: move |_| row_clicks += 1,
                            TableHeaderCell {
                                test_id: Some("rh-rev".to_owned()),
                                scope: TableHeaderScope::Row,
                                col_index: Some(1),
                                text { "Revenue" }
                            }
                            TableCell {
                                test_id: Some("td-rev-q1".to_owned()),
                                col_index: Some(2),
                                numeric: true,
                                headers: Some("th-q1".to_owned()),
                                text { "$120.50" }
                            }
                            TableCell {
                                test_id: Some("td-rev-q2".to_owned()),
                                col_index: Some(3),
                                numeric: true,
                                text { "$142.00" }
                            }
                        }
                        TableRow {
                            row_index: Some(3),
                            TableCell {
                                test_id: Some("td-span".to_owned()),
                                col_index: Some(1),
                                col_span: Some(2),
                                text { "Combined Note" }
                            }
                            TableCell {
                                col_index: Some(3),
                                numeric: true,
                                text { "42" }
                            }
                        }
                    }
                    TableFoot {
                        TableRow {
                            row_index: Some(4),
                            TableCell {
                                col_index: Some(1),
                                text { "Total" }
                            }
                            TableCell {
                                col_index: Some(2),
                                numeric: true,
                                text { "$120.50" }
                            }
                            TableCell {
                                col_index: Some(3),
                                numeric: true,
                                text { "$184.00" }
                            }
                        }
                    }
                }
                text { test_id: "counts", "{sort_clicks()},{row_clicks()}" }
            }
        }
    }

    let (surface, headless, web) = render_surface(app);
    let ssr = web.render_ssr(surface.store());

    // 1. Semantic HTML5 tags + base reset rules present.
    for tag in ["<table ", "<caption ", "<thead ", "<tbody ", "<tfoot ", "<tr ", "<th ", "<td "] {
        assert!(ssr.html.contains(tag), "missing {tag} in SSR HTML:\n{}", ssr.html);
    }
    assert!(NVE_BASE_RESET_CSS.contains(":where(tfoot.nve){display:table-footer-group}"));
    assert!(NVE_BASE_RESET_CSS.contains(":where(caption.nve){display:table-caption;"));
    assert!(NVE_BASE_RESET_CSS.contains(":where(colgroup.nve){display:table-column-group}"));
    assert!(NVE_BASE_RESET_CSS.contains(":where(col.nve){display:table-column}"));

    // 2. Zero width:0px override in Web SSR CSS!
    assert!(
        !ssr.style_css.contains("width:0px;"),
        "Web table CSS must never emit width:0px:\n{}",
        ssr.style_css
    );

    // 3. HtmlTableCell + TableSemantics + WAI-ARIA attributes emitted cleanly.
    for expected in [
        "role=\"table\"",
        "role=\"row\"",
        "role=\"columnheader\"",
        "role=\"rowheader\"",
        "role=\"cell\"",
        "scope=\"col\"",
        "scope=\"row\"",
        "abbr=\"Metric\"",
        "headers=\"th-q1\"",
        "colspan=\"2\"",
        "aria-rowcount=\"4\"",
        "aria-colcount=\"3\"",
        "aria-rowindex=\"1\"",
        "aria-rowindex=\"2\"",
        "aria-colindex=\"1\"",
        "aria-colindex=\"2\"",
        "aria-colspan=\"2\"",
        "aria-sort=\"ascending\"",
        "aria-selected=\"true\"",
        "data-nve-numeric=\"true\"",
    ] {
        assert!(
            ssr.html.contains(expected),
            "missing `{expected}` in SSR HTML:\n{}",
            ssr.html
        );
    }

    // 4. Headless/Taffy layout uses flex-basis:0px (width:auto) and aligns header/body columns.
    let store = surface.store();
    let th_q1 = store.find_by_test_id("th-q1").expect("th-q1");
    let td_q1 = store.find_by_test_id("td-rev-q1").expect("td-rev-q1");
    let td_span = store.find_by_test_id("td-span").expect("td-span");

    let th_layout = store.try_row::<Layout>(th_q1).expect("th layout");
    assert_eq!(th_layout.width(), Length::AUTO);
    assert_eq!(th_layout.flex_basis(), Length::points(0.0));
    assert_eq!(th_layout.flex_grow(), 1.0);

    let th_rect = headless.layout_of(th_q1).expect("th rect");
    let td_rect = headless.layout_of(td_q1).expect("td rect");
    let span_rect = headless.layout_of(td_span).expect("span rect");
    assert!((th_rect.x - td_rect.x).abs() < 0.01, "x mismatch: {th_rect:?} vs {td_rect:?}");
    assert!(
        (th_rect.width - td_rect.width).abs() < 0.01,
        "width mismatch: {th_rect:?} vs {td_rect:?}"
    );
    assert!(
        span_rect.width > td_rect.width * 1.9,
        "col_span=2 cell should span ~2 columns in Taffy: span={} single={}",
        span_rect.width,
        td_rect.width
    );

    // 5. Sparse TableSemantics row attached only where metadata was supplied.
    let tbl_node = store.find_by_test_id("tbl-root").expect("tbl-root");
    let tbl_sem = store.try_row::<TableSemantics>(tbl_node).expect("table semantics");
    assert_eq!(tbl_sem.row_count(), 4);
    assert_eq!(tbl_sem.col_count(), 3);
    let wrap_node = store.find_by_test_id("tbl-wrap").expect("tbl-wrap");
    assert!(
        store.try_row::<TableSemantics>(wrap_node).is_none(),
        "non-table wrapper must not carry TableSemantics"
    );
}

#[test]
fn table_scales_cleanly_under_dynamic_type_without_clipping() {
    fn render_at_scale(scale: f32) -> f32 {
        let mut surface = DioxusSurface::new_with_props(
            SurfaceId::ROOT,
            move |s: f32| {
                let theme = Theme::LIGHT.with_text_scale(s);
                rsx! {
                    ThemeProvider {
                        theme: theme,
                        Table {
                            TableBody {
                                TableRow {
                                    TableCell {
                                        test_id: Some("cell".to_owned()),
                                        text { "Dynamic Type Cell" }
                                    }
                                }
                            }
                        }
                    }
                }
            },
            scale,
        );
        let mut headless = HeadlessBackend::new();
        headless.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 400.0,
                height: 600.0,
                scale_factor: 1.0,
            },
        );
        surface
            .commit_to(FrameId(1), &mut headless)
            .expect("commit");
        let cell = surface.store().find_by_test_id("cell").expect("cell");
        assert!(cell != NodeId::NULL);
        headless.layout_of(cell).expect("cell rect").height
    }

    let h1 = render_at_scale(1.0);
    let h2 = render_at_scale(2.0);
    assert!(h2 > h1, "200% text scale must grow table cell height: 1x={h1} 2x={h2}");
}
