use super::*;
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::tables::{FlexWrap, Layout, OverscrollBehavior, Scroll, ScrollAxes, Scrollbars, WhiteSpace};
use nativeview_tables::{LayoutDirection, TestIdExt};
use nativeview_view::{ChildrenFn, ReactiveSurface, Text};

#[test]
fn active_tab_reselect_scrolls_matching_panel_to_top() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        TabsRoot::builder()
            .default_value("a")
            .id_prefix("t")
            .children(AnyView::new((
                TabList::builder()
                    .children(AnyView::new((
                        TabTrigger::builder()
                            .value("a")
                            .test_id("ta")
                            .children(AnyView::new(Text("A")))
                            .build(),
                        TabTrigger::builder()
                            .value("b")
                            .test_id("tb")
                            .children(AnyView::new(Text("B")))
                            .build(),
                    )))
                    .build(),
                TabPanel::builder()
                    .value("a")
                    .test_id("pa")
                    .children(ChildrenFn::new(|| AnyView::new(Text("PA"))))
                    .build(),
                TabPanel::builder()
                    .value("b")
                    .test_id("pb")
                    .children(ChildrenFn::new(|| AnyView::new(Text("PB"))))
                    .build(),
            )))
            .build()
    });
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("frame 1");
    let (ta, tb) = (
        surface.store().find_by_test_id("ta").expect("ta"),
        surface.store().find_by_test_id("tb").expect("tb"),
    );
    let pa = surface.store().find_by_test_id("pa").expect("pa");
    assert_eq!(
        surface
            .store()
            .try_row::<Scroll>(pa)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );

    let press = |surf: &mut ReactiveSurface, be: &mut HeadlessBackend, node, ts, frame| {
        let mut b = EventBatchBuf::new();
        b.push_press(SurfaceId::ROOT, node, TimestampUs(ts), 4.0, 4.0);
        assert!(surf.dispatch_events(b.as_validated()));
        surf.commit_to(FrameId(frame), be).expect("commit");
    };
    press(&mut surface, &mut backend, ta, 10, 2);
    let sc = surface
        .store()
        .try_row::<Scroll>(pa)
        .expect("scroll row on reselect");
    assert_eq!(sc.requested_scroll_y(), Some(0.0));
    assert_eq!(sc.requested_scroll_seq(), 1);

    // Switching to "b" and back to "a" must NOT spuriously trigger scroll-to-top.
    press(&mut surface, &mut backend, tb, 20, 3);
    let pb = surface.store().find_by_test_id("pb").expect("pb");
    assert_eq!(
        surface
            .store()
            .try_row::<Scroll>(pb)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );
    press(&mut surface, &mut backend, ta, 30, 4);
    let pa2 = surface.store().find_by_test_id("pa").expect("pa2");
    assert_eq!(
        surface
            .store()
            .try_row::<Scroll>(pa2)
            .map_or(0, |s| s.requested_scroll_seq()),
        0
    );

    // Re-tapping "a" after switch-back scrolls the panel again. It is another one now, so this is its first request.
    press(&mut surface, &mut backend, ta, 40, 5);
    let sc2 = surface
        .store()
        .try_row::<Scroll>(pa2)
        .expect("scroll row on 2nd reselect");
    assert_eq!(sc2.requested_scroll_y(), Some(0.0));
    assert_eq!(sc2.requested_scroll_seq(), 1);
}

