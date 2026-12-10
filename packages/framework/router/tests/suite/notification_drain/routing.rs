//! Matching, bounded `ServiceSlots` draining, and `RouterProvider` / `Tabs` routing of cold-launch,
//! live, duplicated, coalesced, and rebind notification taps.

use super::*;

#[test]
fn match_notification_event_routes_only_clicks_and_replies_with_matching_urls() {
    let cfg = config();
    let clicked = record(
        NotificationEventKind::Clicked,
        "n1",
        Some("myapp://app/chats/7?focus=last"),
    );
    let m = match_notification_event::<NotifRoute>(&cfg, &clicked).expect("click matches");
    assert_eq!(
        m.route,
        NotifRoute::Chat {
            id: 7,
            focus: Some("last".into())
        }
    );
    assert_eq!(m.origin, DeepLinkOrigin::CustomScheme("myapp".into()));

    let replied = record(
        NotificationEventKind::Replied,
        "n2",
        Some("https://example.com/orders/9"),
    );
    let m = match_notification_event::<NotifRoute>(&cfg, &replied).expect("reply matches");
    assert_eq!(m.route, NotifRoute::Order { id: 9 });
    assert!(matches!(m.origin, DeepLinkOrigin::UniversalLink { .. }));

    // Dismissals never route, even when the host attached a URL.
    let dismissed = record(
        NotificationEventKind::Dismissed,
        "n3",
        Some("myapp://app/orders/1"),
    );
    assert_eq!(
        match_notification_event::<NotifRoute>(&cfg, &dismissed),
        None
    );
    // URL-less, untrusted host, unknown scheme, `javascript:`, unmatched path, and empty URLs.
    for url in [
        None,
        Some("https://evil.example/orders/1"),
        Some("other://app/orders/1"),
        Some("javascript:alert(1)"),
        Some("myapp://app/unknown/1"),
        Some("myapp://app/orders/not-a-number"),
        Some(""),
    ] {
        let ev = record(NotificationEventKind::Clicked, "n4", url);
        assert_eq!(
            match_notification_event::<NotifRoute>(&cfg, &ev),
            None,
            "{url:?}"
        );
    }
}

#[test]
fn drain_notification_routes_uses_service_slots_and_is_a_no_op_without_notifications() {
    let cfg = config();
    // No host and no slots / slots without notifications: silent no-op.
    let mut seen = 0usize;
    assert_eq!(
        drain_notification_routes::<NotifRoute>(&cfg, None, None, |_| seen += 1),
        0
    );
    let empty = ServiceSlots::builder().build();
    assert_eq!(
        drain_notification_routes::<NotifRoute>(&cfg, None, Some(&empty), |_| seen += 1),
        0
    );
    assert_eq!(seen, 0);
    assert!(matches!(
        poll_notification_events(None, Some(&empty)),
        Err(nativeview_host_services::ServiceError::Unsupported)
    ));

    let mem = granted();
    let slots = ServiceSlots::builder()
        .set_value(NotificationsService::new(Arc::clone(&mem)))
        .build();
    show_and_click(&mem, "local", "myapp://app/chats/1");
    mem.simulate_dismiss("other").expect("dismiss");
    let mut remote = record(NotificationEventKind::Clicked, "remote", Some("/orders/5"));
    remote.is_remote = true;
    mem.simulate_event(remote).expect("remote tap");

    let mut taps = Vec::new();
    let matched =
        drain_notification_routes::<NotifRoute>(&cfg, None, Some(&slots), |t| taps.push(t));
    assert_eq!(matched, 2);
    let summary: Vec<_> = taps
        .iter()
        .map(|t| {
            (
                t.event.id.as_str(),
                t.event.is_remote,
                t.link.as_ref().map(|l| l.route.clone()),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "local",
                false,
                Some(NotifRoute::Chat { id: 1, focus: None })
            ),
            ("other", false, None),
            ("remote", true, Some(NotifRoute::Order { id: 5 })),
        ]
    );
    assert_eq!(
        taps[2].link.as_ref().unwrap().origin,
        DeepLinkOrigin::WebPath
    );
    // The queue was consumed: a second drain sees nothing.
    assert_eq!(
        drain_notification_routes::<NotifRoute>(&cfg, None, Some(&slots), |_| unreachable!()),
        0
    );
}

