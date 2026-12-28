//! Verification tests for `nativeview_ui::Table` across Web SSR/DOM, Headless/Taffy layout,
//! Dynamic Type scaling, real pointer/keyboard dispatch, reactive TableContext, AccessKit
//! projection, SkiaBackend commit, and `--no-default-features` builds.

use crate::common;

use common::UiHarness;
use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_accessibility_web::register_accessibility_web_tables;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::{WebBackend, NV_BASE_RESET_CSS};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::Signal;
use nativeview_store::{Length, NodeId};
use nativeview_tables::tables::{Layout, Overflow, Position, Scroll, ScrollAxes, Visual};
use nativeview_tables::TestIdExt;
use nativeview_ui::{
    Table, TableAlign, TableBody, TableCell, TableFoot, TableHead, TableHeaderCell,
    TableHeaderScope, TableRow, Theme, ThemeProvider,
};
use nativeview_view::{view, Node, ReactiveSurface, Text, View};
use nativeview_web_html_web::register_web_html_systems;

fn render_surface<V: View + 'static>(
    app: impl FnOnce() -> V + 'static,
) -> (ReactiveSurface, HeadlessBackend, WebBackend) {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, app);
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
    nativeview_button_web::register(web.table_registry_mut());
    register_accessibility_web_tables(web.table_registry_mut());
    web.commit(surface.store(), surface.last_changes())
        .expect("web commit");
    (surface, headless, web)
}

