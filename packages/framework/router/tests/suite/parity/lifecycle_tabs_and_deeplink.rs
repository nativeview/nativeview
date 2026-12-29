//! Deliverables 3 & 4 TDD tests: screen lifecycle (`use_is_focused`, `use_focus_effect`,
//! `on_transition_start`, `on_transition_end`), `use_tab_reselect`, `TabHistoryMode::{Replace,
//! PerTabStack, PushAll}`, synthetic deep-link back-stack hydration (`DeepLinkPlan`), and
//! cycle-safe nested navigator bubbling (`Child Stack -> Parent Tab -> Drawer -> Root Modal Stack`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, LayoutEventInput, SurfaceId, TimestampUs};
use nativeview_reactive::{current_scope_id, Signal};
use nativeview_router::prelude::*;
use nativeview_router::{
    hydrate_deep_link_stack, hydrate_deep_link_tabs, DeepLinkHydrationError,
    DeepLinkHydrationLimits, DeepLinkPlan, DeepLinkPlanResolver, DeepLinkSegment, TabHistoryMode,
};
use nativeview_tables::TestIdExt;
use nativeview_view::{LazyChildren, Node, ReactiveSurface, Text};

use super::SharedMem;

const SID: SurfaceId = SurfaceId::new(82, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DemoTab {
    Feed,
    Search,
    Profile,
}

define_routes! {
    enum TabAppRoute {
        #[route("/feed", title = "Feed")]
        Feed,
        #[route("/feed/:id", title = "Post")]
        Post { id: u64 },
        #[route("/search", title = "Search")]
        Search,
        #[route("/search/:id", title = "Result")]
        SearchResult { id: u64 },
        #[route("/profile", title = "Profile")]
        Profile,
        #[route("/modal/confirm", title = "Confirm")]
        ConfirmModal,
    }
}

define_routes! {
    enum RootShellRoute {
        #[route("/", title = "Shell")]
        Shell,
        #[route("/settings", title = "Settings")]
        Settings,
        #[route("/root-modal", title = "Root Modal")]
        RootModal,
    }
}

define_routes! {
    enum InnerChildRoute {
        #[route("/child", title = "Child Root")]
        ChildRoot,
        #[route("/child/:id", title = "Child Detail")]
        ChildDetail { id: u64 },
    }
}

fn tab_for_route(r: &TabAppRoute) -> DemoTab {
    match r {
        TabAppRoute::Feed | TabAppRoute::Post { .. } => DemoTab::Feed,
        TabAppRoute::Search | TabAppRoute::SearchResult { .. } => DemoTab::Search,
        TabAppRoute::Profile | TabAppRoute::ConfirmModal => DemoTab::Profile,
    }
}

#[test]
fn screen_focus_hooks_handle_push_pop_modal_tab_switch_keep_stack_and_unmount() {
    let tabs_slot = Rc::new(Cell::new(None));
    let events: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let feed_focused_sig = Rc::new(Cell::new(None));
    let tc = Rc::clone(&tabs_slot);
    let ec = Rc::clone(&events);
    let fc = Rc::clone(&feed_focused_sig);

    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        let ec = Rc::clone(&ec);
        let fc = Rc::clone(&fc);
        let ec_modal = Rc::clone(&ec);
        Tabs::new(
            vec![
                TabSpec::new(DemoTab::Feed, "feed", TabAppRoute::Feed),
                TabSpec::new(DemoTab::Search, "search", TabAppRoute::Search),
            ],
            DemoTab::Feed,
            move |route| {
                tc.set(Some(use_tab_navigator::<DemoTab, TabAppRoute>()));
                let focused = use_is_focused();
                if *route == TabAppRoute::Feed {
                    fc.set(Some(focused));
                }
                let tag = route.to_path();
                let ev_in = Rc::clone(&ec);
                use_focus_effect(move || {
                    ev_in.borrow_mut().push(format!("focus:{tag}"));
                    let ev_out = Rc::clone(&ev_in);
                    let t2 = tag.clone();
                    move || {
                        ev_out.borrow_mut().push(format!("blur:{t2}"));
                    }
                });
                Text(route.to_path())
            },
        )
        .retention(RetentionPolicy::KeepTabs)
        .with_modal(move |m| {
            let m_focused = use_is_focused();
            assert!(m_focused.peek(), "top modal screen must report is_focused == true");
            let tag = m.to_path();
            let ev_in = Rc::clone(&ec_modal);
            use_focus_effect(move || {
                ev_in.borrow_mut().push(format!("modal-focus:{tag}"));
                let ev_out = Rc::clone(&ev_in);
                let t2 = tag.clone();
                move || {
                    ev_out.borrow_mut().push(format!("modal-blur:{t2}"));
                }
            });
            Text(m.to_path())
        })
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();
    let feed_focused = feed_focused_sig.get().unwrap();

    assert!(surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(events.borrow().as_slice(), &["focus:/feed"]);

    // 1. Open modal -> Feed blurs synchronously, modal focuses!
    surface.run_in_runtime(|| tabs.open_modal(TabAppRoute::ConfirmModal).unwrap());
    surface.reconcile(FrameId(2));
    assert!(!surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(
        events.borrow().as_slice(),
        &["focus:/feed", "blur:/feed", "modal-focus:/modal/confirm"]
    );

    // 2. Dismiss modal -> modal cleans up, Feed regains focus!
    surface.run_in_runtime(|| tabs.dismiss_modal().unwrap());
    surface.reconcile(FrameId(3));
    assert!(surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(
        events.borrow().as_slice(),
        &[
            "focus:/feed",
            "blur:/feed",
            "modal-focus:/modal/confirm",
            "modal-blur:/modal/confirm",
            "focus:/feed",
        ]
    );

    // 3. Switch tab under KeepTabs (Feed stays mounted & suspended): blur MUST fire synchronously!
    surface.run_in_runtime(|| tabs.select_tab(DemoTab::Search).unwrap());
    surface.reconcile(FrameId(4));
    assert!(!surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(
        events.borrow().as_slice(),
        &[
            "focus:/feed",
            "blur:/feed",
            "modal-focus:/modal/confirm",
            "modal-blur:/modal/confirm",
            "focus:/feed",
            "blur:/feed",
            "focus:/search",
        ]
    );

    // 4. Switch back to Feed -> Search blurs, Feed re-focuses without remounting!
    surface.run_in_runtime(|| tabs.select_tab(DemoTab::Feed).unwrap());
    surface.reconcile(FrameId(5));
    assert!(surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(events.borrow().last().map(String::as_str), Some("focus:/feed"));
}

#[test]
fn transition_lifecycle_hooks_cover_animated_interrupted_and_reduced_motion() {
    type TransitionLog =
        Rc<RefCell<Vec<(String, TransitionKind, NavDirection, bool, &'static str)>>>;
    let nav_slot = Rc::new(Cell::new(None));
    let gesture_slot = Rc::new(Cell::new(None));
    let log: TransitionLog = Rc::new(RefCell::new(Vec::new()));
    let nc = Rc::clone(&nav_slot);
    let gc = Rc::clone(&gesture_slot);
    let lc = Rc::clone(&log);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let gc = Rc::clone(&gc);
        let lc = Rc::clone(&lc);
        RouterProvider::new(TabAppRoute::Feed, move |route| {
            nc.set(Some(use_router::<TabAppRoute>()));
            gc.set(Some(use_back_gesture_state()));
            let p1 = route.to_path();
            let p2 = p1.clone();
            let l1 = Rc::clone(&lc);
            let l2 = Rc::clone(&lc);
            on_transition_start(move |ev| {
                l1.borrow_mut().push((p1.clone(), ev.kind, ev.direction, ev.interrupted, "start"));
            });
            on_transition_end(move |ev| {
                l2.borrow_mut().push((p2.clone(), ev.kind, ev.direction, ev.interrupted, "end"));
            });
            Node::new().test_id(format!("tr:{}", route.to_path()))
        })
        .retention(RetentionPolicy::KeepStack { max_alive: 4 })
    });
    surface.reconcile(FrameId(1));

    // Layout viewport so animations run.
    let node = surface.store().find_by_test_id("tr:/feed").unwrap();
    let wrapper = surface.store().parent(node).unwrap();
    let pane = surface.store().parent(wrapper).unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_layout(LayoutEventInput {
        surface: SID,
        node: pane,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 800.0,
    });
    surface.dispatch_events(batch.as_validated());

    let nav = nav_slot.get().unwrap();
    let gesture = gesture_slot.get().unwrap();

    // 1. Animated Push -> start fires immediately, end(interrupted=false) fires on settle!
    surface.run_in_runtime(|| nav.push(TabAppRoute::Post { id: 1 }).unwrap());
    surface.reconcile(FrameId(2));
    assert!(log.borrow().iter().any(|e| e.0 == "/feed" && e.1 == TransitionKind::Exit && e.4 == "start"));
    assert!(log.borrow().iter().any(|e| e.0 == "/feed/1" && e.1 == TransitionKind::Enter && e.4 == "start"));
    assert!(!log.borrow().iter().any(|e| e.4 == "end"));

    for f in 3..70 {
        surface.tick(f * 16);
        surface.reconcile(FrameId(f));
    }
    assert!(log.borrow().iter().any(|e| e.0 == "/feed/1" && e.1 == TransitionKind::Enter && !e.3 && e.4 == "end"));

    // 2. Mid-flight interruption: Push Post(2), then Pop before settle -> interrupted=true on old!
    log.borrow_mut().clear();
    surface.run_in_runtime(|| nav.push(TabAppRoute::Post { id: 2 }).unwrap());
    surface.reconcile(FrameId(71));
    surface.tick(1200);
    surface.reconcile(FrameId(72));
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(73));
    assert!(
        log.borrow().iter().any(|e| e.0 == "/feed/2" && e.3 && e.4 == "end"),
        "interrupted transition must report interrupted=true, got {:?}",
        *log.borrow()
    );
    for f in 74..140 {
        surface.tick(1200 + f * 16);
        surface.reconcile(FrameId(f));
    }

    // 3. Reduced motion: immediate paired start + end(interrupted=false) on the same frame!
    log.borrow_mut().clear();
    surface.run_in_runtime(|| {
        gesture.set_config(EdgeSwipeConfig::new().reduced_motion(true));
        nav.push(TabAppRoute::Post { id: 3 }).unwrap();
    });
    surface.reconcile(FrameId(141));
    assert!(log.borrow().iter().any(|e| e.0 == "/feed/3" && e.1 == TransitionKind::Enter && e.4 == "start"));
    assert!(log.borrow().iter().any(|e| e.0 == "/feed/3" && e.1 == TransitionKind::Enter && !e.3 && e.4 == "end"));
}

#[test]
fn tab_reselect_fires_only_for_active_tab_and_respects_leave_guards() {
    let tabs_slot = Rc::new(Cell::new(None));
    let feed_reselects = Rc::new(Cell::new(0u32));
    let search_reselects = Rc::new(Cell::new(0u32));
    let shell_feed_reselects = Rc::new(Cell::new(0u32));
    let dirty_slot = Rc::new(Cell::new(None));
    let tc = Rc::clone(&tabs_slot);
    let fr = Rc::clone(&feed_reselects);
    let sr = Rc::clone(&search_reselects);
    let sfr = Rc::clone(&shell_feed_reselects);
    let dc = Rc::clone(&dirty_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        let fr = Rc::clone(&fr);
        let sr = Rc::clone(&sr);
        let sfr = Rc::clone(&sfr);
        let dc = Rc::clone(&dc);
        Tabs::new(
            vec![
                TabSpec::new(DemoTab::Feed, "feed", TabAppRoute::Feed),
                TabSpec::new(DemoTab::Search, "search", TabAppRoute::Search),
            ],
            DemoTab::Feed,
            move |route| {
                tc.set(Some(use_tab_navigator::<DemoTab, TabAppRoute>()));
                match route {
                    TabAppRoute::Feed => {
                        let f = Rc::clone(&fr);
                        use_tab_reselect(move || f.set(f.get() + 1));
                    }
                    TabAppRoute::Post { .. } => {
                        let dirty = Signal::new(false);
                        dc.set(Some(dirty));
                        use_leave_guard(move || dirty.get(), |_| {});
                    }
                    TabAppRoute::Search => {
                        let s = Rc::clone(&sr);
                        use_tab_reselect(move || s.set(s.get() + 1));
                    }
                    _ => {}
                }
                Text(route.to_path())
            },
        )
        .retention(RetentionPolicy::KeepTabs)
        .child(LazyChildren::new(move || {
            let sf = Rc::clone(&sfr);
            use_tab_reselect_for::<DemoTab, TabAppRoute>(DemoTab::Feed, move || {
                sf.set(sf.get() + 1);
            });
            Outlet::new()
        }))
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();

    // Tap active Feed tab at root -> fires feed reselect + shell feed reselect.
    surface.run_in_runtime(|| tabs.select_tab(DemoTab::Feed).unwrap());
    assert_eq!(feed_reselects.get(), 1);
    assert_eq!(shell_feed_reselects.get(), 1);
    assert_eq!(search_reselects.get(), 0);

    // Switch to Search -> NOT a reselect!
    surface.run_in_runtime(|| tabs.select_tab(DemoTab::Search).unwrap());
    surface.reconcile(FrameId(2));
    assert_eq!(feed_reselects.get(), 1);
    assert_eq!(search_reselects.get(), 0);

    // Re-tap active Search -> ONLY Search fires (suspended Feed under KeepTabs MUST NOT fire!).
    surface.run_in_runtime(|| tabs.select_tab(DemoTab::Search).unwrap());
    assert_eq!(search_reselects.get(), 1);
    assert_eq!(feed_reselects.get(), 1);

    // Switch back to Feed, push Post with active leave guard -> re-tapping Feed is HELD and does
    // NOT falsely fire reselect!
    surface.run_in_runtime(|| {
        tabs.select_tab(DemoTab::Feed).unwrap();
        tabs.push(TabAppRoute::Post { id: 7 }).unwrap();
    });
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| {
        dirty_slot.get().unwrap().set(true);
        assert_eq!(tabs.select_tab(DemoTab::Feed), Err(NavigationError::Held));
    });
    assert_eq!(shell_feed_reselects.get(), 1, "held reselect must not fire");
}

#[test]
fn tabs_browser_history_modes_replace_per_tab_stack_and_push_all() {
    // 1. TabHistoryMode::Replace: tab switches replace without growing browser history!
    {
        let backend = Rc::new(RefCell::new(MemoryHistoryBackend::new("/feed")));
        let tabs_slot = Rc::new(Cell::new(None));
        let tc = Rc::clone(&tabs_slot);
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend)));
        let mut surface = ReactiveSurface::new(SID, move || {
            let tc = Rc::clone(&tc);
            Tabs::new(
                vec![
                    TabSpec::new(DemoTab::Feed, "feed", TabAppRoute::Feed),
                    TabSpec::new(DemoTab::Search, "search", TabAppRoute::Search),
                    TabSpec::new(DemoTab::Profile, "profile", TabAppRoute::Profile),
                ],
                DemoTab::Feed,
                move |r| {
                    tc.set(Some(use_tab_navigator::<DemoTab, TabAppRoute>()));
                    Text(r.to_path())
                },
            )
            .with_history_mode(adapter, tab_for_route, TabHistoryMode::Replace)
        });
        surface.reconcile(FrameId(1));
        let tabs = tabs_slot.get().unwrap();

        surface.run_in_runtime(|| {
            tabs.select_tab(DemoTab::Search).unwrap();
            tabs.select_tab(DemoTab::Profile).unwrap();
            tabs.select_tab(DemoTab::Feed).unwrap();
        });
        assert_eq!(backend.borrow().len(), 1, "Replace mode must not push browser entries on tab switch");
        assert_eq!(backend.borrow().current_href(), "/feed");

        // Pushing within a tab DOES push browser history.
        surface.run_in_runtime(|| tabs.push(TabAppRoute::Post { id: 9 }).unwrap());
        assert_eq!(backend.borrow().len(), 2);
        assert_eq!(backend.borrow().current_href(), "/feed/9");
    }

    // 2. TabHistoryMode::PerTabStack: each tab pops its own independent stack without hopping tabs.
    {
        let backend = Rc::new(RefCell::new(MemoryHistoryBackend::new("/feed")));
        let tabs_slot = Rc::new(Cell::new(None));
        let tc = Rc::clone(&tabs_slot);
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend)));
        let mut surface = ReactiveSurface::new(SID, move || {
            let tc = Rc::clone(&tc);
            Tabs::new(
                vec![
                    TabSpec::new(DemoTab::Feed, "feed", TabAppRoute::Feed),
                    TabSpec::new(DemoTab::Search, "search", TabAppRoute::Search),
                ],
                DemoTab::Feed,
                move |r| {
                    tc.set(Some(use_tab_navigator::<DemoTab, TabAppRoute>()));
                    Text(r.to_path())
                },
            )
            .with_history_mode(adapter, tab_for_route, TabHistoryMode::PerTabStack)
        });
        surface.reconcile(FrameId(1));
        let tabs = tabs_slot.get().unwrap();

        surface.run_in_runtime(|| {
            tabs.push(TabAppRoute::Post { id: 1 }).unwrap();
            tabs.select_tab(DemoTab::Search).unwrap();
            tabs.push(TabAppRoute::SearchResult { id: 2 }).unwrap();
            tabs.select_tab(DemoTab::Feed).unwrap();
            assert_eq!(tabs.current_route(), TabAppRoute::Post { id: 1 });
            // Popping in PerTabStack stays strictly on Feed (Post(1) -> Feed), never jumps to Search!
            tabs.pop().unwrap();
            assert_eq!(tabs.active_tab(), DemoTab::Feed);
            assert_eq!(tabs.current_route(), TabAppRoute::Feed);
            assert!(!tabs.can_go_back());
        });
    }

    // 3. TabHistoryMode::PushAll: chronological cross-tab browser Back/Forward works deterministically.
    {
        let backend = Rc::new(RefCell::new(MemoryHistoryBackend::new("/feed")));
        let tabs_slot = Rc::new(Cell::new(None));
        let tc = Rc::clone(&tabs_slot);
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend)));
        let mut surface = ReactiveSurface::new(SID, move || {
            let tc = Rc::clone(&tc);
            Tabs::new(
                vec![
                    TabSpec::new(DemoTab::Feed, "feed", TabAppRoute::Feed),
                    TabSpec::new(DemoTab::Search, "search", TabAppRoute::Search),
                ],
                DemoTab::Feed,
                move |r| {
                    tc.set(Some(use_tab_navigator::<DemoTab, TabAppRoute>()));
                    Text(r.to_path())
                },
            )
            .with_history_mode(adapter, tab_for_route, TabHistoryMode::PushAll)
        });
        surface.reconcile(FrameId(1));
        let tabs = tabs_slot.get().unwrap();

        surface.run_in_runtime(|| {
            tabs.select_tab(DemoTab::Search).unwrap();
            tabs.push(TabAppRoute::SearchResult { id: 5 }).unwrap();
        });
        assert_eq!(backend.borrow().entries(), &["/feed", "/search", "/search/5"]);

        // Browser Back twice traverses SearchResult(5) -> Search -> Feed deterministically.
        backend.borrow_mut().go_back();
        assert_eq!(surface.run_in_runtime(|| tabs.handle_popstate()), Some(TabAppRoute::Search));
        backend.borrow_mut().go_back();
        assert_eq!(surface.run_in_runtime(|| tabs.handle_popstate()), Some(TabAppRoute::Feed));
        assert_eq!(surface.run_in_runtime(|| tabs.active_tab()), DemoTab::Feed);
        // Browser Forward traverses back to Search.
        backend.borrow_mut().go_forward();
        assert_eq!(surface.run_in_runtime(|| tabs.handle_popstate()), Some(TabAppRoute::Search));
        assert_eq!(surface.run_in_runtime(|| tabs.active_tab()), DemoTab::Search);
    }
}

