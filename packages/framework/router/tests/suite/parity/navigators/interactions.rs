use super::*;
use InteractionEvent::*;
use nativeview_abi::{EventFlags, KeyEventInput, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE};
use nativeview_tables::tables::{Interaction, Transform};

const PAGER: &str = "nv-tab-pager";
const DRAWER: &str = "nv-drawer";

fn sample(
    s: &mut ReactiveSurface,
    name: &str,
    kind: InteractionEvent,
    x: f32,
    buttons: u16,
    flags: EventFlags,
    id: u32,
) {
    let mut b = EventBatchBuf::new();
    b.push_pointer(PointerEventInput {
        pointer_id: id,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags,
        buttons,
        ..PointerEventInput::at(SID, mounted_node(s, name), TimestampUs(10), kind, x, 10.)
    });
    s.dispatch_events(b.as_validated());
}

fn drawer_view() -> (ReactiveSurface, DrawerController) {
    let slot = Rc::new(Cell::new(None));
    let out = slot.clone();
    let mut s = ReactiveSurface::new(SID, move || {
        DrawerNavigator::new(
            Text("Panel"),
            LazyChildren::new(move || {
                out.set(try_use_drawer());
                Node::new()
                    .test_id("control")
                    .with(nativeview_view::table_fn(|tx, id| {
                        tx.edit::<Interaction>(id).focusable(true);
                    }))
                    .on_pointer(PointerDown, |cx| {
                        cx.set_pointer_capture(cx.current_target());
                    })
            }),
        )
        .drawer_width_px(250.)
        .permanent_breakpoint_px(700.)
        .reduced_motion(true)
    });
    s.reconcile(FrameId(1));
    layout(&mut s, DRAWER, 400.);
    s.reconcile(FrameId(2));
    (s, slot.get().expect("drawer mounted"))
}

#[test]
fn lost_capture_cancel_all_and_missing_button_release_unstick_dragging() {
    for end in [LostPointerCapture, PointerCancel, PointerMove] {
        let (mut s, d) = drawer_view();
        let e = EventFlags::EMPTY;
        sample(&mut s, DRAWER, PointerDown, 5., 1, e, 1);
        sample(&mut s, DRAWER, PointerMove, 130., 1, e, 1);
        assert_eq!(s.run_in_runtime(|| d.progress()), 0.5);
        let id = if end == PointerCancel {
            NV_POINTER_ID_ALL
        } else {
            1
        };
        sample(&mut s, DRAWER, end, 130., 0, e, id);
        assert_eq!(s.run_in_runtime(|| d.progress()), 0., "{end:?}");
        sample(&mut s, DRAWER, PointerDown, 5., 1, e, 2);
        sample(&mut s, DRAWER, PointerMove, 130., 1, e, 2);
        sample(&mut s, DRAWER, PointerUp, 130., 0, e, 2);
        assert!(s.run_in_runtime(|| d.is_open()));
    }
}

#[test]
fn secondary_buttons_and_descendant_captures_do_not_arm_the_drawer() {
    for (name, flags) in [
        (DRAWER, EventFlags::EMPTY.with_pointer_button(2)),
        ("control", EventFlags::CAPTURE),
        ("control", EventFlags::EMPTY),
    ] {
        let (mut s, d) = drawer_view();
        sample(&mut s, name, PointerDown, 5., 1, flags, 4);
        sample(&mut s, DRAWER, PointerMove, 150., 1, EventFlags::EMPTY, 4);
        assert_eq!(s.run_in_runtime(|| d.progress()), 0., "{name}");
    }
}

#[test]
fn reused_pointer_ids_restart_and_non_primary_release_does_not_commit() {
    let (mut s, d) = drawer_view();
    let e = EventFlags::EMPTY;
    sample(&mut s, DRAWER, PointerDown, 5., 1, e, 1);
    sample(&mut s, DRAWER, PointerMove, 105., 1, e, 1);
    sample(&mut s, DRAWER, PointerDown, 20., 1, e, 1);
    sample(&mut s, DRAWER, PointerMove, 145., 1, e, 1);
    assert_eq!(s.run_in_runtime(|| d.progress()), 0.5);
    sample(
        &mut s,
        DRAWER,
        PointerUp,
        145.,
        1,
        e.with_pointer_button(2),
        1,
    );
    assert!(!s.run_in_runtime(|| d.is_open()));
}

