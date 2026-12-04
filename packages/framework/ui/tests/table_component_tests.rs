//! Verification tests for `nativeview_ui::Table` across Web SSR/DOM, Headless/Taffy layout,
//! Dynamic Type scaling, real pointer/keyboard dispatch, reactive TableContext, AccessKit
//! projection, SkiaBackend commit, and `--no-default-features` builds.

mod common;

use common::UiHarness;
use dioxus_signals::WritableExt;
use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::{WebBackend, NV_BASE_RESET_CSS};
use nativeview_dioxus::dioxus_elements::backend::{StoreBackend, Viewport};
use nativeview_dioxus::prelude::*;
use nativeview_store::{Length, NodeId};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_accessibility_web::register_accessibility_web_tables;
use nativeview_tables::tables::{Layout, Overflow, Position, Visual};
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    Table, TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell,
    TableHeaderScope, TableRow, Theme, ThemeProvider,
};
use nativeview_web_html_web::register_web_html_systems;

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
    register_accessibility_web_tables(web.table_registry_mut());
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
                        test_id: Some("tbl-head".to_owned()),
                        TableRow {
                            test_id: Some("head-row".to_owned()),
                            row_index: Some(1),
                            TableHeaderCell {
                                test_id: Some("th-name".to_owned()),
                                scope: TableHeaderScope::Col,
                                row_index: Some(1),
                                col_index: Some(1),
                                sort: Some(dir),
                                headers: Some("grp-main".to_owned()),
                                abbr: Some("Metric".to_owned()),
                                on_sort: move |_| sort_clicks += 1,
                                text { "Metric Name" }
                            }
                            TableHeaderCell {
                                test_id: Some("th-q1".to_owned()),
                                scope: TableHeaderScope::Col,
                                align: TableAlign::Right,
                                row_index: Some(1),
                                col_index: Some(2),
                                text { "Q1" }
                            }
                            TableHeaderCell {
                                test_id: Some("th-q2".to_owned()),
                                scope: TableHeaderScope::Col,
                                align: TableAlign::Right,
                                row_index: Some(1),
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
                                row_index: Some(2),
                                col_index: Some(1),
                                text { "Revenue" }
                            }
                            TableCell {
                                test_id: Some("td-rev-q1".to_owned()),
                                row_index: Some(2),
                                col_index: Some(2),
                                numeric: true,
                                headers: Some("th-q1".to_owned()),
                                text { "$120.50" }
                            }
                            TableCell {
                                test_id: Some("td-rev-q2".to_owned()),
                                row_index: Some(2),
                                col_index: Some(3),
                                numeric: true,
                                text { "$142.00" }
                            }
                        }
                        TableRow {
                            test_id: Some("row-2".to_owned()),
                            row_index: Some(3),
                            TableCell {
                                test_id: Some("td-span".to_owned()),
                                row_index: Some(3),
                                col_index: Some(1),
                                col_span: Some(2),
                                text { "Combined Note" }
                            }
                            TableCell {
                                row_index: Some(3),
                                col_index: Some(3),
                                numeric: true,
                                text { "42" }
                            }
                        }
                    }
                    TableFoot {
                        TableRow {
                            test_id: Some("foot-row".to_owned()),
                            row_index: Some(5),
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

    // 1. Semantic HTML5 tags + base reset rules (when web-html feature is enabled).
    #[cfg(feature = "web-html")]
    {
        for tag in ["<table ", "<caption ", "<thead ", "<tbody ", "<tfoot ", "<tr ", "<th ", "<td "] {
            assert!(ssr.html.contains(tag), "missing {tag} in SSR HTML:\n{}", ssr.html);
        }
        for expected in [
            "scope=\"col\"",
            "scope=\"row\"",
            "abbr=\"Metric\"",
            "headers=\"grp-main\"",
            "headers=\"th-q1\"",
            "colspan=\"2\"",
            "type=\"button\"",
            "data-nv-numeric=\"true\"",
        ] {
            assert!(
                ssr.html.contains(expected),
                "missing `{expected}` in SSR HTML:\n{}",
                ssr.html
            );
        }
        // Native <caption> already names <table>; never duplicate caption into aria-label.
        assert!(
            !ssr.html.contains("aria-label=\"Quarterly Metrics\""),
            "caption must not be duplicated into aria-label on Web:\n{}",
            ssr.html
        );
    }
    #[cfg(not(feature = "web-html"))]
    {
        assert!(
            ssr.html.contains("aria-label=\"Quarterly Metrics\""),
            "non-web-html builds must fall back to aria-label from caption:\n{}",
            ssr.html
        );
    }

    assert!(NV_BASE_RESET_CSS.contains(":where(tfoot.nv){display:table-footer-group}"));
    assert!(NV_BASE_RESET_CSS.contains(":where(caption.nv){display:table-caption;"));
    assert!(NV_BASE_RESET_CSS.contains(":where(colgroup.nv){display:table-column-group}"));
    assert!(NV_BASE_RESET_CSS.contains(":where(col.nv){display:table-column}"));

    // 2. Zero width:0px override in Web SSR CSS; sticky_header omits overflow-x:auto on wrapper.
    assert!(
        !ssr.style_css.contains("width:0px;"),
        "Web table CSS must never emit width:0px:\n{}",
        ssr.style_css
    );
    assert!(
        !ssr.style_css.contains("overflow-x:auto;"),
        "sticky_header wrapper must not force overflow-x:auto:\n{}",
        ssr.style_css
    );

    // 3. Cross-platform TableSemantics + WAI-ARIA attributes emitted cleanly.
    for expected in [
        "role=\"table\"",
        "role=\"row\"",
        "role=\"columnheader\"",
        "role=\"rowheader\"",
        "role=\"cell\"",
        "aria-rowcount=\"4\"",
        "aria-colcount=\"3\"",
        "aria-rowindex=\"1\"",
        "aria-rowindex=\"2\"",
        "aria-colindex=\"1\"",
        "aria-colindex=\"2\"",
        "aria-colspan=\"2\"",
        "aria-sort=\"ascending\"",
        "aria-selected=\"true\"",
    ] {
        assert!(
            ssr.html.contains(expected),
            "missing `{expected}` in SSR HTML:\n{}",
            ssr.html
        );
    }

    // 4. Headless/Taffy layout uses flex-basis:0px (width:auto), sticky on <th> + <thead>,
    //    body-only striping (never TableFoot/TableHead), and aligned columns.
    let store = surface.store();
    let th_name = store.find_by_test_id("th-name").expect("th-name");
    let th_q1 = store.find_by_test_id("th-q1").expect("th-q1");
    let td_q1 = store.find_by_test_id("td-rev-q1").expect("td-rev-q1");
    let td_span = store.find_by_test_id("td-span").expect("td-span");
    let head = store.find_by_test_id("tbl-head").expect("tbl-head");
    let row2 = store.find_by_test_id("row-2").expect("row-2");
    let foot_row = store.find_by_test_id("foot-row").expect("foot-row");

    assert_eq!(store.try_row::<Layout>(head).unwrap().position(), Position::Sticky);
    assert_eq!(store.try_row::<Layout>(th_name).unwrap().position(), Position::Sticky);
    assert_eq!(store.try_row::<Layout>(th_q1).unwrap().position(), Position::Sticky);

    // Body row 2 (odd row_index=3) is striped, while TableFoot (even with odd row_index=5) is NOT.
    assert_ne!(
        ColorRgba::from(store.try_row::<Visual>(row2).unwrap().background()),
        ColorRgba::TRANSPARENT
    );
    assert_eq!(
        ColorRgba::from(store.try_row::<Visual>(foot_row).unwrap().background()),
        ColorRgba::TRANSPARENT,
        "TableFoot rows must never receive striped background"
    );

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
fn table_sort_and_row_dispatch_press_and_keyboard_and_clear_aria_sort() {
    fn app() -> Element {
        let mut sort_step = use_signal(|| 0u8);
        let mut row_activations = use_signal(|| 0u32);
        let sort_dir = match sort_step() % 3 {
            0 => Some(TableSortDirection::Ascending),
            1 => Some(TableSortDirection::Descending),
            _ => None,
        };
        rsx! {
            ThemeProvider {
                Table {
                    TableHead {
                        TableRow {
                            TableHeaderCell {
                                test_id: Some("th-sort".to_owned()),
                                scope: TableHeaderScope::Col,
                                sort: sort_dir,
                                on_sort: move |_| sort_step.set(sort_step() + 1),
                                text { "Name" }
                            }
                        }
                    }
                    TableBody {
                        TableRow {
                            test_id: Some("row-btn".to_owned()),
                            on_press: move |_| row_activations.set(row_activations() + 1),
                            TableCell { text { "Alpha" } }
                        }
                    }
                }
                text { test_id: "state", "{sort_step()},{row_activations()}" }
            }
        }
    }

    let mut h = UiHarness::new(app);
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    register_accessibility_web_tables(web.table_registry_mut());

    // Helper to find the inner sort button inside `th-sort`.
    let sort_btn_id = |h: &UiHarness| -> NodeId {
        let th = h.find("th-sort");
        *h.surface
            .store()
            .children(th)
            .first()
            .expect("sortable TableHeaderCell must contain inner ButtonPressable")
    };

    // Initial: Ascending.
    let th = h.find("th-sort");
    assert_eq!(
        h.surface.store().try_row::<TableSemantics>(th).and_then(|r| r.sort()),
        Some(TableSortDirection::Ascending)
    );
    web.commit(h.surface.store(), h.surface.last_changes()).unwrap();
    assert!(web.render_ssr(h.surface.store()).html.contains("aria-sort=\"ascending\""));

    // 1. Click (Press) on sort button -> Descending.
    let btn = sort_btn_id(&h);
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, btn, nativeview_abi::TimestampUs(h.next_ts()), 4.0, 4.0);
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "1,0");
    assert_eq!(
        h.surface.store().try_row::<TableSemantics>(h.find("th-sort")).and_then(|r| r.sort()),
        Some(TableSortDirection::Descending)
    );
    web.commit(h.surface.store(), h.surface.last_changes()).unwrap();
    assert!(web.render_ssr(h.surface.store()).html.contains("aria-sort=\"descending\""));

    // 2. Enter keydown on sort button -> None (aria-sort completely removed!).
    let btn = sort_btn_id(&h);
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_key_down(
        SurfaceId::ROOT,
        btn,
        nativeview_abi::TimestampUs(h.next_ts()),
        "Enter",
        "",
        nativeview_abi::EventFlags::EMPTY,
        0,
    );
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "2,0");
    assert_eq!(
        h.surface.store().try_row::<TableSemantics>(h.find("th-sort")).and_then(|r| r.sort()),
        None,
        "transitioning sort to None must clear TableSemantics::sort"
    );
    web.commit(h.surface.store(), h.surface.last_changes()).unwrap();
    assert!(
        !web.render_ssr(h.surface.store()).html.contains("aria-sort="),
        "transitioning sort to None must remove aria-sort from SSR"
    );

    // 3. Space keydown on sort button -> cycles back to Ascending.
    let btn = sort_btn_id(&h);
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_key_down(
        SurfaceId::ROOT,
        btn,
        nativeview_abi::TimestampUs(h.next_ts()),
        " ",
        "",
        nativeview_abi::EventFlags::EMPTY,
        0,
    );
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "3,0");
    assert_eq!(
        h.surface.store().try_row::<TableSemantics>(h.find("th-sort")).and_then(|r| r.sort()),
        Some(TableSortDirection::Ascending)
    );

    // 4. Interactive TableRow responds to Press, Enter, and Space (ignores non-activation keys).
    h.press("row-btn");
    assert_eq!(h.text_of("state"), "3,1");
    h.keydown("row-btn", "Enter", false);
    assert_eq!(h.text_of("state"), "3,2");
    h.keydown("row-btn", " ", false);
    assert_eq!(h.text_of("state"), "3,3");
    h.keydown("row-btn", "Space", false);
    assert_eq!(h.text_of("state"), "3,4");
    h.keydown("row-btn", "a", false);
    assert_eq!(h.text_of("state"), "3,4");
}

