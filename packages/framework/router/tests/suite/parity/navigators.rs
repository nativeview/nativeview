use crate::{mounted_node, page_translation};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput, SurfaceId,
    TimestampUs,
};
use nativeview_router::prelude::*;
use nativeview_tables::{
    TestIdExt,
    tables::{Accessibility, AriaRole},
};
use nativeview_view::{LazyChildren, Node, ReactiveSurface, Text};

const SID: SurfaceId = SurfaceId::new(84, 0);

#[test]
fn badges_keep_the_exact_count_for_accessibility() {
    assert_eq!(TabBadge::None.label(), None);
    for badge in [
        TabBadge::Count(0),
        TabBadge::Text("".into()),
        TabBadge::Text("  ".into()),
    ] {
        assert_eq!(badge.label(), None);
        assert_eq!(badge.description(), None);
    }
    assert_eq!(TabBadge::Count(99).label().as_deref(), Some("99"));
    assert_eq!(TabBadge::Count(100).label().as_deref(), Some("99+"));
    assert_eq!(
        TabBadge::Count(u32::MAX).description().as_deref(),
        Some("4294967295")
    );
    assert_eq!(TabBadge::Dot.description().as_deref(), Some("New activity"));
    assert_eq!(
        TabBadge::Text("Beta".into()).description().as_deref(),
        Some("Beta")
    );
}

#[test]
fn directional_scroll_hysteresis_survives_jitter_keyboard_and_sidebar_changes() {
    use TabBarAccessory::*;
    let mut scroll = TabBarScroll::default();
    let down = TabBarMinimizeBehavior::OnScrollDown;
    for _ in 0..100 {
        scroll.scroll_by(1.);
        scroll.scroll_by(-1.);
    }
    assert_eq!(scroll.accessory(down, false), Expanded);
    scroll.scroll_by(f32::NAN);
    scroll.scroll_by(60.);
    assert_eq!(scroll.accessory(down, false), Minimized);
    scroll.scroll_by(-1.);
    assert_eq!(scroll.accessory(down, false), Minimized);
    assert_eq!(scroll.accessory(down, true), Hidden);
    assert_eq!(
        scroll.accessory(TabBarMinimizeBehavior::Never, false),
        Expanded
    );
    scroll.scroll_by(-60.);
    assert_eq!(scroll.accessory(down, false), Expanded);
    let responsive = TabBarAdaptation::SidebarAdaptable {
        breakpoint_px: 720.,
    };
    assert!(!responsive.is_sidebar(719.9));
    assert!(responsive.is_sidebar(720.));
    assert!(!responsive.is_sidebar(f32::NAN));
}

#[test]
fn drawer_geometry_mirrors_and_resolves_permanent_at_the_breakpoint() {
    for kind in [
        DrawerType::Front,
        DrawerType::Back,
        DrawerType::Slide,
        DrawerType::Permanent,
    ] {
        let config = DrawerConfig {
            drawer_type: kind,
            drawer_width_px: 300.,
            permanent_breakpoint_px: Some(700.),
            ..Default::default()
        };
        let narrow = config.geometry(420., 0.5, false);
        let wide = config.geometry(700., 0., false);
        assert_eq!(wide.kind, DrawerType::Permanent);
        assert_eq!(wide.scrim_alpha, 0.);
        assert_eq!(wide.content_width, 400.);
        assert_eq!(
            narrow.kind,
            if kind == DrawerType::Permanent {
                DrawerType::Front
            } else {
                kind
            }
        );
        assert_eq!(
            narrow.panel_x,
            if kind == DrawerType::Back { 0. } else { -150. }
        );
        assert_eq!(
            narrow.content_x,
            if matches!(kind, DrawerType::Back | DrawerType::Slide) {
                150.
            } else {
                0.
            }
        );
        assert!(narrow.scrim_alpha > 0.);
        let trailing = DrawerConfig {
            edge: DrawerEdge::Trailing,
            ..config
        };
        assert_eq!(
            config.geometry(420., 0.5, true),
            trailing.geometry(420., 0.5, false)
        );
        assert_eq!(narrow, trailing.geometry(420., 0.5, true));
        assert_eq!(config.geometry(f32::NAN, f32::INFINITY, false).width, 0.);
    }
}