#[test]
fn drawer_ignores_wrong_direction_before_capture() {
    let (mut s, d) = drawer_view();
    for (from, away, back) in [(20., 1., 200.), (100., 180., 1.)] {
        let open = s.run_in_runtime(|| d.is_open());
        pointer(&mut s, DRAWER, PointerDown, from, 1);
        pointer(&mut s, DRAWER, PointerMove, away, 200_001);
        pointer(&mut s, DRAWER, PointerMove, back, 400_001);
        pointer(&mut s, DRAWER, PointerUp, back, 500_001);
        assert_eq!(s.run_in_runtime(|| d.is_open()), open);
        s.run_in_runtime(|| d.open());
    }
}

#[test]
fn only_an_open_drawer_contributes_a_close_key_listener() {
    let (mut s, d) = drawer_view();
    let listening = |s: &ReactiveSurface| {
        s.store().live_nodes().any(|id| {
            s.store()
                .try_row::<Interaction>(id)
                .is_some_and(|r| r.listeners().contains(KeyDown))
        })
    };
    assert!(!listening(&s));
    let main = mounted_node(&s, "nv-drawer-content");
    assert!(!nativeview_engine::is_focusable_self(s.store(), main), "it hears of the focus and takes none");
    s.run_in_runtime(|| d.open());
    s.reconcile(FrameId(3));
    assert!(listening(&s));
    layout(&mut s, DRAWER, 900.);
    s.reconcile(FrameId(4));
    assert!(!listening(&s));
    let content = mounted_node(&s, "nv-drawer-content");
    assert_eq!(
        s.store()
            .try_row::<Transform>(content)
            .map_or(0., |t| t.translate_x()),
        0.
    );
}

#[test]
fn guarded_drawer_precedes_the_host_stack_on_global_back() {
    let slot = Rc::new(Cell::new(None));
    let out = slot.clone();
    let pending = Rc::new(RefCell::new(None));
    let ask = pending.clone();
    let mut s = ReactiveSurface::new(SID, move || {
        RouterProvider::new(Page::Feed, |_| Text("main")).child(
            DrawerNavigator::new(
                LazyChildren::new(move || {
                    let ask = ask.clone();
                    use_leave_guard(|| true, move |a| *ask.borrow_mut() = Some(a));
                    Text("edits")
                }),
                LazyChildren::new(move || {
                    out.set(Some((use_router::<Page>(), try_use_drawer().unwrap())));
                    Outlet::new()
                }),
            )
            .reduced_motion(true),
        )
    });
    s.reconcile(FrameId(1));
    let (nav, d) = slot.get().unwrap();
    s.run_in_runtime(|| nav.push(Page::Detail).unwrap());
    s.reconcile(FrameId(2));
    s.run_in_runtime(|| d.open());
    s.reconcile(FrameId(3));
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput::new(
        SID,
        nativeview_abi::NodeId::ROOT,
        TimestampUs(15),
        nativeview_abi::CLOSE_KEY_GO_BACK,
    ));
    s.dispatch_events(batch.as_validated());
    assert_eq!(s.run_in_runtime(|| nav.current_route()), Page::Detail);
    assert!(s.run_in_runtime(|| d.is_open()));
    let answer = pending.borrow_mut().take().unwrap();
    assert!(s.run_in_runtime(|| answer.proceed()));
    assert!(!s.run_in_runtime(|| d.is_open()));
}

fn shifted(s: &mut ReactiveSurface, name: &str, key: &str) {
    let mut batch = EventBatchBuf::new();
    let mut event = KeyEventInput::new(SID, mounted_node(s, name), TimestampUs(10), key);
    event.flags = EventFlags::MOD_SHIFT;
    batch.push_key_down(event);
    s.dispatch_events(batch.as_validated());
}