#[test]
fn table_reactive_context_toggles_dense_striped_sticky_and_caption_without_remount() {
    fn app() -> Element {
        let mut dense = use_signal(|| false);
        let mut striped = use_signal(|| false);
        let mut sticky = use_signal(|| false);
        let mut show_caption = use_signal(|| false);
        rsx! {
            ThemeProvider {
                pressable {
                    test_id: "toggle-all",
                    onpress: move |_| {
                        dense.set(!dense());
                        striped.set(!striped());
                        sticky.set(!sticky());
                        show_caption.set(!show_caption());
                    },
                    text { "Toggle" }
                }
                Table {
                    wrapper_test_id: Some("wrap".to_owned()),
                    test_id: Some("tbl".to_owned()),
                    caption: show_caption().then(|| "Dynamic Caption".to_owned()),
                    dense: dense(),
                    striped: striped(),
                    sticky_header: sticky(),
                    TableHead {
                        test_id: Some("thead".to_owned()),
                        TableRow {
                            test_id: Some("head-tr".to_owned()),
                            even: Some(true),
                            TableHeaderCell {
                                test_id: Some("th".to_owned()),
                                text { "Col" }
                            }
                        }
                    }
                    TableBody {
                        TableRow {
                            test_id: Some("body-tr-0".to_owned()),
                            even: Some(false),
                            TableCell { test_id: Some("td-0".to_owned()), text { "A" } }
                        }
                        TableRow {
                            test_id: Some("body-tr-1".to_owned()),
                            even: Some(true),
                            TableCell { test_id: Some("td-1".to_owned()), text { "B" } }
                        }
                    }
                    TableFoot {
                        TableRow {
                            test_id: Some("foot-tr".to_owned()),
                            even: Some(true),
                            TableCell { text { "Sum" } }
                        }
                    }
                }
            }
        }
    }

    let mut h = UiHarness::new(app);
    let initial_tbl_id = h.find("tbl");
    assert_eq!(
        h.surface.store().children(initial_tbl_id).len(),
        3,
        "caption=None must emit zero placeholder nodes inside <table> (thead+tbody+tfoot=3)"
    );
    assert_eq!(h.padding(h.find("td-0")).top, 8.0);
    assert_eq!(h.bg(h.find("body-tr-1")), ColorRgba::TRANSPARENT);
    assert_eq!(
        h.surface.store().try_row::<Layout>(h.find("th")).unwrap().position(),
        Position::Static
    );
    assert_eq!(
        h.surface.store().try_row::<Visual>(h.find("wrap")).unwrap().overflow_x(),
        Overflow::Auto
    );

    // Toggle dense=true, striped=true, sticky_header=true, caption=Some(...)
    h.press("toggle-all");
    assert_eq!(
        h.find("tbl"),
        initial_tbl_id,
        "toggling caption must NOT remount the <table> node"
    );
    assert_eq!(
        h.surface.store().children(initial_tbl_id).len(),
        4,
        "caption=Some adds caption child cleanly"
    );
    assert_eq!(h.padding(h.find("td-0")).top, 4.0, "dense=true must reactively shrink cell padding");
    assert_ne!(
        h.bg(h.find("body-tr-1")),
        ColorRgba::TRANSPARENT,
        "striped=true must reactively stripe even body row"
    );
    assert_eq!(h.bg(h.find("body-tr-0")), ColorRgba::TRANSPARENT);
    assert_eq!(h.bg(h.find("head-tr")), ColorRgba::TRANSPARENT, "TableHead must never be striped");
    assert_eq!(h.bg(h.find("foot-tr")), ColorRgba::TRANSPARENT, "TableFoot must never be striped");
    assert_eq!(
        h.surface.store().try_row::<Layout>(h.find("thead")).unwrap().position(),
        Position::Sticky
    );
    assert_eq!(
        h.surface.store().try_row::<Layout>(h.find("th")).unwrap().position(),
        Position::Sticky
    );
    assert_eq!(
        h.surface.store().try_row::<Visual>(h.find("wrap")).unwrap().overflow_x(),
        Overflow::Visible,
        "sticky_header=true must clear overflow-x:auto on wrapper"
    );

    // Toggle back to initial values: still same <table> NodeId and zero placeholders!
    h.press("toggle-all");
    assert_eq!(h.find("tbl"), initial_tbl_id);
    assert_eq!(h.surface.store().children(initial_tbl_id).len(), 3);
    assert_eq!(h.padding(h.find("td-0")).top, 8.0);
    assert_eq!(h.bg(h.find("body-tr-1")), ColorRgba::TRANSPARENT);
    assert_eq!(
        h.surface.store().try_row::<Visual>(h.find("wrap")).unwrap().overflow_x(),
        Overflow::Auto
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn table_projects_into_accesskit_bridge_and_commits_on_skia_backend() {
    use accesskit::{Role, SortDirection};
    use nativeview_accessibility::{encode_store_node_id, A11yGeometryProvider, AccessKitTreeBridge, StoreEpoch};
    use nativeview_backend_skia::SkiaBackend;

    struct BackendGeo<'a>(&'a HeadlessBackend);
    impl A11yGeometryProvider for BackendGeo<'_> {
        fn layout_rect(&self, id: NodeId) -> Option<nativeview_engine::LayoutRect> {
            self.0.layout_of(id)
        }
    }

    fn app() -> Element {
        let mut sort_step = use_signal(|| 0u8);
        let sort = match sort_step() % 3 {
            0 => Some(TableSortDirection::Ascending),
            1 => Some(TableSortDirection::Descending),
            _ => None,
        };
        rsx! {
            ThemeProvider {
                Table {
                    test_id: Some("ak-tbl".to_owned()),
                    row_count: Some(3),
                    col_count: Some(2),
                    TableHead {
                        TableRow {
                            test_id: Some("ak-r1".to_owned()),
                            row_index: Some(1),
                            TableHeaderCell {
                                test_id: Some("ak-th1".to_owned()),
                                row_index: Some(1),
                                col_index: Some(1),
                                sort: sort,
                                on_sort: move |_| sort_step.set(sort_step() + 1),
                                text { "Item" }
                            }
                            TableHeaderCell {
                                test_id: Some("ak-th2".to_owned()),
                                row_index: Some(1),
                                col_index: Some(2),
                                text { "Price" }
                            }
                        }
                    }
                    TableBody {
                        TableRow {
                            test_id: Some("ak-r2".to_owned()),
                            row_index: Some(2),
                            TableCell {
                                test_id: Some("ak-td1".to_owned()),
                                row_index: Some(2),
                                col_index: Some(1),
                                col_span: Some(2),
                                text { "Full Row" }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut h = UiHarness::new(app);
    let epoch = StoreEpoch::INITIAL;

    // 1. SkiaBackend commits the exact Table store cleanly and computes aligned layout rects.
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    skia.commit(h.surface.store(), h.surface.last_changes())
        .expect("SkiaBackend commit");
    let skia_th1 = skia.layout_of(h.find("ak-th1")).expect("skia th1 rect");
    let skia_th2 = skia.layout_of(h.find("ak-th2")).expect("skia th2 rect");
    let skia_td1 = skia.layout_of(h.find("ak-td1")).expect("skia td1 rect");
    assert!(skia_th1.width > 100.0 && skia_th2.width > 100.0);
    assert!((skia_th1.width - skia_th2.width).abs() < 1.0);
    assert!(skia_td1.width > skia_th1.width * 1.9);

    // 2. AccessKitTreeBridge projects Table/Row/ColumnHeader/Cell + 0-based indices/spans/sort.
    let mut bridge = AccessKitTreeBridge::new();
    let upd = bridge.build_full_tree_update(h.surface.store(), &BackendGeo(&h.backend), "Table");
    fn find_ak(u: &accesskit::TreeUpdate, epoch: StoreEpoch, nid: NodeId) -> &accesskit::Node {
        let ak_id = encode_store_node_id(epoch, nid);
        u.nodes
            .iter()
            .find(|(id, _)| *id == ak_id)
            .map(|(_, n)| n)
            .expect("AccessKit node")
    }

    let ak_tbl = find_ak(&upd, epoch, h.find("ak-tbl"));
    assert_eq!(ak_tbl.role(), Role::Table);
    assert_eq!(ak_tbl.row_count(), Some(3));
    assert_eq!(ak_tbl.column_count(), Some(2));

    let ak_r1 = find_ak(&upd, epoch, h.find("ak-r1"));
    assert_eq!(ak_r1.role(), Role::Row);
    assert_eq!(ak_r1.row_index(), Some(0));

    let ak_th1 = find_ak(&upd, epoch, h.find("ak-th1"));
    assert_eq!(ak_th1.role(), Role::ColumnHeader);
    assert_eq!(ak_th1.row_index(), Some(0));
    assert_eq!(ak_th1.column_index(), Some(0));
    assert_eq!(ak_th1.sort_direction(), Some(SortDirection::Ascending));

    let ak_td1 = find_ak(&upd, epoch, h.find("ak-td1"));
    assert_eq!(ak_td1.role(), Role::Cell);
    assert_eq!(ak_td1.row_index(), Some(1));
    assert_eq!(ak_td1.column_index(), Some(0));
    assert_eq!(ak_td1.column_span(), Some(2));

    // 3. Press sort button -> incremental AccessKit update reflects Descending, then None.
    let btn = h.surface.store().children(h.find("ak-th1"))[0];
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, btn, nativeview_abi::TimestampUs(h.next_ts()), 4.0, 4.0);
    h.dispatch(&batch);
    let upd2 = bridge
        .sync_changes(h.surface.store(), h.surface.last_changes(), &BackendGeo(&h.backend), "Table", false)
        .expect("sort descending update");
    assert_eq!(find_ak(&upd2, epoch, h.find("ak-th1")).sort_direction(), Some(SortDirection::Descending));

    let btn = h.surface.store().children(h.find("ak-th1"))[0];
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, btn, nativeview_abi::TimestampUs(h.next_ts()), 4.0, 4.0);
    h.dispatch(&batch);
    let upd3 = bridge
        .sync_changes(h.surface.store(), h.surface.last_changes(), &BackendGeo(&h.backend), "Table", false)
        .expect("sort none update");
    assert_eq!(find_ak(&upd3, epoch, h.find("ak-th1")).sort_direction(), None);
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