fn layout(surface: &mut ReactiveSurface, name: &str, width: f32) {
    let node = mounted_node(surface, name);
    let mut batch = EventBatchBuf::new();
    batch.push_layout(LayoutEventInput {
        surface: SID,
        node,
        timestamp: TimestampUs(1),
        x: 0.,
        y: 0.,
        width,
        height: 600.,
    });
    surface.dispatch_events(batch.as_validated());
}

fn key(surface: &mut ReactiveSurface, name: &str, key: &str) {
    let node = mounted_node(surface, name);
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput::new(
        SID,
        node,
        TimestampUs(1),
        key,
    ));
    surface.dispatch_events(batch.as_validated());
}

fn pointer(surface: &mut ReactiveSurface, name: &str, event: InteractionEvent, x: f32, us: u64) {
    let node = mounted_node(surface, name);
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(PointerEventInput::at(
        SID,
        node,
        TimestampUs(us),
        event,
        x,
        20.,
    ));
    surface.dispatch_events(batch.as_validated());
}

fn role(surface: &ReactiveSurface, name: &str) -> Option<AriaRole> {
    let node = mounted_node(surface, name);
    surface.store().try_row::<Accessibility>(node)?.role()
}

fn assert_horizontal_touch(surface: &ReactiveSurface, name: &str, horizontal: bool) {
    use nativeview_tables::{TouchAction, tables::Interaction};
    let node = mounted_node(surface, name);
    let touch = surface
        .store()
        .try_row::<Interaction>(node)
        .expect("gesture listener")
        .touch_action();
    assert_eq!(touch.pan_axes(), (!horizontal, true));
    assert!(touch.contains(TouchAction::PINCH_ZOOM));
}

fn assert_selected(surface: &ReactiveSurface, name: &str) {
    use nativeview_tables::tables::{AriaRelations, AriaTriState, DebugId, Interaction};
    let store = surface.store();
    let tab = mounted_node(surface, name);
    let panel = mounted_node(surface, "nv-tab-panel");
    let a11y = store
        .try_row::<Accessibility>(tab)
        .expect("tab accessibility");
    let relations = store
        .resource::<AriaRelations>(a11y.relations())
        .expect("tab relations");
    assert_eq!(a11y.selected(), Some(AriaTriState::True));
    assert_eq!(
        store
            .try_row::<Interaction>(tab)
            .expect("tab interaction")
            .tab_index(),
        Some(0)
    );
    assert_eq!(
        relations.controls(),
        store.try_row::<DebugId>(panel).expect("panel ID").id()
    );
    let panel_aria = store
        .try_row::<Accessibility>(panel)
        .expect("panel accessibility");
    assert_eq!(
        store
            .resource::<AriaRelations>(panel_aria.relations())
            .expect("panel relations")
            .labelled_by(),
        store.try_row::<DebugId>(tab).expect("tab ID").id()
    );
}

define_routes! {
    enum Page {
        #[route("/feed", title = "Feed")]
        Feed,
        #[route("/inbox", title = "Inbox")]
        Inbox,
        #[route("/detail", title = "Detail")]
        Detail,
    }
}

