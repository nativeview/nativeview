use super::*;

// ---------------------------------------------------------------------------
// P1-3: preload honors with_get_id & survives KeepTabs switches
// ---------------------------------------------------------------------------

#[test]
fn p1_3_preload_honors_with_get_id_and_survives_keep_tabs_switches() {
    let tabs_slot = Rc::new(Cell::new(None));
    let mounts: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let tc = Rc::clone(&tabs_slot);
    let mc = Rc::clone(&mounts);

    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        let mc = Rc::clone(&mc);
        Tabs::new(
            vec![
                TabSpec::new(RegTab::One, "one", RegRoute::Home),
                TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
            ],
            RegTab::One,
            move |route| {
                tc.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                mc.borrow_mut().push(route.to_path());
                Text(route.to_path())
            },
        )
        .with_get_id(|r| match r {
            RegRoute::Editor { doc } => Some(format!("doc:{doc}")),
            _ => None,
        })
        .retention(RetentionPolicy::KeepTabs)
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();

    // Preload Editor{doc: "spec"} -> key uses with_get_id ("doc:spec").
    let target = RegRoute::Editor { doc: "spec".into() };
    surface.run_in_runtime(|| tabs.preload(target.clone()));
    surface.reconcile(FrameId(2));
    assert!(surface.run_in_runtime(|| tabs.is_preloaded(&target)));

    // Switch to Tab Two and back under KeepTabs -> warm preloaded slot MUST NOT be evicted!
    surface.run_in_runtime(|| tabs.select_tab(RegTab::Two).unwrap());
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| tabs.select_tab(RegTab::One).unwrap());
    surface.reconcile(FrameId(4));
    assert!(
        surface.run_in_runtime(|| tabs.is_preloaded(&target)),
        "KeepTabs tab switch must not evict warm preloaded slot"
    );

    // Push target -> promotes warm slot with ZERO remounts!
    let count_before = mounts.borrow().iter().filter(|p| *p == "/editor?doc=spec").count();
    assert_eq!(count_before, 1);
    surface.run_in_runtime(|| tabs.push(target).unwrap());
    surface.reconcile(FrameId(5));
    let count_after = mounts.borrow().iter().filter(|p| *p == "/editor?doc=spec").count();
    assert_eq!(count_after, 1, "pushing with_get_id preloaded route must promote without remounting");
}

// ---------------------------------------------------------------------------
// P1-4, P1-5, P1-10, P2-16, P2-17, P2-19, P2-20: TabHistory, restore IDs,
// deferred tab reselect, reset_with_modals snapshot, DeepLinkPlan, path errors
// ---------------------------------------------------------------------------