#[test]
fn router_provider_routes_cold_launch_and_live_notification_taps_exactly_once() {
    let host = MockHost::new(true);
    // Cold launch: the tap is queued (and pushed into the void) before any runtime binds.
    show_and_click(&host.mem, "cold", "myapp://app/chats/3?focus=unread");
    let _ = host.take_pushed();

    let nav_out = Rc::new(Cell::new(None));
    let seen: Seen = Rc::default();
    let mut app = router_app(Rc::clone(&nav_out), Rc::clone(&seen));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    let nav = |app: &ReactiveRuntimeApp| {
        app.surface().run_in_runtime(|| {
            let n = nav_out.get().expect("navigator");
            (n.current_route(), n.depth(), n.previous_route())
        })
    };
    assert_eq!(
        nav(&app).0,
        NotifRoute::Chat {
            id: 3,
            focus: Some("unread".into())
        }
    );
    assert_eq!(nav(&app).1, 2, "cold-launch tap navigates exactly once");

    // Live tap: queue + `clicked` push. Delivering the push (twice: duplicated/coalesced
    // wake-ups) still navigates once, because the first wake-up drains the queue.
    show_and_click(&host.mem, "live", "myapp://app/orders/12");
    let pushed = host.take_pushed();
    assert_eq!(pushed.len(), 1);
    replay(&mut app, &pushed);
    replay(&mut app, &pushed);
    let _ = app.surface_mut().reconcile(FrameId(2));
    assert_eq!(nav(&app).0, NotifRoute::Order { id: 12 });
    assert_eq!(
        nav(&app).1,
        3,
        "live tap with duplicate wake-ups navigates exactly once"
    );

    // Two taps coalesced behind one wake-up route FIFO; the hook sees the background inline
    // reply (with `reply_text`, `action_id`, `data`), which never navigates even though the hook
    // returns `true`; dismissals wake the observer but never route; unmatched URLs are ignored.
    host.mem
        .schedule_or_show(request("r1", "myapp://app/chats/8"))
        .unwrap();
    host.mem.simulate_reply("r1", 0, "On my way").unwrap();
    show_and_click(&host.mem, "bad", "https://evil.example/orders/1");
    show_and_click(&host.mem, "a", "myapp://app/chats/20");
    show_and_click(&host.mem, "b", "/orders/21");
    host.mem.simulate_dismiss("a").unwrap();
    assert_eq!(host.deliver(&mut app), 5);
    let _ = app.surface_mut().reconcile(FrameId(3));
    assert_eq!(nav(&app).0, NotifRoute::Order { id: 21 });
    assert_eq!(nav(&app).1, 5, "only the two matched clicks navigated");
    assert_eq!(
        nav(&app).2,
        Some(NotifRoute::Chat {
            id: 20,
            focus: None
        })
    );

    // Inline reply payload reached the hook through the queue.
    let seen_now = seen.borrow().clone();
    assert_eq!(
        seen_now,
        [
            (
                "cold".into(),
                NotificationEventKind::Clicked,
                Some(NotifRoute::Chat {
                    id: 3,
                    focus: Some("unread".into())
                })
            ),
            (
                "live".into(),
                NotificationEventKind::Clicked,
                Some(NotifRoute::Order { id: 12 })
            ),
            (
                "r1".into(),
                NotificationEventKind::Replied,
                Some(NotifRoute::Chat { id: 8, focus: None })
            ),
            ("bad".into(), NotificationEventKind::Clicked, None),
            (
                "a".into(),
                NotificationEventKind::Clicked,
                Some(NotifRoute::Chat {
                    id: 20,
                    focus: None
                })
            ),
            (
                "b".into(),
                NotificationEventKind::Clicked,
                Some(NotifRoute::Order { id: 21 })
            ),
            ("a".into(), NotificationEventKind::Dismissed, None),
        ]
    );
    assert!(host.mem.poll_events().unwrap().is_empty());

    // Taps queued while unbound drain exactly once on rebind; later empty wake-ups change nothing.
    app.bind_direct_host_sync(None);
    let _ = app.surface_mut().reconcile(FrameId(4));
    show_and_click(&host.mem, "unbound", "myapp://app/chats/30");
    let _ = host.take_pushed();
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(5));
    assert_eq!(
        nav(&app).0,
        NotifRoute::Chat {
            id: 30,
            focus: None
        }
    );
    assert_eq!(nav(&app).1, 6);
    app.dispatch_direct_event(
        NV_MOD_NOTIFICATIONS_SERVICE_ID,
        EVENT_NOTIFICATION_CLICKED,
        0,
        &[],
    );
    let _ = app.surface_mut().reconcile(FrameId(6));
    assert_eq!(nav(&app).1, 6);
    assert_eq!(seen.borrow().len(), 8);
}