#[test]
fn table_emits_semantic_html5_aria_and_aligns_columns_without_width_zero() {
    let (surface, headless, web) = render_surface(|| {
        let sort_clicks = Signal::new(0u32);
        let row_clicks = Signal::new(0u32);
        let counts =
            Text(move || format!("{},{}", sort_clicks.get(), row_clicks.get())).test_id("counts");

        view! {
            ThemeProvider {
                {counts}
                Table(
                    wrapper_test_id: "tbl-wrap",
                    test_id: "tbl-root",
                    caption: "Quarterly Metrics",
                    striped: true,
                    sticky_header: true,
                    row_count: 4u32,
                    col_count: 3u32,
                ) {
                    TableHead(test_id: "tbl-head") {
                        TableRow(test_id: "head-row", row_index: 1u32) {
                            TableHeaderCell(
                                test_id: "th-name",
                                scope: TableHeaderScope::Col,
                                row_index: 1u32,
                                col_index: 1u32,
                                sort: move || {
                                    Some(if sort_clicks.get().is_multiple_of(2) {
                                        TableSortDirection::Ascending
                                    } else {
                                        TableSortDirection::Descending
                                    })
                                },
                                headers: "grp-main",
                                abbr: "Metric",
                                on_sort: move |()| sort_clicks.update(|c| *c += 1),
                            ) {
                                "Metric Name"
                            }
                            TableHeaderCell(
                                test_id: "th-q1",
                                scope: TableHeaderScope::Col,
                                align: TableAlign::Right,
                                row_index: 1u32,
                                col_index: 2u32,
                            ) {
                                "Q1"
                            }
                            TableHeaderCell(
                                test_id: "th-q2",
                                scope: TableHeaderScope::Col,
                                align: TableAlign::Right,
                                row_index: 1u32,
                                col_index: 3u32,
                            ) {
                                "Q2"
                            }
                        }
                    }
                    TableBody {
                        TableRow(
                            test_id: "row-1",
                            row_index: 2u32,
                            selected: true,
                            on_press: move |()| row_clicks.update(|c| *c += 1),
                        ) {
                            TableHeaderCell(
                                test_id: "rh-rev",
                                scope: TableHeaderScope::Row,
                                row_index: 2u32,
                                col_index: 1u32,
                            ) {
                                "Revenue"
                            }
                            TableCell(
                                test_id: "td-rev-q1",
                                row_index: 2u32,
                                col_index: 2u32,
                                numeric: true,
                                headers: "th-q1",
                            ) {
                                "$120.50"
                            }
                            TableCell(
                                test_id: "td-rev-q2",
                                row_index: 2u32,
                                col_index: 3u32,
                                numeric: true,
                            ) {
                                "$142.00"
                            }
                        }
                        TableRow(test_id: "row-2", row_index: 3u32) {
                            TableCell(
                                test_id: "td-span",
                                row_index: 3u32,
                                col_index: 1u32,
                                col_span: 2u16,
                            ) {
                                "Combined Note"
                            }
                            TableCell(row_index: 3u32, col_index: 3u32, numeric: true) { "42" }
                        }
                    }
                    TableFoot {
                        TableRow(test_id: "foot-row", row_index: 5u32) {
                            TableCell(col_index: 1u32) { "Total" }
                            TableCell(col_index: 2u32, numeric: true) { "$120.50" }
                            TableCell(col_index: 3u32, numeric: true) { "$184.00" }
                        }
                    }
                }
            }
        }
    });
    let ssr = web.render_ssr(surface.store());

    #[cfg(feature = "web-html")]
    {
        for tag in [
            "<table ",
            "<caption ",
            "<thead ",
            "<tbody ",
            "<tfoot ",
            "<tr ",
            "<th ",
            "<td ",
        ] {
            assert!(
                ssr.html.contains(tag),
                "missing {tag} in SSR HTML:\n{}",
                ssr.html
            );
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

    let store = surface.store();
    let th_name = store.find_by_test_id("th-name").expect("th-name");
    let th_q1 = store.find_by_test_id("th-q1").expect("th-q1");
    let td_q1 = store.find_by_test_id("td-rev-q1").expect("td-rev-q1");
    let td_span = store.find_by_test_id("td-span").expect("td-span");
    let head = store.find_by_test_id("tbl-head").expect("tbl-head");
    let row2 = store.find_by_test_id("row-2").expect("row-2");
    let foot_row = store.find_by_test_id("foot-row").expect("foot-row");

    assert_eq!(
        store.try_row::<Layout>(head).unwrap().position(),
        Position::Sticky
    );
    assert_eq!(
        store.try_row::<Layout>(th_name).unwrap().position(),
        Position::Sticky
    );
    assert_eq!(
        store.try_row::<Layout>(th_q1).unwrap().position(),
        Position::Sticky
    );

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
    assert!(
        (th_rect.x - td_rect.x).abs() < 0.01,
        "x mismatch: {th_rect:?} vs {td_rect:?}"
    );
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

    let tbl_node = store.find_by_test_id("tbl-root").expect("tbl-root");
    let tbl_sem = store
        .try_row::<TableSemantics>(tbl_node)
        .expect("table semantics");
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
    let mut h = UiHarness::new(|| {
        let sort_step = Signal::new(0u8);
        let row_activations = Signal::new(0u32);
        let state =
            Text(move || format!("{},{}", sort_step.get(), row_activations.get())).test_id("state");

        view! {
            ThemeProvider {
                {state}
                Table {
                    TableHead {
                        TableRow {
                            TableHeaderCell(
                                test_id: "th-sort",
                                scope: TableHeaderScope::Col,
                                sort: move || match sort_step.get() % 3 {
                                    0 => Some(TableSortDirection::Ascending),
                                    1 => Some(TableSortDirection::Descending),
                                    _ => None,
                                },
                                on_sort: move |()| sort_step.update(|c| *c += 1),
                            ) {
                                "Name"
                            }
                        }
                    }
                    TableBody {
                        TableRow(
                            test_id: "row-btn",
                            on_press: move |()| row_activations.update(|c| *c += 1),
                        ) {
                            TableCell { "Alpha" }
                        }
                    }
                }
            }
        }
    });
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    register_accessibility_web_tables(web.table_registry_mut());

    let sort_btn_id = |h: &UiHarness| -> NodeId {
        let th = h.find("th-sort");
        *h.surface
            .store()
            .children(th)
            .first()
            .expect("sortable TableHeaderCell must contain inner Pressable")
    };

    let th = h.find("th-sort");
    assert_eq!(
        h.surface
            .store()
            .try_row::<TableSemantics>(th)
            .and_then(|r| r.sort()),
        Some(TableSortDirection::Ascending)
    );
    web.commit(h.surface.store(), h.surface.last_changes())
        .unwrap();
    assert!(web
        .render_ssr(h.surface.store())
        .html
        .contains("aria-sort=\"ascending\""));

    let btn = sort_btn_id(&h);
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_press(
        SurfaceId::ROOT,
        btn,
        nativeview_abi::TimestampUs(h.next_ts()),
        4.0,
        4.0,
    );
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "1,0");
    assert_eq!(
        h.surface
            .store()
            .try_row::<TableSemantics>(h.find("th-sort"))
            .and_then(|r| r.sort()),
        Some(TableSortDirection::Descending)
    );
    web.commit(h.surface.store(), h.surface.last_changes())
        .unwrap();
    assert!(web
        .render_ssr(h.surface.store())
        .html
        .contains("aria-sort=\"descending\""));

    let btn = sort_btn_id(&h);
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: btn, timestamp: nativeview_abi::TimestampUs(h.next_ts()), key: "Enter", code: "", flags: nativeview_abi::EventFlags::EMPTY, key_code: 0 });
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "2,0");
    assert_eq!(
        h.surface
            .store()
            .try_row::<TableSemantics>(h.find("th-sort"))
            .and_then(|r| r.sort()),
        None,
        "transitioning sort to None must clear TableSemantics::sort"
    );
    web.commit(h.surface.store(), h.surface.last_changes())
        .unwrap();
    assert!(
        !web.render_ssr(h.surface.store())
            .html
            .contains("aria-sort="),
        "transitioning sort to None must remove aria-sort from SSR"
    );

    let btn = sort_btn_id(&h);
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: btn, timestamp: nativeview_abi::TimestampUs(h.next_ts()), key: " ", code: "", flags: nativeview_abi::EventFlags::EMPTY, key_code: 0 });
    h.dispatch(&batch);
    assert_eq!(h.text_of("state"), "3,0");
    assert_eq!(
        h.surface
            .store()
            .try_row::<TableSemantics>(h.find("th-sort"))
            .and_then(|r| r.sort()),
        Some(TableSortDirection::Ascending)
    );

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
    let mut h = UiHarness::new(|| {
        let dense = Signal::new(false);
        let striped = Signal::new(false);
        let sticky = Signal::new(false);
        let show_caption = Signal::new(false);

        let toggle_all = Node::new()
            .test_id("toggle-all")
            .on_press(move |_| {
                dense.update(|v| *v = !*v);
                striped.update(|v| *v = !*v);
                sticky.update(|v| *v = !*v);
                show_caption.update(|v| *v = !*v);
            })
            .child(Text("Toggle"));

        view! {
            ThemeProvider {
                {toggle_all}
                Table(
                    wrapper_test_id: "wrap",
                    test_id: "tbl",
                    caption: move || show_caption.get().then_some("Dynamic Caption"),
                    dense: dense,
                    striped: striped,
                    sticky_header: sticky,
                ) {
                    TableHead(test_id: "thead") {
                        TableRow(test_id: "head-tr", even: true) {
                            TableHeaderCell(test_id: "th") { "Col" }
                        }
                    }
                    TableBody {
                        TableRow(test_id: "body-tr-0", even: false) {
                            TableCell(test_id: "td-0") { "A" }
                        }
                        TableRow(test_id: "body-tr-1", even: true) {
                            TableCell(test_id: "td-1") { "B" }
                        }
                    }
                    TableFoot {
                        TableRow(test_id: "foot-tr", even: true) {
                            TableCell { "Sum" }
                        }
                    }
                }
            }
        }
    });

    let initial_tbl_id = h.find("tbl");
    assert_eq!(
        h.surface.store().children(initial_tbl_id).len(),
        3,
        "caption=None must emit zero placeholder nodes inside <table> (thead+tbody+tfoot=3)"
    );
    assert_eq!(h.padding(h.find("td-0")).top, 8.0);
    assert_eq!(h.bg(h.find("body-tr-1")), ColorRgba::TRANSPARENT);
    assert_eq!(
        h.surface
            .store()
            .try_row::<Layout>(h.find("th"))
            .unwrap()
            .position(),
        Position::Static
    );
    let scroll_node = |h: &UiHarness| h.surface.store().children(h.find("wrap"))[0];
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(h.find("wrap"))
            .unwrap()
            .overflow_x(),
        Overflow::Hidden,
        "outer table-wrapper keeps rounded border/bg unmasked and clips corners"
    );
    assert!(
        !h.surface.store().has::<Scroll>(h.find("wrap")),
        "outer table-wrapper chrome must remain unmasked (no Scroll row)"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(scroll_node(&h))
            .unwrap()
            .overflow_x(),
        Overflow::Auto
    );
    let wrapper_scroll_axes = |h: &UiHarness| {
        h.surface
            .store()
            .try_row::<Scroll>(scroll_node(h))
            .map(|r| r.axes())
    };
    assert_eq!(
        wrapper_scroll_axes(&h),
        Some(ScrollAxes::Horizontal),
        "non-sticky inner table-scroll must be a native horizontal scroll container (Scroll row)"
    );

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
    assert_eq!(
        h.padding(h.find("td-0")).top,
        4.0,
        "dense=true must reactively shrink cell padding"
    );
    assert_ne!(
        h.bg(h.find("body-tr-1")),
        ColorRgba::TRANSPARENT,
        "striped=true must reactively stripe even body row"
    );
    assert_eq!(h.bg(h.find("body-tr-0")), ColorRgba::TRANSPARENT);
    assert_eq!(
        h.bg(h.find("head-tr")),
        ColorRgba::TRANSPARENT,
        "TableHead must never be striped"
    );
    assert_eq!(
        h.bg(h.find("foot-tr")),
        ColorRgba::TRANSPARENT,
        "TableFoot must never be striped"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Layout>(h.find("thead"))
            .unwrap()
            .position(),
        Position::Sticky
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Layout>(h.find("th"))
            .unwrap()
            .position(),
        Position::Sticky
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(h.find("wrap"))
            .unwrap()
            .overflow_x(),
        Overflow::Visible,
        "sticky_header=true must clear overflow:hidden on outer wrapper"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(scroll_node(&h))
            .map_or(Overflow::Visible, |v| v.overflow_x()),
        Overflow::Visible,
        "sticky_header=true must clear overflow-x:auto on inner scroll viewport"
    );
    assert_eq!(
        wrapper_scroll_axes(&h),
        None,
        "sticky_header=true must detach the inner table-scroll Scroll row"
    );

    h.press("toggle-all");
    assert_eq!(h.find("tbl"), initial_tbl_id);
    assert_eq!(h.surface.store().children(initial_tbl_id).len(), 3);
    assert_eq!(h.padding(h.find("td-0")).top, 8.0);
    assert_eq!(h.bg(h.find("body-tr-1")), ColorRgba::TRANSPARENT);
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(h.find("wrap"))
            .unwrap()
            .overflow_x(),
        Overflow::Hidden
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(scroll_node(&h))
            .unwrap()
            .overflow_x(),
        Overflow::Auto
    );
    assert_eq!(wrapper_scroll_axes(&h), Some(ScrollAxes::Horizontal));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn table_projects_into_accesskit_bridge_and_commits_on_skia_backend() {
    use accesskit::{Role, SortDirection};
    use nativeview_accessibility::{
        encode_store_node_id, A11yGeometryProvider, AccessKitTreeBridge, StoreEpoch,
    };
    use nativeview_backend_skia::SkiaBackend;

    struct BackendGeo<'a>(&'a HeadlessBackend);
    impl A11yGeometryProvider for BackendGeo<'_> {
        fn layout_rect(&self, id: NodeId) -> Option<nativeview_engine::LayoutRect> {
            self.0.layout_of(id)
        }
    }

    let mut h = UiHarness::new(|| {
        let sort_step = Signal::new(0u8);
        view! {
            ThemeProvider {
                Table(test_id: "ak-tbl", row_count: 3u32, col_count: 2u32) {
                    TableHead {
                        TableRow(test_id: "ak-r1", row_index: 1u32) {
                            TableHeaderCell(
                                test_id: "ak-th1",
                                row_index: 1u32,
                                col_index: 1u32,
                                sort: move || match sort_step.get() % 3 {
                                    0 => Some(TableSortDirection::Ascending),
                                    1 => Some(TableSortDirection::Descending),
                                    _ => None,
                                },
                                on_sort: move |()| sort_step.update(|c| *c += 1),
                            ) {
                                "Item"
                            }
                            TableHeaderCell(test_id: "ak-th2", row_index: 1u32, col_index: 2u32) {
                                "Price"
                            }
                        }
                    }
                    TableBody {
                        TableRow(test_id: "ak-r2", row_index: 2u32) {
                            TableCell(
                                test_id: "ak-td1",
                                row_index: 2u32,
                                col_index: 1u32,
                                col_span: 2u16,
                            ) {
                                "Full Row"
                            }
                        }
                    }
                }
            }
        }
    });
    let epoch = StoreEpoch::INITIAL;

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

    let btn = h.surface.store().children(h.find("ak-th1"))[0];
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_press(
        SurfaceId::ROOT,
        btn,
        nativeview_abi::TimestampUs(h.next_ts()),
        4.0,
        4.0,
    );
    h.dispatch(&batch);
    let upd2 = bridge
        .sync_changes(
            h.surface.store(),
            h.surface.last_changes(),
            &BackendGeo(&h.backend),
            "Table",
            false,
        )
        .expect("sort descending update");
    assert_eq!(
        find_ak(&upd2, epoch, h.find("ak-th1")).sort_direction(),
        Some(SortDirection::Descending)
    );

    let btn = h.surface.store().children(h.find("ak-th1"))[0];
    let mut batch = nativeview_abi::EventBatchBuf::new();
    batch.push_press(
        SurfaceId::ROOT,
        btn,
        nativeview_abi::TimestampUs(h.next_ts()),
        4.0,
        4.0,
    );
    h.dispatch(&batch);
    let upd3 = bridge
        .sync_changes(
            h.surface.store(),
            h.surface.last_changes(),
            &BackendGeo(&h.backend),
            "Table",
            false,
        )
        .expect("sort none update");
    assert_eq!(
        find_ak(&upd3, epoch, h.find("ak-th1")).sort_direction(),
        None
    );
}

#[test]
fn table_scales_cleanly_under_dynamic_type_without_clipping() {
    fn render_at_scale(scale: f32) -> f32 {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let theme = Theme::LIGHT.with_text_scale(scale);
            view! {
                ThemeProvider(theme: theme) {
                    Table {
                        TableBody {
                            TableRow {
                                TableCell(test_id: "cell") { "Dynamic Type Cell" }
                            }
                        }
                    }
                }
            }
        });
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
    assert!(
        h2 > h1,
        "200% text scale must grow table cell height: 1x={h1} 2x={h2}"
    );
}