#[test]
fn p1_4_tab_history_pop_to_pop_n_reset_and_per_tab_stack_no_cross_tab_hop() {
    // PushAll: pop_to, pop_n, and reset clear visits cleanly.
    let backend = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let tabs_slot = Rc::new(Cell::new(None));
    let tc = Rc::clone(&tabs_slot);
    let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend)));
    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        Tabs::new(
            vec![
                TabSpec::new(RegTab::One, "one", RegRoute::Home),
                TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
            ],
            RegTab::One,
            move |r| {
                tc.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                Text(r.to_path())
            },
        )
        .with_history_mode(adapter, reg_tab_for, TabHistoryMode::PushAll)
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();

    surface.run_in_runtime(|| {
        tabs.push(RegRoute::Details(1)).unwrap();
        tabs.push(RegRoute::Details(2)).unwrap();
        tabs.push(RegRoute::Details(3)).unwrap();
        tabs.pop_to_route(&RegRoute::Details(1)).unwrap();
    });
    assert_eq!(backend.borrow().current_href(), "/details/1");
    assert_eq!(backend.borrow().cursor(), 1, "pop_to must travel back to visited browser entry");

    surface.run_in_runtime(|| {
        tabs.push(RegRoute::Details(4)).unwrap();
        tabs.pop_n(2).unwrap();
    });
    assert_eq!(backend.borrow().current_href(), "/");
    assert_eq!(backend.borrow().cursor(), 0, "pop_n must travel back to root browser entry");

    surface.run_in_runtime(|| {
        tabs.replace_stack(vec![RegRoute::Details(50)]).unwrap();
    });
    assert_eq!(backend.borrow().current_href(), "/details/50");

    // PerTabStack: intra-tab pop travels back (no duplicate entries) & popstate refuses cross-tab hop!
    let backend2 = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let tabs_slot2 = Rc::new(Cell::new(None));
    let tc2 = Rc::clone(&tabs_slot2);
    let adapter2 = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend2)));
    let mut surface2 = ReactiveSurface::new(SID, move || {
        let tc2 = Rc::clone(&tc2);
        Tabs::new(
            vec![
                TabSpec::new(RegTab::One, "one", RegRoute::Home),
                TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
            ],
            RegTab::One,
            move |r| {
                tc2.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                Text(r.to_path())
            },
        )
        .with_history_mode(adapter2, reg_tab_for, TabHistoryMode::PerTabStack)
    });
    surface2.reconcile(FrameId(1));
    let tabs2 = tabs_slot2.get().unwrap();

    surface2.run_in_runtime(|| {
        tabs2.push(RegRoute::Details(1)).unwrap();
        assert_eq!(backend2.borrow().cursor(), 1);
        tabs2.pop().unwrap();
        assert_eq!(backend2.borrow().cursor(), 0, "PerTabStack intra-tab pop must rewind browser index");
        tabs2.push(RegRoute::Details(2)).unwrap();
        tabs2.select_tab(RegTab::Two).unwrap();
    });
    // Browser Back attempts to jump to Tab One's earlier entry at pos 0 -> PerTabStack refuses!
    backend2.borrow_mut().go_back();
    assert_eq!(surface2.run_in_runtime(|| tabs2.handle_popstate()), None);
    assert_eq!(surface2.run_in_runtime(|| tabs2.active_tab()), RegTab::Two);
}