#[test]
fn synthetic_deeplink_back_stack_hydration_bounds_guards_and_back_traversal() {
    // 1. Declarative resolver: URL -> Drawer(closed) -> Tab::Search -> [Search, Result(42)] -> Modal.
    let cfg = DeepLinkConfig::new().with_scheme("myapp");
    let resolver = DeepLinkPlanResolver::new(cfg, |m: &DeepLinkMatch<TabAppRoute>| match &m.route {
        TabAppRoute::SearchResult { id } => DeepLinkPlan::new(vec![
            TabAppRoute::Search,
            TabAppRoute::SearchResult { id: *id },
        ])
        .with_drawer_open(false)
        .with_tab(DemoTab::Search)
        .with_modal(TabAppRoute::ConfirmModal),
        other => DeepLinkPlan::single(other.clone()).with_tab(tab_for_route(other)),
    });

    let plan = resolver.resolve("myapp:///search/42").unwrap();
    assert_eq!(plan.drawer_open, Some(false));
    assert_eq!(plan.tab, Some(DemoTab::Search));
    assert_eq!(plan.stack.len(), 2);
    assert_eq!(plan.modals.len(), 1);

    // Hydrate into TabRouterState and verify natural Back unwinding: Modal -> Result(42) -> Search!
    let mut tabs = TabRouterState::with_specs(
        vec![
            TabSpec::new(DemoTab::Feed, "feed", TabAppRoute::Feed),
            TabSpec::new(DemoTab::Search, "search", TabAppRoute::Search),
        ],
        DemoTab::Feed,
    )
    .unwrap();

    hydrate_deep_link_tabs(&mut tabs, &plan, DeepLinkHydrationLimits::default()).unwrap();
    assert_eq!(tabs.active_tab(), DemoTab::Search);
    assert_eq!(tabs.active_modal().map(|m| &m.route), Some(&TabAppRoute::ConfirmModal));
    assert_eq!(tabs.current_route(), &TabAppRoute::SearchResult { id: 42 });
    assert_eq!(tabs.depth(), 2);

    // Back 1: dismisses modal.
    tabs.pop_or_dismiss().unwrap();
    assert!(!tabs.has_modal());
    assert_eq!(tabs.current_route(), &TabAppRoute::SearchResult { id: 42 });
    // Back 2: pops Result(42) -> Search.
    tabs.pop_or_dismiss().unwrap();
    assert_eq!(tabs.current_route(), &TabAppRoute::Search);
    assert!(!tabs.can_go_back());

    // 2. Strict bounds validation (empty, stack cap, modal cap, hierarchy depth cap).
    let mut stack = RouterState::new(TabAppRoute::Feed);
    assert_eq!(
        hydrate_deep_link_stack(&mut stack, &DeepLinkPlan::<TabAppRoute>::new(vec![]), DeepLinkHydrationLimits::default()),
        Err(DeepLinkHydrationError::EmptyStack)
    );
    let too_deep = DeepLinkPlan::<TabAppRoute>::new(vec![TabAppRoute::Feed; 5]);
    assert!(matches!(
        hydrate_deep_link_stack(
            &mut stack,
            &too_deep,
            DeepLinkHydrationLimits { max_stack_depth: 3, ..Default::default() }
        ),
        Err(DeepLinkHydrationError::DepthLimitExceeded { len: 5, max: 3 })
    ));
    let nested_too_deep = DeepLinkPlan::<TabAppRoute>::single(TabAppRoute::Feed).with_nested(
        DeepLinkSegment::new("l1", vec!["/a".into()])
            .with_child(DeepLinkSegment::new("l2", vec!["/b".into()])
            .with_child(DeepLinkSegment::new("l3", vec!["/c".into()]))),
    );
    assert!(matches!(
        nested_too_deep.validate(DeepLinkHydrationLimits {
            max_hierarchy_depth: 2,
            ..Default::default()
        }),
        Err(DeepLinkHydrationError::HierarchyDepthExceeded { .. })
    ));

    // 3. Synchronous guard rejection leaves router 100% untouched.
    stack.add_guard_fn(|ctx| {
        if *ctx.to == TabAppRoute::ConfirmModal {
            GuardDecision::Block
        } else {
            GuardDecision::Allow
        }
    });
    assert_eq!(
        hydrate_deep_link_stack(&mut stack, &plan, DeepLinkHydrationLimits::default()),
        Err(DeepLinkHydrationError::Navigation(NavigationError::Blocked))
    );
    assert_eq!(stack.current_route(), &TabAppRoute::Feed);
    assert_eq!(stack.depth(), 1);
}