#[test]
fn tabs_reveal_the_actual_retained_neighbor_and_reselect_only_on_activation() {
    let capture = Rc::new(Cell::new(None));
    let out = capture.clone();
    let repeats = Rc::new(Cell::new(0));
    let count = repeats.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        Tabs::new(
            vec![
                TabSpec::new(0, "feed", Page::Feed),
                TabSpec::new(1, "inbox", Page::Inbox).badge(TabBadge::Count(120)),
            ],
            0,
            move |page| {
                out.set(Some((
                    use_tab_navigator::<i32, Page>(),
                    try_use_tab_bar().unwrap(),
                )));
                let count = count.clone();
                use_tab_reselect(move || count.set(count.get() + 1));
                Node::new().test_id(page.to_path())
            },
        )
        .child(TopTabNavigator::<i32, Page>::new().adaptation(
            TabBarAdaptation::SidebarAdaptable {
                breakpoint_px: 700.,
            },
        ))
    });
    surface.reconcile(FrameId(1));
    let (nav, bar) = capture.get().unwrap();
    assert_eq!(role(&surface, "nv-tab-list"), Some(AriaRole::TabList));
    assert_eq!(role(&surface, "nv-tab-0"), Some(AriaRole::Tab));
    assert_eq!(role(&surface, "nv-tab-panel"), Some(AriaRole::TabPanel));
    assert_selected(&surface, "nv-tab-0");
    assert_horizontal_touch(&surface, "nv-tab-pager", true);
    assert!(surface.store().find_by_test_id("/inbox").is_none());
    layout(&mut surface, "nv-tab-pager", 400.);
    pointer(
        &mut surface,
        "nv-tab-pager",
        InteractionEvent::PointerDown,
        300.,
        100,
    );
    pointer(
        &mut surface,
        "nv-tab-pager",
        InteractionEvent::PointerMove,
        100.,
        500_100,
    );
    surface.reconcile(FrameId(2));
    assert_eq!(surface.run_in_runtime(|| bar.progress()), 0.5);
    assert_eq!(surface.run_in_runtime(|| nav.active_tab()), 0);
    assert_eq!(page_translation(&surface, "/feed"), -200.);
    assert_eq!(page_translation(&surface, "/inbox"), 200.);
    let inbox = surface.store().find_by_test_id("/inbox").unwrap();
    pointer(
        &mut surface,
        "nv-tab-pager",
        InteractionEvent::PointerUp,
        100.,
        600_100,
    );
    surface.reconcile(FrameId(3));
    assert_eq!(surface.run_in_runtime(|| nav.active_tab()), 1);
    assert_selected(&surface, "nv-tab-1");
    assert_eq!(surface.store().find_by_test_id("/inbox"), Some(inbox));
    surface.run_in_runtime(|| nav.push(Page::Detail).unwrap());
    surface.reconcile(FrameId(4));
    let detail = surface.store().find_by_test_id("/detail").unwrap();
    layout(&mut surface, "nv-tabs", 850.);
    surface.reconcile(FrameId(5));
    assert!(surface.run_in_runtime(|| bar.is_sidebar()));
    assert_horizontal_touch(&surface, "nv-tab-pager", false);
    assert_eq!(surface.store().find_by_test_id("/detail"), Some(detail));
    key(&mut surface, "nv-tab-1", "Home");
    surface.reconcile(FrameId(6));
    assert_eq!(surface.run_in_runtime(|| nav.active_tab()), 0);
    key(&mut surface, "nv-tab-0", "ArrowDown");
    surface.reconcile(FrameId(7));
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), Page::Detail);
    key(&mut surface, "nv-tab-1", "End");
    assert_eq!(repeats.get(), 0);
    key(&mut surface, "nv-tab-1", "Enter");
    surface.reconcile(FrameId(8));
    assert_eq!(repeats.get(), 1);
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), Page::Inbox);
}

#[test]
fn guards_can_defer_drawer_back_and_disposal_invalidates_the_pending_answer() {
    let capture = Rc::new(RefCell::new(None));
    let out = capture.clone();
    let question = Rc::new(RefCell::new(None));
    let ask = question.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        DrawerNavigator::new(
            LazyChildren::new(move || {
                let ask = ask.clone();
                use_leave_guard(|| true, move |a| *ask.borrow_mut() = Some(a));
                Text("Filters")
            }),
            LazyChildren::new(move || {
                *out.borrow_mut() = Some((try_use_drawer().unwrap(), use_navigation_bubbling()));
                Text("Main")
            }),
        )
        .drawer_width_px(300.)
        .permanent_breakpoint_px(700.)
        .reduced_motion(true)
    });
    surface.reconcile(FrameId(1));
    let (drawer, bubble) = capture.borrow().clone().unwrap();
    layout(&mut surface, "nv-drawer", 400.);
    surface.reconcile(FrameId(2));
    assert_eq!(role(&surface, "nv-drawer-panel"), Some(AriaRole::Dialog));
    assert_horizontal_touch(&surface, "nv-drawer", true);
    pointer(
        &mut surface,
        "nv-drawer",
        InteractionEvent::PointerDown,
        4.,
        1,
    );
    pointer(
        &mut surface,
        "nv-drawer",
        InteractionEvent::PointerMove,
        154.,
        500_001,
    );
    surface.reconcile(FrameId(3));
    assert_eq!(surface.run_in_runtime(|| drawer.progress()), 0.5);
    pointer(
        &mut surface,
        "nv-drawer",
        InteractionEvent::PointerUp,
        154.,
        600_001,
    );
    surface.reconcile(FrameId(4));
    assert!(surface.run_in_runtime(|| drawer.is_open()));
    assert_eq!(
        surface.run_in_runtime(|| bubble.go_back()),
        BubbleResult::Held
    );
    assert!(surface.run_in_runtime(|| drawer.is_open()));
    let answer = question.borrow_mut().take().unwrap();
    assert!(surface.run_in_runtime(|| answer.proceed()));
    surface.reconcile(FrameId(5));
    assert!(!surface.run_in_runtime(|| drawer.can_handle_back()));
    layout(&mut surface, "nv-drawer", 700.);
    surface.reconcile(FrameId(6));
    assert_eq!(
        role(&surface, "nv-drawer-panel"),
        Some(AriaRole::Complementary)
    );
    assert_eq!(
        surface.run_in_runtime(|| bubble.go_back()),
        BubbleResult::Unhandled
    );
    assert_horizontal_touch(&surface, "nv-drawer", false);
    layout(&mut surface, "nv-drawer", 390.);
    surface.reconcile(FrameId(7));
    assert!(surface.run_in_runtime(|| drawer.open()));
    surface.reconcile(FrameId(8));
    key(&mut surface, "nv-drawer-panel", "Escape");
    let stale = question.borrow_mut().take().unwrap();
    drop(surface);
    assert!(!stale.proceed());
    assert!(!drawer.open());
    assert!(!drawer.close());
    assert!(!drawer.can_handle_back());
    assert_eq!(bubble.go_back(), BubbleResult::Unhandled);
}