#[test]
fn p1_5_p2_16_p2_17_p2_19_p2_20_reset_modals_restore_ids_get_id_and_limits() {
    // P1-5 & P2-16: reset_with_modals gives distinct ViewId for modal even with same route, and
    // reports active modal in returned NavigationTransition.
    let mut router = RouterState::new(RegRoute::Home).with_get_id(|r| match r {
        RegRoute::Home => Some("explicit-override".into()),
        _ => None,
    });
    // P2-19: set_get_id overrides Routable::route_instance_id() on root!
    assert_eq!(router.current().route_instance_id(), Some("explicit-override"));

    let tr = router
        .reset_with_modals(vec![RegRoute::Details(7)], vec![RegRoute::Details(7)])
        .unwrap();
    assert!(tr.is_modal, "reset_with_modals with non-empty modals must set is_modal=true");
    assert_eq!(tr.route, RegRoute::Details(7));
    assert_ne!(
        router.current().views[0],
        router.active_modal().unwrap().views[0],
        "modal in plan_reset must not inherit stack top's ViewId"
    );

    // P1-5: TabRouterState::restore_navigation_path on Tab Two avoids entry_id collision with Tab One!
    let mut tabs = TabRouterState::with_specs(
        vec![
            TabSpec::new(RegTab::One, "one", RegRoute::Home),
            TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
        ],
        RegTab::One,
    )
    .unwrap();
    let tab0_id = tabs.tab_stack(RegTab::One).unwrap().current().entry_id;
    let path = NavigationPath::new(
        vec![
            NavigationPathEntry::new(RegRoute::Details(100)),
            NavigationPathEntry::new(RegRoute::Details(101)),
        ],
        1,
    )
    .with_schema_version(1)
    .with_active_tab_id("two");
    let encoded = encode_navigation_path(&path).unwrap();
    tabs.restore_navigation_path(&encoded, 1, PathLimits::default())
        .unwrap();
    let tab1_ids: Vec<u64> = tabs
        .tab_stack(RegTab::Two)
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.entry_id)
        .collect();
    assert!(
        !tab1_ids.contains(&tab0_id),
        "restored Tab Two entry_ids {tab1_ids:?} must not collide with Tab One entry_id {tab0_id}"
    );

    // P2-20: LimitExceeded mapped distinctly from Truncated when URI exceeds PathLimits.
    let tight = PathLimits {
        max_uri_bytes: 4,
        ..PathLimits::default()
    };
    assert!(matches!(
        decode_navigation_path_with_limits::<RegRoute>(&encoded, 1, tight),
        Err(PathDecodeError::LimitExceeded { field: "uri", .. })
    ));

    // P2-17: DeepLinkPlan rejects empty DeepLinkSegment::uris & executes apply_nested_segments.
    let empty_seg = DeepLinkPlan::<RegRoute, RegTab>::single(RegRoute::Home)
        .with_nested(DeepLinkSegment::new("child", vec![]));
    assert_eq!(
        empty_seg.validate(DeepLinkHydrationLimits::default()),
        Err(DeepLinkHydrationError::EmptyStack)
    );
    let valid_seg = DeepLinkPlan::<RegRoute, RegTab>::single(RegRoute::Home).with_nested(
        DeepLinkSegment::new("outer", vec!["/details/1".into()])
            .with_child(DeepLinkSegment::new("inner", vec!["/details/2".into()])),
    );
    let mut applied = Vec::new();
    valid_seg
        .apply_nested_segments(DeepLinkHydrationLimits::default(), |name, uris| {
            applied.push((name.to_owned(), uris.to_vec()));
            Ok(())
        })
        .unwrap();
    assert_eq!(
        applied,
        vec![
            ("outer".into(), vec!["/details/1".into()]),
            ("inner".into(), vec!["/details/2".into()]),
        ]
    );
}

#[test]
fn p1_10_and_p2_17_deferred_tab_reselect_and_drawer_close_on_hydrate() {
    let tabs_slot = Rc::new(Cell::new(None));
    let held: Rc<RefCell<Option<LeaveAttempt>>> = Rc::new(RefCell::new(None));
    let reselects = Rc::new(Cell::new(0u32));
    let drawer_open = Rc::new(Cell::new(true));
    let tc = Rc::clone(&tabs_slot);
    let hc = Rc::clone(&held);
    let rc = Rc::clone(&reselects);
    let dc = Rc::clone(&drawer_open);

    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        let hc = Rc::clone(&hc);
        let rc = Rc::clone(&rc);
        let d1 = Rc::clone(&dc);
        let d2 = Rc::clone(&dc);
        register_drawer_back_handler(
            current_scope_id(),
            move || d1.get(),
            move || {
                d2.set(false);
                true
            },
        );
        Tabs::new(
            vec![
                TabSpec::new(RegTab::One, "one", RegRoute::Home),
                TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
            ],
            RegTab::One,
            move |route| {
                tc.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                if *route == RegRoute::Details(5) {
                    let hc2 = Rc::clone(&hc);
                    use_leave_guard(|| true, move |a| *hc2.borrow_mut() = Some(a));
                }
                Text(route.to_path())
            },
        )
        .child(LazyChildren::new(move || {
            let r2 = Rc::clone(&rc);
            use_tab_reselect_for::<RegTab, RegRoute>(RegTab::One, move || {
                r2.set(r2.get() + 1);
            });
            Outlet::new()
        }))
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();

    surface.run_in_runtime(|| tabs.push(RegRoute::Details(5)).unwrap());
    surface.reconcile(FrameId(2));

    // P1-10: Re-tap active tab held by leave guard -> deferred proceed() MUST fire tab reselect!
    surface.run_in_runtime(|| {
        assert_eq!(tabs.select_tab(RegTab::One), Err(NavigationError::Held));
        assert_eq!(reselects.get(), 0);
        assert!(held.borrow_mut().take().unwrap().proceed());
    });
    assert_eq!(reselects.get(), 1, "deferred LeaveAttempt::proceed() must emit use_tab_reselect");

    // P2-17: hydrate_deep_link with drawer_open == Some(false) closes open enclosing drawer!
    assert!(drawer_open.get());
    let plan = DeepLinkPlan::new(vec![RegRoute::Details(100), RegRoute::Details(105)])
        .with_tab(RegTab::Two)
        .with_drawer_open(false);
    surface
        .run_in_runtime(|| tabs.hydrate_deep_link(&plan, DeepLinkHydrationLimits::default()))
        .unwrap();
    assert!(!drawer_open.get(), "hydrate_deep_link with drawer_open=Some(false) must close drawer");
}