#[test]
fn reply_details_reach_the_hook_through_the_queue() {
    let host = MockHost::new(true);
    host.mem
        .schedule_or_show(request("r", "myapp://app/chats/4"))
        .unwrap();
    host.mem.simulate_reply("r", 0, "Thanks!").unwrap();
    let captured: Rc<RefCell<Vec<NotificationDeepLinkMatch<NotifRoute>>>> = Rc::default();
    let sink = Rc::clone(&captured);
    let mut app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sink = Rc::clone(&sink);
        RouterProvider::new(NotifRoute::Home, |r| Text(format!("R:{}", r.to_path())))
            .with_deep_links(config())
            .on_notification_event(move |tap| {
                sink.borrow_mut().push(tap.clone());
                true
            })
    }));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    let taps = captured.borrow();
    assert_eq!(taps.len(), 1);
    let ev = &taps[0].event;
    assert_eq!(ev.kind, NotificationEventKind::Replied);
    assert_eq!(ev.reply_text.as_deref(), Some("Thanks!"));
    assert_eq!(ev.action_id.as_deref(), Some("reply"));
    assert_eq!(ev.action_index, Some(0));
    assert_eq!(
        ev.data,
        [NotificationDataEntry {
            key: "thread".into(),
            value: "7".into()
        }]
    );
    assert_eq!(
        taps[0].link.as_ref().map(|l| l.route.clone()),
        Some(NotifRoute::Chat { id: 4, focus: None })
    );
}

#[test]
fn absent_notifications_host_and_disabled_taps_are_clean_no_ops() {
    // A Direct-FFI host without notifications (or linking) ops: mount, wake-ups, and rebinds are
    // silent no-ops.
    let host = MockHost::new(false);
    let nav_out = Rc::new(Cell::new(None));
    let seen: Seen = Rc::default();
    let mut app = router_app(Rc::clone(&nav_out), Rc::clone(&seen));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    app.dispatch_direct_event(
        NV_MOD_NOTIFICATIONS_SERVICE_ID,
        EVENT_NOTIFICATION_CLICKED,
        0,
        &[],
    );
    app.bind_direct_host_sync(None);
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(2));
    assert_eq!(
        app.surface()
            .run_in_runtime(|| nav_out.get().unwrap().depth()),
        1
    );
    assert!(seen.borrow().is_empty());

    // `notification_deep_links(false)` leaves the queue to the app.
    let host = MockHost::new(true);
    show_and_click(&host.mem, "kept", "myapp://app/chats/1");
    let mut app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, || {
        RouterProvider::new(NotifRoute::Home, |r| Text(format!("R:{}", r.to_path())))
            .with_deep_links(config())
            .notification_deep_links(false)
    }));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    assert_eq!(host.deliver(&mut app), 1);
    let _ = app.surface_mut().reconcile(FrameId(2));
    let kept = host.mem.poll_events().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, "kept");
}