#[test]
fn bottom_accessory_reacts_to_ime_scroll_and_screen_overrides_without_remounting() {
    use nativeview_interop::traits::{
        KeyboardInsetFlags, KeyboardInsets, ReactiveTraitStore, TraitStore,
    };
    let traits = ReactiveTraitStore::new_root(TraitStore::new());
    let root = traits.clone();
    let capture = Rc::new(Cell::new(None));
    let out = capture.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        nativeview_view::TraitProvider::new(
            root,
            Tabs::new(
                vec![
                    TabSpec::new(0, "feed", Page::Feed),
                    TabSpec::new(1, "inbox", Page::Inbox),
                ],
                0,
                move |page| {
                    out.set(try_use_tab_bar());
                    if *page == Page::Feed {
                        use_screen_chrome_static(
                            ScreenChrome::new()
                                .tab_bar_hide_on_keyboard(true)
                                .tab_bar_minimize_behavior(TabBarMinimizeBehavior::OnScrollDown),
                        );
                    }
                    Node::new().test_id(page.to_path()).with(
                        nativeview_view::ScrollProps::new()
                            .axes(nativeview_tables::tables::ScrollAxes::Vertical),
                    )
                },
            )
            .child(
                TopTabNavigator::<i32, Page>::new()
                    .swipe(EdgeSwipeConfig::new().rtl(true).reduced_motion(true))
                    .tab_view_bottom_accessory(Node::new().test_id("player")),
            ),
        )
    });
    surface.reconcile(FrameId(1));
    let bar = capture.get().unwrap();
    let player = surface.store().find_by_test_id("player").unwrap();
    let state = |s: &mut ReactiveSurface| s.run_in_runtime(|| bar.accessory());
    assert_eq!(state(&mut surface), TabBarAccessory::Expanded);
    layout(&mut surface, "/feed", 200.);
    let mut batch = EventBatchBuf::new();
    for y in [250., 310.] {
        batch.push_scroll(nativeview_abi::ScrollEventInput {
            surface: SID,
            node: surface.store().find_by_test_id("/feed").unwrap(),
            timestamp: TimestampUs(15),
            x: 0.,
            y,
            content_width: 200.,
            content_height: 1200.,
        });
    }
    surface.dispatch_events(batch.as_validated());
    surface.reconcile(FrameId(2));
    assert_eq!(state(&mut surface), TabBarAccessory::Minimized);
    surface.run_in_runtime(|| {
        traits.set::<KeyboardInsets>(KeyboardInsets::new(
            245.,
            100,
            KeyboardInsetFlags::VISIBLE.union(KeyboardInsetFlags::OS_ADJUSTS_RESIZE),
        ))
    });
    surface.reconcile(FrameId(3));
    assert_eq!(state(&mut surface), TabBarAccessory::Hidden);
    surface.run_in_runtime(|| {
        traits.set::<KeyboardInsets>(KeyboardInsets::new(0., 0, KeyboardInsetFlags::NONE))
    });
    surface.reconcile(FrameId(4));
    assert_eq!(state(&mut surface), TabBarAccessory::Minimized);
    key(&mut surface, "nv-tab-0", "ArrowLeft");
    surface.reconcile(FrameId(5));
    assert_eq!(surface.run_in_runtime(|| bar.progress()), 1.);
    assert_eq!(state(&mut surface), TabBarAccessory::Expanded);
    assert_eq!(surface.store().find_by_test_id("player"), Some(player));
}