#[test]
fn scrollable_tab_list_sets_default_custom_zero_fade_and_rtl_layout() {
    use crate::components::layout::scroll_area::ScrollArea;
    use crate::components::navigation::Breadcrumb;
    use crate::components::table::{Table, TableBody, TableCell, TableRow};
    use crate::parts::BreadcrumbItem;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .child(
                TabsRoot::builder()
                    .default_value("one")
                    .children(AnyView::new(
                        TabList::builder()
                            .test_id("tabs-default-fade")
                            .scrollable(true)
                            .nv_style(TypedStyle::new().direction(LayoutDirection::Rtl))
                            .children(AnyView::new((
                                TabTrigger::builder()
                                    .value("one")
                                    .test_id("tab-one")
                                    .children(AnyView::new(Text("Overview")))
                                    .build(),
                                TabTrigger::builder()
                                    .value("two")
                                    .test_id("tab-two")
                                    .children(AnyView::new(Text("Deployments")))
                                    .build(),
                            )))
                            .build(),
                    ))
                    .build(),
            )
            .child(
                TabsRoot::builder()
                    .default_value("a")
                    .children(AnyView::new(
                        TabList::builder()
                            .test_id("tabs-custom-fade")
                            .scrollable(true)
                            .fading_edge_length(28.0)
                            .children(AnyView::new(
                                TabTrigger::builder()
                                    .value("a")
                                    .children(AnyView::new(Text("A")))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            )
            .child(
                TabsRoot::builder()
                    .default_value("z")
                    .children(AnyView::new(
                        TabList::builder()
                            .test_id("tabs-zero-fade")
                            .scrollable(true)
                            .fading_edge_length(0.0)
                            .children(AnyView::new(
                                TabTrigger::builder()
                                    .value("z")
                                    .children(AnyView::new(Text("Z")))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            )
            .child(
                ScrollArea::builder()
                    .test_id("scroll-area-class")
                    .class(tw!("h-[180px] rounded-lg"))
                    .fading_edge_length(20.0)
                    .children(AnyView::new(Text("Item")))
                    .build(),
            )
            .child(
                Breadcrumb::builder()
                    .test_id("crumb-scroll")
                    .scrollable(true)
                    .items(vec![
                        BreadcrumbItem::new("Workspace").href("/"),
                        BreadcrumbItem::new("Deployments").href("/deployments"),
                        BreadcrumbItem::new("Production"),
                    ])
                    .build(),
            )
            .child(
                Table::builder()
                    .wrapper_test_id("table-fade-wrap")
                    .fading_edge_length(24.0)
                    .children(AnyView::new(
                        TableBody::builder()
                            .children(AnyView::new(
                                TableRow::builder()
                                    .children(AnyView::new(
                                        TableCell::builder()
                                            .children(AnyView::new(Text("Cell")))
                                            .build(),
                                    ))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            )
            .child(
                Table::builder()
                    .wrapper_test_id("table-sticky-fade")
                    .sticky_header(true)
                    .fading_edge_length(24.0)
                    .children(AnyView::new(
                        TableBody::builder()
                            .children(AnyView::new(
                                TableRow::builder()
                                    .children(AnyView::new(
                                        TableCell::builder()
                                            .children(AnyView::new(Text("Sticky")))
                                            .build(),
                                    ))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            )
            .child(
                TabsRoot::builder()
                    .default_value("p1")
                    .children(AnyView::new(
                        TabList::builder()
                            .test_id("tabs-pill-scroll")
                            .variant(TabListVariant::FloatingPill)
                            .scrollable(true)
                            .class(tw!("gap-3 px-4 justify-center"))
                            .children(AnyView::new(
                                TabTrigger::builder()
                                    .value("p1")
                                    .children(AnyView::new(Text("Pill")))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            )
            .child(
                TabsRoot::builder()
                    .default_value("v1")
                    .orientation(Orientation::Vertical)
                    .children(AnyView::new(
                        TabList::builder()
                            .test_id("tabs-vert-scroll")
                            .scrollable(true)
                            .class(tw!("max-h-[200px]"))
                            .children(AnyView::new(
                                TabTrigger::builder()
                                    .value("v1")
                                    .children(AnyView::new(Text("Vert")))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            )
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let store = surface.store();

    // Scrollable TabList keeps outer chrome frame unmasked (no Scroll) while inner tabs-list owns
    // Scroll (Horizontal, Never, Contain, 20px fade, axis-only left/right scroll_padding, NoWrap).
    let list = store.find_by_test_id("tabs-default-fade").expect("tabs-default-fade");
    let frame = store.parent(list).expect("tabs-list-frame parent");
    assert!(!store.has::<Scroll>(frame), "outer tabs-list-frame chrome must remain unmasked");
    assert!(
        store.try_row::<nativeview_tables::tables::Visual>(frame).unwrap().border_width() > 0.0,
        "outer tabs-list-frame must own the border chrome"
    );
    assert_eq!(
        store.try_row::<nativeview_tables::tables::Visual>(list).map_or(0.0, |v| v.border_width()),
        0.0,
        "inner masked tabs-list viewport must not own outer border"
    );
    let sc = store.try_row::<Scroll>(list).expect("Scroll on scrollable TabList");
    assert_eq!(sc.axes(), ScrollAxes::Horizontal);
    assert_eq!(sc.scrollbars(), Scrollbars::Never);
    assert_eq!(sc.overscroll_behavior_x(), OverscrollBehavior::Contain);
    assert_eq!(sc.fading_edge_length(), 20.0);
    assert_eq!(sc.scroll_padding_left(), 20);
    assert_eq!(sc.scroll_padding_right(), 20);
    assert_eq!(sc.scroll_padding_top(), 0, "horizontal TabList must not set vertical scroll_padding");
    assert_eq!(sc.scroll_padding_bottom(), 0, "horizontal TabList must not set vertical scroll_padding");
    let list_layout = store.try_row::<Layout>(list).expect("Layout on TabList");
    assert_eq!(list_layout.flex_wrap(), FlexWrap::NoWrap);
    assert!(
        nativeview_tables::tables::is_node_rtl(store, list),
        "RTL direction on outer frame must inherit into inner tabs-list"
    );

    // FloatingPill scrollable TabList keeps pill border/shadow on unmasked outer frame AND
    // forwards caller gap/padding/justify overrides onto the inner scrolling viewport.
    let pill_list = store.find_by_test_id("tabs-pill-scroll").expect("tabs-pill-scroll");
    let pill_frame = store.parent(pill_list).expect("pill outer frame");
    assert!(!store.has::<Scroll>(pill_frame));
    assert!(store.try_row::<nativeview_tables::tables::Visual>(pill_frame).unwrap().border_width() > 0.0);
    assert_eq!(store.try_row::<Scroll>(pill_list).unwrap().fading_edge_length(), 20.0);
    let pill_inner_layout = store.try_row::<Layout>(pill_list).unwrap();
    assert_eq!(pill_inner_layout.column_gap(), nativeview_store::Length::points(12.0));
    assert_eq!(pill_inner_layout.padding_left(), nativeview_store::Length::points(16.0));
    assert_eq!(
        pill_inner_layout.justify_content(),
        nativeview_tables::tables::JustifyContent::Center
    );
    // Explicit local RTL direction is mirrored onto inner tabs-list directly (for gliding indicators).
    assert_eq!(list_layout.direction(), nativeview_tables::tables::Direction::Rtl);

    // Vertical scrollable TabList keeps max-h on outer frame and gives inner viewport flex-1/min-h-0/max-h-full.
    let vert_list = store.find_by_test_id("tabs-vert-scroll").expect("tabs-vert-scroll");
    let vert_frame = store.parent(vert_list).expect("vert outer frame");
    assert_eq!(
        store.try_row::<Layout>(vert_frame).unwrap().max_height(),
        nativeview_store::Length::points(200.0)
    );
    let vert_inner_layout = store.try_row::<Layout>(vert_list).unwrap();
    assert_eq!(vert_inner_layout.flex_grow(), 1.0);
    assert_eq!(vert_inner_layout.min_height(), nativeview_store::Length::points(0.0));
    assert_eq!(vert_inner_layout.max_height(), nativeview_store::Length::percent(100.0));

    // Local RTL ArrowLeft advances to "two" without requiring global Locale::RTL.
    let trig = store.find_by_test_id("tab-one").expect("tab-one");
    let trig2 = store.find_by_test_id("tab-two").expect("tab-two");
    assert_eq!(store.try_row::<Layout>(trig).unwrap().flex_shrink(), 0.0);
    assert_eq!(
        store.try_row::<nativeview_tables::tables::Typography>(trig).unwrap().white_space(),
        WhiteSpace::NoWrap
    );
    let mut kbatch = EventBatchBuf::new();
    kbatch.push_key_down(nativeview_abi::KeyEventInput {
        surface: SurfaceId::ROOT,
        node: trig,
        timestamp: TimestampUs(10),
        key: "ArrowLeft",
        code: "ArrowLeft",
        flags: nativeview_abi::EventFlags::EMPTY,
        key_code: 0,
    });
    assert!(surface.dispatch_events(kbatch.as_validated()));
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");
    let store = surface.store();
    assert_eq!(
        store
            .try_row::<nativeview_tables::tables::Accessibility>(trig2)
            .and_then(|a| a.selected()),
        Some(nativeview_tables::tables::AriaTriState::True),
        "ArrowLeft in local RTL TabList must advance selection to the next tab"
    );

    // Custom & zero fading edge lengths.
    let custom = store.find_by_test_id("tabs-custom-fade").expect("tabs-custom-fade");
    assert_eq!(store.try_row::<Scroll>(custom).unwrap().fading_edge_length(), 28.0);
    let zero = store.find_by_test_id("tabs-zero-fade").expect("tabs-zero-fade");
    assert_eq!(store.try_row::<Scroll>(zero).unwrap().fading_edge_length(), 0.0);
    assert_eq!(store.try_row::<Scroll>(zero).unwrap().scroll_padding_left(), 0);

    // ScrollArea accepts `class:` cleanly while keeping relative positioning.
    let sa = store.find_by_test_id("scroll-area-class").expect("scroll-area-class");
    let sa_layout = store.try_row::<Layout>(sa).expect("Layout on ScrollArea");
    assert_eq!(sa_layout.height(), nativeview_store::Length::points(180.0));
    assert_eq!(sa_layout.position(), nativeview_tables::tables::Position::Relative);

    // Scrollable Breadcrumb list child gets Scroll row with 20px fade, axis-only scroll_padding,
    // NoWrap, and 4px (px-1) horizontal padding for focus-ring clearance.
    let crumb_root = store.find_by_test_id("crumb-scroll").expect("crumb-scroll");
    let crumb_list = store.children(crumb_root)[0];
    let crumb_sc = store.try_row::<Scroll>(crumb_list).expect("Scroll on scrollable Breadcrumb list");
    assert_eq!(crumb_sc.axes(), ScrollAxes::Horizontal);
    assert_eq!(crumb_sc.scrollbars(), Scrollbars::Never);
    assert_eq!(crumb_sc.overscroll_behavior_x(), OverscrollBehavior::Contain);
    assert_eq!(crumb_sc.fading_edge_length(), 20.0);
    assert_eq!(crumb_sc.scroll_padding_left(), 20);
    assert_eq!(crumb_sc.scroll_padding_right(), 20);
    assert_eq!(crumb_sc.scroll_padding_top(), 0);
    assert_eq!(crumb_sc.scroll_padding_bottom(), 0);
    let crumb_layout = store.try_row::<Layout>(crumb_list).unwrap();
    assert_eq!(crumb_layout.flex_wrap(), FlexWrap::NoWrap);
    assert_eq!(crumb_layout.padding_left(), nativeview_store::Length::points(4.0));
    assert_eq!(crumb_layout.padding_right(), nativeview_store::Length::points(4.0));

    // Table keeps outer table-wrapper chrome unmasked and puts fading_edge_length on inner table-scroll.
    let tbl_wrap = store.find_by_test_id("table-fade-wrap").expect("table-fade-wrap");
    assert!(!store.has::<Scroll>(tbl_wrap), "outer table-wrapper must stay unmasked");
    let tbl_scroll = store.children(tbl_wrap)[0];
    let tbl_sc = store.try_row::<Scroll>(tbl_scroll).expect("Scroll on inner table-scroll");
    assert_eq!(tbl_sc.axes(), ScrollAxes::Horizontal);
    assert_eq!(tbl_sc.fading_edge_length(), 24.0);

    // Table with sticky_header=true treats fading_edge_length as a no-op (no Scroll row).
    let sticky_wrap = store.find_by_test_id("table-sticky-fade").expect("table-sticky-fade");
    let sticky_inner = store.children(sticky_wrap)[0];
    assert!(!store.has::<Scroll>(sticky_wrap));
    assert!(!store.has::<Scroll>(sticky_inner), "sticky_header=true must not attach Scroll");
}