// ---------------------------------------------------------------------------
// Pass 2 P1 #1: TabHistory::plan pops in-memory entries after replace_stack /
// hydrate_deep_link at adapter.position > 0 in both PushAll and Replace modes
// ---------------------------------------------------------------------------

#[test]
fn pass2_p1_1_tab_history_pop_after_replace_stack_and_hydrate_at_nonzero_pos() {
    for mode in [TabHistoryMode::PushAll, TabHistoryMode::Replace] {
        let backend = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
        let tabs_slot = Rc::new(Cell::new(None));
        let tc = Rc::clone(&tabs_slot);
        let adapter = WebHistoryAdapter::new("", SharedMem(Rc::clone(&backend)));
        let mut surface = ReactiveSurface::new(SID, move || {
            let tc = Rc::clone(&tc);
            Tabs::new(
                vec![
                    TabSpec::new(RegTab::One, "one", RegRoute::Home),
                    TabSpec::new(RegTab::Two, "two", RegRoute::Details(100)),
                ],
                RegTab::One,
                move |r| {
                    tc.set(Some(use_tab_navigator::<RegTab, RegRoute>()));
                    Text(r.to_path())
                },
            )
            .with_history_mode(adapter, reg_tab_for, mode)
        });
        surface.reconcile(FrameId(1));
        let tabs = tabs_slot.get().unwrap();

        // Advance adapter.position to 1, then replace_stack with 2 entries and pop().
        surface.run_in_runtime(|| {
            tabs.push(RegRoute::Details(1)).unwrap();
            assert_eq!(backend.borrow().cursor(), 1);
            tabs.replace_stack(vec![RegRoute::Details(10), RegRoute::Details(20)])
                .unwrap();
            assert_eq!(tabs.current_route(), RegRoute::Details(20));
            assert_eq!(backend.borrow().current_href(), "/details/20");

            tabs.pop().unwrap();
            assert_eq!(
                tabs.current_route(),
                RegRoute::Details(10),
                "mode={mode:?}: pop after replace_stack at pos>0 must pop in-memory stack"
            );
            assert_eq!(backend.borrow().current_href(), "/details/10");
        });

        // Push again (pos > 0), then hydrate_deep_link with 2 entries and pop().
        surface.run_in_runtime(|| {
            tabs.push(RegRoute::Details(21)).unwrap();
            assert!(backend.borrow().cursor() >= 1);
            let plan = DeepLinkPlan::new(vec![RegRoute::Details(30), RegRoute::Details(40)])
                .with_tab(RegTab::One);
            tabs.hydrate_deep_link(&plan, DeepLinkHydrationLimits::default())
                .unwrap();
            assert_eq!(tabs.current_route(), RegRoute::Details(40));
            assert_eq!(backend.borrow().current_href(), "/details/40");

            tabs.pop().unwrap();
            assert_eq!(
                tabs.current_route(),
                RegRoute::Details(30),
                "mode={mode:?}: pop after hydrate_deep_link at pos>0 must pop in-memory stack"
            );
            assert_eq!(backend.borrow().current_href(), "/details/30");
        });
    }
}