#[test]
fn nested_navigator_action_bubbling_child_stack_tab_drawer_root_modal() {
    let root_nav_slot = Rc::new(Cell::new(None));
    let tabs_nav_slot = Rc::new(Cell::new(None));
    let child_nav_slot = Rc::new(Cell::new(None));
    let bubble_slot: Rc<RefCell<Option<BubbleNavigator>>> = Rc::new(RefCell::new(None));
    let drawer_open = Rc::new(Cell::new(true));

    let r_cap = Rc::clone(&root_nav_slot);
    let t_cap = Rc::clone(&tabs_nav_slot);
    let c_cap = Rc::clone(&child_nav_slot);
    let b_cap = Rc::clone(&bubble_slot);
    let d_open = Rc::clone(&drawer_open);

    let mut surface = ReactiveSurface::new(SID, move || {
        let r_cap = Rc::clone(&r_cap);
        let t_cap = Rc::clone(&t_cap);
        let c_cap = Rc::clone(&c_cap);
        let b_cap = Rc::clone(&b_cap);
        let d_open = Rc::clone(&d_open);

        // Level 1: Root Modal/Stack Navigator
        RouterProvider::new(RootShellRoute::Shell, move |root_route| {
            r_cap.set(Some(use_router::<RootShellRoute>()));
            let t_cap = Rc::clone(&t_cap);
            let c_cap = Rc::clone(&c_cap);
            let b_cap = Rc::clone(&b_cap);
            let d_open = Rc::clone(&d_open);
            let _ = root_route;

            // Level 2: Drawer Back Handler
            let d1 = Rc::clone(&d_open);
            let d2 = Rc::clone(&d_open);
            register_drawer_back_handler(
                current_scope_id(),
                move || d1.get(),
                move || {
                    d2.set(false);
                    true
                },
            );

            // Level 3: Parent Tab Navigator
            Tabs::new(
                vec![TabSpec::new(DemoTab::Feed, "feed", TabAppRoute::Feed)],
                DemoTab::Feed,
                move |_| {
                    t_cap.set(Some(use_tab_navigator::<DemoTab, TabAppRoute>()));
                    let c_cap = Rc::clone(&c_cap);
                    let b_cap = Rc::clone(&b_cap);

                    // Level 4: Inner Child Stack Navigator
                    RouterProvider::new(InnerChildRoute::ChildRoot, move |cr| {
                        c_cap.set(Some(use_router::<InnerChildRoute>()));
                        *b_cap.borrow_mut() = Some(use_navigation_bubbling());
                        Text(cr.to_path())
                    })
                },
            )
        })
        .with_modal(|m| Text(m.to_path()))
    });
    surface.reconcile(FrameId(1));

    let root_nav = root_nav_slot.get().unwrap();
    let tab_nav = tabs_nav_slot.get().unwrap();
    let initial_child_nav = child_nav_slot.get().unwrap();
    let bubble = bubble_slot.borrow().clone().unwrap();

    assert_eq!(bubble.hierarchy_depth(), 4);

    // Populate every level: Root modal + Tab detail (which mounts a fresh child stack inside
    // Post(10), disposing Feed's child stack under KeepTabs) + Child detail + drawer_open=true.
    surface.run_in_runtime(|| {
        root_nav.open_modal(RootShellRoute::RootModal).unwrap();
        tab_nav.push(TabAppRoute::Post { id: 10 }).unwrap();
    });
    surface.reconcile(FrameId(2));

    // Disposed-scope safety: calling go_back_or_bubble on a disposed child handle must never panic!
    assert_eq!(
        surface.run_in_runtime(|| initial_child_nav.go_back_or_bubble()),
        BubbleResult::Unhandled
    );

    let child_nav = child_nav_slot.get().unwrap();
    surface.run_in_runtime(|| {
        child_nav.push(InnerChildRoute::ChildDetail { id: 99 }).unwrap();
    });
    surface.reconcile(FrameId(3));

    // Back 1: Child Stack pops ChildDetail(99) -> ChildRoot.
    assert_eq!(surface.run_in_runtime(|| child_nav.go_back_or_bubble()), BubbleResult::Handled);
    assert_eq!(surface.run_in_runtime(|| child_nav.current_route()), InnerChildRoute::ChildRoot);
    assert_eq!(surface.run_in_runtime(|| tab_nav.current_route()), TabAppRoute::Post { id: 10 });

    // Back 2: Child at root -> bubbles to Parent Tab, popping Post(10) -> Feed!
    assert_eq!(surface.run_in_runtime(|| child_nav.go_back_or_bubble()), BubbleResult::Handled);
    assert_eq!(surface.run_in_runtime(|| tab_nav.current_route()), TabAppRoute::Feed);
    assert!(drawer_open.get());
    surface.reconcile(FrameId(4));
    let feed_child_nav = child_nav_slot.get().unwrap();

    // Back 3: Tab at root -> bubbles to Drawer, closing drawer!
    assert_eq!(surface.run_in_runtime(|| feed_child_nav.go_back_or_bubble()), BubbleResult::Handled);
    assert!(!drawer_open.get());
    assert!(surface.run_in_runtime(|| root_nav.has_modal()));

    // Back 4: Drawer closed -> bubbles to Root Modal Stack, dismissing RootModal!
    assert_eq!(surface.run_in_runtime(|| feed_child_nav.go_back_or_bubble()), BubbleResult::Handled);
    assert!(!surface.run_in_runtime(|| root_nav.has_modal()));

    // Back 5: Entire hierarchy at root -> Unhandled cleanly (zero loops!).
    assert_eq!(surface.run_in_runtime(|| feed_child_nav.go_back_or_bubble()), BubbleResult::Unhandled);

    // navigate_uri_or_bubble from inner child routes "/settings" up to RootShellRoute!
    assert_eq!(
        surface.run_in_runtime(|| feed_child_nav.navigate_uri_or_bubble("/settings")),
        BubbleResult::Handled
    );
    assert_eq!(surface.run_in_runtime(|| root_nav.current_route()), RootShellRoute::Settings);
}