#[test]
fn service_slots_router_and_tabs_drain_notification_taps() {
    // `ServiceSlots` fallback (no Direct-FFI host): RouterProvider drains on mount.
    let mem = granted();
    let mut remote = record(
        NotificationEventKind::Clicked,
        "push-1",
        Some("https://example.com/chats/55"),
    );
    remote.is_remote = true;
    mem.simulate_event(remote).unwrap();
    let slots = Arc::new(
        ServiceSlots::builder()
            .set_value(NotificationsService::new(Arc::clone(&mem)))
            .build(),
    );
    let slots_view = Arc::clone(&slots);
    let route: Rc<RefCell<Option<NotifRoute>>> = Rc::default();
    let route_out = Rc::clone(&route);
    let mut surface = ReactiveSurface::new(SurfaceId::new(30, 0), move || {
        let route_out = Rc::clone(&route_out);
        RouterProvider::new(NotifRoute::Home, move |r| {
            *route_out.borrow_mut() = Some(r.clone());
            Text(format!("S:{}", r.to_path()))
        })
        .with_deep_links(config())
        .with_service_slots(Arc::clone(&slots_view))
    });
    let _ = surface.reconcile(FrameId(1));
    assert_eq!(
        *route.borrow(),
        Some(NotifRoute::Chat {
            id: 55,
            focus: None
        })
    );
    assert!(mem.poll_events().unwrap().is_empty());

    // Tabs: cold-launch tap plus a pending deep-link URL both drain (independent per-queue
    // binding-revision records), then a live tap arrives on the active tab's stack.
    let host = MockHost::new(true);
    host.linking.enqueue_url("myapp://app/chats/76").unwrap();
    show_and_click(&host.mem, "t1", "myapp://app/orders/77");
    let _ = host.take_pushed();
    let tab_nav: Rc<Cell<Option<TabNavigator<Tab, NotifRoute>>>> = Rc::default();
    let tab_nav_out = Rc::clone(&tab_nav);
    let nav_out: Rc<Cell<Option<Navigator<NotifRoute>>>> = Rc::default();
    let nav_out_view = Rc::clone(&nav_out);
    let mut app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (tab_nav_out, nav_out_view) = (Rc::clone(&tab_nav_out), Rc::clone(&nav_out_view));
        Tabs::new(
            vec![
                TabSpec::new(Tab::Inbox, "inbox", NotifRoute::Home),
                TabSpec::new(Tab::Orders, "orders", NotifRoute::Order { id: 1 }),
            ],
            Tab::Inbox,
            move |r| {
                tab_nav_out.set(Some(use_tab_navigator::<Tab, NotifRoute>()));
                nav_out_view.set(Some(use_router::<NotifRoute>()));
                Text(format!("T:{}", r.to_path()))
            },
        )
        .with_deep_links(config())
    }));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    let nav = |app: &ReactiveRuntimeApp| {
        app.surface().run_in_runtime(|| {
            let n = nav_out.get().expect("navigator");
            (n.current_route(), n.depth(), n.previous_route())
        })
    };
    assert_eq!(
        nav(&app).2,
        Some(NotifRoute::Chat {
            id: 76,
            focus: None
        })
    );
    assert_eq!(nav(&app).0, NotifRoute::Order { id: 77 });
    assert_eq!(
        nav(&app).1,
        3,
        "pending URL then notification tap, each exactly once"
    );
    assert_eq!(
        app.surface()
            .run_in_runtime(|| tab_nav.get().unwrap().active_tab()),
        Tab::Inbox
    );

    show_and_click(&host.mem, "t2", "myapp://app/chats/78");
    assert_eq!(host.deliver(&mut app), 1);
    app.dispatch_direct_event(
        NV_MOD_NOTIFICATIONS_SERVICE_ID,
        EVENT_NOTIFICATION_CLICKED,
        0,
        &[],
    );
    let _ = app.surface_mut().reconcile(FrameId(2));
    assert_eq!(
        nav(&app).0,
        NotifRoute::Chat {
            id: 78,
            focus: None
        }
    );
    assert_eq!(nav(&app).1, 4);
}