fn pager_view() -> (ReactiveSurface, TabNavigator<i32, Page>, TabBarController) {
    let slot = Rc::new(Cell::new(None));
    let out = slot.clone();
    let mut s = ReactiveSurface::new(SID, move || {
        Tabs::new(
            vec![
                TabSpec::new(0, "feed", Page::Feed),
                TabSpec::new(1, "inbox", Page::Inbox),
                TabSpec::new(2, "detail", Page::Detail),
            ],
            0,
            move |r| {
                out.set(Some((
                    use_tab_navigator::<i32, Page>(),
                    try_use_tab_bar().expect("pager provides tab bar"),
                )));
                Node::new().test_id(r.to_path()).with(
                    nativeview_view::ScrollProps::new()
                        .axes(nativeview_tables::tables::ScrollAxes::Vertical),
                )
            },
        )
        .child(
            TopTabNavigator::<i32, Page>::new()
                .adaptation(TabBarAdaptation::SidebarAdaptable {
                    breakpoint_px: 700.,
                })
                .tab_view_bottom_accessory(Text("Player"))
                .swipeable(true),
        )
    });
    s.reconcile(FrameId(1));
    layout(&mut s, PAGER, 400.);
    s.reconcile(FrameId(2));
    let (nav, bar) = slot.get().expect("pager mounted");
    (s, nav, bar)
}

#[test]
fn rapid_retargeting_and_sidebar_changes_never_slide_past_the_neighbor() {
    let (mut s, nav, bar) = pager_view();
    for i in [1, 2] {
        s.run_in_runtime(|| nav.select_tab(i).unwrap());
        s.reconcile(FrameId(3 + i as u64));
    }
    assert_eq!(s.run_in_runtime(|| bar.progress()), 2.);
    assert_eq!(page_translation(&s, "/detail"), 0.);
    layout(&mut s, "nv-tabs", 850.);
    s.reconcile(FrameId(6));
    assert_eq!(
        s.run_in_runtime(|| bar.accessory()),
        TabBarAccessory::Hidden
    );
    assert_eq!(role(&s, "nv-tab-list"), Some(AriaRole::TabList));
    s.run_in_runtime(|| nav.select_tab(1).unwrap());
    s.reconcile(FrameId(7));
    assert_eq!(s.run_in_runtime(|| bar.progress()), 1.);
    assert_eq!(page_translation(&s, "/inbox"), 0.);
    layout(&mut s, "nv-tabs", 400.);
    s.reconcile(FrameId(8));
    assert_eq!(
        s.run_in_runtime(|| bar.accessory()),
        TabBarAccessory::Expanded
    );
}

#[test]
fn returning_by_gesture_never_replays_a_keyboard_focus_request() {
    let (mut s, nav, _) = pager_view();
    shifted(&mut s, "nv-tab-0", "End");
    assert_eq!(s.run_in_runtime(|| nav.active_tab()), 0);
    key(&mut s, "nv-tab-0", "ArrowRight");
    s.reconcile(FrameId(3));
    let tab = mounted_node(&s, "nv-tab-1");
    let token = |s: &ReactiveSurface| {
        s.store()
            .try_row::<Interaction>(tab)
            .expect("tab")
            .focus_request()
    };
    let requested = token(&s);
    assert_ne!(
        requested,
        nativeview_tables::tables::FocusRequestToken::None
    );
    s.run_in_runtime(|| nav.select_tab(0).unwrap());
    s.reconcile(FrameId(4));
    for (event, x, ts) in [
        (PointerDown, 300., 1),
        (PointerMove, 100., 500_001),
        (PointerUp, 100., 600_001),
    ] {
        pointer(&mut s, PAGER, event, x, ts);
    }
    s.reconcile(FrameId(5));
    assert_eq!(s.run_in_runtime(|| nav.active_tab()), 1);
    assert_eq!(token(&s), requested);
}