#[test]
fn trailing_drawer_only_opens_at_its_edge_and_back_dismisses_without_popping_a_route() {
    let capture = Rc::new(Cell::new(None));
    let out = capture.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        DrawerNavigator::new(
            Text("Panel"),
            LazyChildren::new(move || {
                out.set(try_use_drawer());
                Text("Main")
            }),
        )
        .edge(DrawerEdge::Trailing)
        .drawer_type(DrawerType::Slide)
        .drawer_width_px(250.)
        .reduced_motion(true)
    });
    surface.reconcile(FrameId(1));
    let drawer = capture.get().unwrap();
    layout(&mut surface, "nv-drawer", 500.);
    surface.reconcile(FrameId(2));
    let swipe = |surface: &mut ReactiveSurface, from, to| {
        pointer(surface, "nv-drawer", InteractionEvent::PointerDown, from, 1);
        pointer(
            surface,
            "nv-drawer",
            InteractionEvent::PointerMove,
            to,
            500_001,
        );
        pointer(
            surface,
            "nv-drawer",
            InteractionEvent::PointerUp,
            to,
            600_001,
        );
    };
    swipe(&mut surface, 370., 100.);
    assert!(!surface.run_in_runtime(|| drawer.is_open()));
    swipe(&mut surface, 496., 280.);
    surface.reconcile(FrameId(3));
    assert!(surface.run_in_runtime(|| drawer.is_open()));
    let panel = surface.store().find_by_test_id("nv-drawer-panel").unwrap();
    assert!(
        surface
            .store()
            .try_row::<Accessibility>(panel)
            .unwrap()
            .modal()
    );
    swipe(&mut surface, 300., 490.);
    surface.reconcile(FrameId(4));
    assert!(!surface.run_in_runtime(|| drawer.is_open()));
    surface.run_in_runtime(|| drawer.open());
    surface.reconcile(FrameId(5));
    key(
        &mut surface,
        "nv-drawer-content",
        nativeview_abi::CLOSE_KEY_GO_BACK,
    );
    surface.reconcile(FrameId(6));
    assert!(!surface.run_in_runtime(|| drawer.is_open()));
}

mod contacts;
mod direction;
mod icons;
mod insets;
mod interactions;

#[test]
fn localized_navigation_announces_badges_and_omits_empty_statuses() {
    let mut surface = ReactiveSurface::new(SID, || {
        DrawerNavigator::new(
            Text("Leseliste"),
            Tabs::new(
                vec![
                    TabSpec::new(0, "feed", Page::Feed).badge(TabBadge::Dot),
                    TabSpec::new(1, "inbox", Page::Inbox).badge(0u32),
                    TabSpec::new(2, "detail", Page::Detail).badge(TabBadge::Text(" ".into())),
                ],
                0,
                |_| Text("Inhalt"),
            )
            .child(
                TopTabNavigator::<i32, Page>::new()
                    .aria_label("Bereiche")
                    .activity_label("Neuigkeiten"),
            ),
        )
        .aria_label("Navigation öffnen")
    });
    surface.reconcile(FrameId(1));
    for (name, expected) in [
        ("nv-tab-list", "Bereiche"),
        ("nv-drawer-panel", "Navigation öffnen"),
        ("nv-tab-0", "Feed, Neuigkeiten"),
        ("nv-tab-1", "Inbox"),
        ("nv-tab-2", "Detail"),
    ] {
        let node = mounted_node(&surface, name);
        assert_eq!(
            surface
                .store()
                .try_row::<Accessibility>(node)
                .unwrap()
                .label(),
            expected
        );
    }
}
mod focus;