/// A swipe across a page goes to the next tab with a bar at the top, and does nothing with one at the bottom. An app can
/// say otherwise, and a tap on a tab always works.
#[test]
fn a_swipe_goes_to_the_next_tab_where_people_expect_it() {
    for (is_bottom, says, goes_on) in
        [(false, None, true), (true, None, false), (true, Some(true), true), (false, Some(false), false)]
    {
        let slot = Rc::new(Cell::new(None));
        let out = slot.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let tabs = vec![TabSpec::new(0, "feed", Page::Feed), TabSpec::new(1, "inbox", Page::Inbox)];
            let bar = TopTabNavigator::<i32, Page>::new();
            let bar = if is_bottom { bar.bottom() } else { bar };
            let bar = if let Some(says) = says { bar.swipeable(says) } else { bar };
            Tabs::new(tabs, 0, move |_| {
                out.set(Some(use_tab_navigator::<i32, Page>()));
                Node::new()
            })
            .child(bar)
        });
        s.reconcile(FrameId(1));
        layout(&mut s, PAGER, 400.);
        s.reconcile(FrameId(2));
        let nav = slot.get().expect("a page");
        for (event, x, ts) in [(PointerDown, 300., 1), (PointerMove, 100., 500_001), (PointerUp, 100., 600_001)] {
            pointer(&mut s, PAGER, event, x, ts);
        }
        s.reconcile(FrameId(3));
        assert_eq!(s.run_in_runtime(|| nav.active_tab()), i32::from(goes_on), "{is_bottom} {says:?}");
        s.run_in_runtime(|| nav.select_tab(1).unwrap());
        s.reconcile(FrameId(4));
        assert_eq!(s.run_in_runtime(|| nav.active_tab()), 1);
    }
}

#[test]
fn drawer_close_restores_its_opener_and_ignores_modified_escape() {
    let (mut s, d) = drawer_view();
    let control = mounted_node(&s, "control");
    let mut b = EventBatchBuf::new();
    b.push_focus(SID, control, TimestampUs(10));
    s.dispatch_events(b.as_validated());
    s.run_in_runtime(|| d.open());
    s.reconcile(FrameId(3));
    shifted(&mut s, "nv-drawer-panel", "Escape");
    assert!(s.run_in_runtime(|| d.is_open()));
    key(&mut s, "nv-drawer-panel", "Escape");
    s.reconcile(FrameId(4));
    assert!(!s.run_in_runtime(|| d.is_open()));
    assert_ne!(
        s.store()
            .try_row::<Interaction>(control)
            .unwrap()
            .focus_request(),
        nativeview_tables::tables::FocusRequestToken::None
    );
}

#[test]
fn restored_offsets_short_lists_bounce_and_viewport_clamps_do_not_toggle_chrome() {
    let (mut s, _, bar) = pager_view();
    let node = mounted_node(&s, "/feed");
    let mut frame = 3;
    let mut send = |y: f32, content_height: f32, height: f32| {
        let mut b = EventBatchBuf::new();
        b.push_layout(LayoutEventInput {
            surface: SID,
            node,
            timestamp: TimestampUs(frame),
            x: 0.,
            y: 0.,
            width: 400.,
            height,
        });
        b.push_scroll(nativeview_abi::ScrollEventInput {
            surface: SID,
            node,
            timestamp: TimestampUs(frame),
            x: 0.,
            y,
            content_height,
            content_width: 400.,
        });
        s.dispatch_events(b.as_validated());
        s.reconcile(FrameId(frame));
        frame += 1;
        s.run_in_runtime(|| bar.accessory())
    };
    use TabBarAccessory::*;
    assert_eq!(send(280., 300., 400.), Expanded);
    assert_eq!(send(580., 1000., 400.), Expanded);
    assert_eq!(send(632., 1000., 400.), Minimized);
    assert_eq!(send(600., 1000., 400.), Minimized);
    assert_eq!(send(576., 1000., 424.), Minimized);
    assert_eq!(send(558., 1000., 424.), Expanded);
    assert_eq!(send(-120., 1000., 424.), Expanded);
    assert_eq!(send(0., 1000., 424.), Expanded);
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Presented(RoutePresentation);
impl Routable for Presented {
    fn parse_path(_: &str, _: &QueryParams) -> Option<Self> {
        None
    }
    fn to_path(&self) -> String {
        format!("/{:?}", self.0)
    }
    fn presentation(&self) -> RoutePresentation {
        self.0
    }
}

#[test]
fn sheet_drawer_and_wide_split_keep_the_pager_stationary() {
    for (presentation, width) in [
        (RoutePresentation::Sheet, 400.),
        (RoutePresentation::Drawer, 400.),
        (RoutePresentation::Split, 900.),
    ] {
        let slot = Rc::new(Cell::new(None));
        let out = slot.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            Tabs::new(
                vec![
                    TabSpec::new(0, "home", Presented(RoutePresentation::Push)),
                    TabSpec::new(1, "away", Presented(RoutePresentation::Push)),
                ],
                0,
                move |_| {
                    out.set(Some((
                        use_tab_navigator::<i32, Presented>(),
                        try_use_tab_bar().expect("pager provides tab bar"),
                    )));
                    Text("screen")
                },
            )
            .child(TopTabNavigator::<i32, Presented>::new())
        });
        s.reconcile(FrameId(1));
        layout(&mut s, PAGER, width);
        let (nav, bar) = slot.get().unwrap();
        s.run_in_runtime(|| nav.push(Presented(presentation)).unwrap());
        s.reconcile(FrameId(2));
        pointer(&mut s, PAGER, PointerDown, width - 50., 2);
        pointer(&mut s, PAGER, PointerMove, 100., 300_002);
        assert_eq!(s.run_in_runtime(|| bar.progress()), 0., "{presentation:?}");
        pointer(&mut s, PAGER, PointerUp, 100., 400_002);
        assert_eq!(s.run_in_runtime(|| nav.active_tab()), 0);
    }
}

#[test]
fn detached_gesture_and_keyboard_events_after_disposal_are_inert() {
    let (mut s, _, bar) = pager_view();
    let mut b = EventBatchBuf::new();
    let target = mounted_node(&s, PAGER);
    for kind in [
        PointerDown,
        PointerMove,
        PointerUp,
        LostPointerCapture,
        PointerCancel,
    ] {
        b.push_pointer(PointerEventInput::at(
            SID,
            target,
            TimestampUs(20),
            kind,
            45.,
            0.,
        ));
    }
    b.push_key_down(KeyEventInput::new(
        SID,
        mounted_node(&s, "nv-tab-0"),
        TimestampUs(21),
        "End",
    ));
    // Simulate host events queued before teardown, while listener rows are still present.
    s.run_in_runtime(|| nativeview_reactive::dispose_scope(nativeview_reactive::ScopeId::ROOT));
    s.dispatch_events(b.as_validated());
    bar.scroll_by(100.);
    assert_eq!(bar.progress(), 0.);
    assert_eq!(bar.accessory(), TabBarAccessory::Hidden);
}

#[test]
fn transfer_from_implicit_touch_capture_does_not_cancel_the_new_owner() {
    let (mut surface, drawer) = drawer_view();
    let sample_touch = |s: &mut ReactiveSurface, name: &str, event, x| {
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            pointer_type: nativeview_abi::NV_POINTER_TYPE_TOUCH,
            primary: true,
            pointer_id: 3,
            buttons: u16::from(event != PointerUp),
            ..PointerEventInput::at(SID, mounted_node(s, name), TimestampUs(10), event, x, 10.)
        });
        s.dispatch_events(batch.as_validated());
    };
    sample_touch(&mut surface, DRAWER, PointerDown, 5.);
    sample_touch(&mut surface, DRAWER, PointerMove, 24.);
    sample_touch(&mut surface, "control", LostPointerCapture, 24.);
    sample_touch(&mut surface, DRAWER, GotPointerCapture, 24.);
    sample_touch(&mut surface, DRAWER, PointerMove, 130.);
    assert_eq!(surface.run_in_runtime(|| drawer.progress()), 0.5);
    sample_touch(&mut surface, DRAWER, PointerUp, 130.);
    assert!(surface.run_in_runtime(|| drawer.is_open()));
}

#[test]
fn a_routed_opener_mounted_after_drawer_creation_gets_focus_back() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut s = ReactiveSurface::new(SID, move || {
        DrawerNavigator::new(
            Text("Sidebar"),
            RouterProvider::new(Page::Feed, move |page| {
                let drawer = try_use_drawer().expect("drawer");
                out.set(Some((use_router::<Page>(), drawer)));
                Node::new()
                    .test_id(page.to_path())
                    .with(nativeview_view::table_fn(|tx, node| {
                        tx.edit::<Interaction>(node)
                            .focusable(true)
                            .tab_index(Some(0));
                    }))
                    .on_press(move |_| {
                        drawer.open();
                    })
            }),
        )
        .reduced_motion(true)
    });
    s.reconcile(FrameId(1));
    let (nav, d) = handle.get().unwrap();
    s.run_in_runtime(|| nav.push(Page::Detail).unwrap());
    s.reconcile(FrameId(2));
    let opener = mounted_node(&s, "/detail");
    let mut batch = EventBatchBuf::new();
    batch.push_focus(SID, opener, TimestampUs(10));
    batch.push_press(SID, opener, TimestampUs(11), 5., 5.);
    s.dispatch_events(batch.as_validated());
    s.reconcile(FrameId(3));
    assert!(s.run_in_runtime(|| d.is_open()));
    assert!(s.run_in_runtime(|| d.close()));
    s.reconcile(FrameId(4));
    assert_ne!(
        s.store()
            .try_row::<Interaction>(opener)
            .unwrap()
            .focus_request(),
        nativeview_tables::tables::FocusRequestToken::None
    );
}

#[test]
fn global_back_dismisses_router_modal_before_open_drawer_in_either_mount_order() {
    for modal_first in [true, false] {
        let slots = Rc::new(Cell::new(None));
        let out = slots.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            RouterProvider::new(Page::Feed, |_| Text("Home"))
                .with_modal(|_| Text("Confirm"))
                .child((
                    DrawerNavigator::new(
                        Text("Panel"),
                        LazyChildren::new(move || {
                            out.set(Some((use_router::<Page>(), try_use_drawer().unwrap())));
                            Outlet::new()
                        }),
                    )
                    .reduced_motion(true),
                    ModalHost::new(),
                ))
        });
        s.reconcile(FrameId(1));
        let (nav, d) = slots.get().unwrap();
        for (frame, modal) in [(2, modal_first), (3, !modal_first)] {
            s.run_in_runtime(|| {
                if modal {
                    nav.open_modal(Page::Detail).unwrap();
                } else {
                    assert!(d.open());
                }
            });
            s.reconcile(FrameId(frame));
        }
        let mut b = EventBatchBuf::new();
        b.push_key_down(KeyEventInput::new(
            SID,
            nativeview_abi::NodeId::ROOT,
            TimestampUs(20),
            nativeview_abi::CLOSE_KEY_GO_BACK,
        ));
        s.dispatch_events(b.as_validated());
        s.reconcile(FrameId(4));
        assert!(!s.run_in_runtime(|| nav.has_modal()));
        assert!(s.run_in_runtime(|| d.is_open()));
        s.dispatch_events(b.as_validated());
        s.reconcile(FrameId(5));
        assert!(!s.run_in_runtime(|| d.is_open()));
    }
}

#[test]
fn permanent_trailing_and_rtl_leading_panels_use_layout_position() {
    for (edge, rtl) in [(DrawerEdge::Trailing, false), (DrawerEdge::Leading, true)] {
        let mut s = ReactiveSurface::new(SID, move || {
            DrawerNavigator::new(Text("Panel"), Text("Page"))
                .edge(edge)
                .rtl(rtl)
                .drawer_type(DrawerType::Permanent)
                .drawer_width_px(260.)
        });
        s.reconcile(FrameId(1));
        layout(&mut s, DRAWER, 920.);
        s.reconcile(FrameId(2));
        let panel = mounted_node(&s, "nv-drawer-panel");
        assert_eq!(
            s.store()
                .try_row::<Transform>(panel)
                .map_or(0., |t| t.translate_x()),
            0.
        );
    }
}
