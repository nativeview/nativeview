//! `foreground` gating: background actions and inline replies (`event.foreground == false`) reach
//! `on_notification_event` with their matched `link` but never navigate by default, while
//! foreground clicks, action buttons, and replies navigate as before.

use super::*;

/// A notification whose actions cover every foreground/background combination.
fn mixed_request(id: &str, url: &str) -> NotificationRequest {
    NotificationRequest::new(id, "New message")
        .url(url)
        .action(NotificationAction::text_input("reply", "Reply", "Message"))
        .action(NotificationAction::text_input("compose", "Compose", "Message").foreground(true))
        .action(NotificationAction::background_button("archive", "Archive"))
        .action(NotificationAction::button("open", "Open"))
}

#[test]
fn background_events_resolve_links_but_have_no_default_route() {
    let cfg = config();
    let mem = granted();
    let slots = ServiceSlots::builder()
        .set_value(NotificationsService::new(Arc::clone(&mem)))
        .build();
    for (id, url) in [("bg-reply", "/chats/1"), ("fg-reply", "/chats/2")] {
        mem.schedule_or_show(mixed_request(id, url)).unwrap();
    }
    mem.schedule_or_show(mixed_request("bg-click", "/orders/3"))
        .unwrap();
    mem.schedule_or_show(mixed_request("fg-click", "/orders/4"))
        .unwrap();
    mem.simulate_reply("bg-reply", 0, "later").unwrap();
    mem.simulate_reply("fg-reply", 1, "now").unwrap();
    mem.simulate_click("bg-click", Some(2)).unwrap();
    mem.simulate_click("fg-click", Some(3)).unwrap();

    let mut taps = Vec::new();
    let navigating =
        drain_notification_routes::<NotifRoute>(&cfg, None, Some(&slots), |t| taps.push(t));
    assert_eq!(navigating, 2, "only foreground events count as navigating");
    let summary: Vec<_> = taps
        .iter()
        .map(|t| {
            (
                t.event.id.as_str(),
                t.event.foreground,
                t.link.as_ref().map(|l| l.route.clone()),
                t.default_route().cloned(),
            )
        })
        .collect();
    let chat = |id| NotifRoute::Chat { id, focus: None };
    assert_eq!(
        summary,
        [
            ("bg-reply", false, Some(chat(1)), None),
            ("fg-reply", true, Some(chat(2)), Some(chat(2))),
            ("bg-click", false, Some(NotifRoute::Order { id: 3 }), None),
            (
                "fg-click",
                true,
                Some(NotifRoute::Order { id: 4 }),
                Some(NotifRoute::Order { id: 4 })
            ),
        ]
    );
}

#[test]
fn background_replies_reach_the_hook_without_navigating_and_foreground_taps_navigate() {
    let host = MockHost::new(true);
    let nav_out = Rc::new(Cell::new(None));
    let seen: Seen = Rc::default();
    let mut app = router_app(Rc::clone(&nav_out), Rc::clone(&seen));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    let nav = |app: &ReactiveRuntimeApp| {
        app.surface().run_in_runtime(|| {
            let n = nav_out.get().expect("navigator");
            (n.current_route(), n.depth())
        })
    };

    // Background reply and background button: the hook sees both (and returns `true`), yet the
    // router stays on Home.
    host.mem
        .schedule_or_show(mixed_request("bg", "myapp://app/chats/5"))
        .unwrap();
    host.mem.simulate_reply("bg", 0, "On my way").unwrap();
    host.mem
        .schedule_or_show(mixed_request("bg2", "myapp://app/orders/6"))
        .unwrap();
    host.mem.simulate_click("bg2", Some(2)).unwrap();
    assert_eq!(host.deliver(&mut app), 2);
    let _ = app.surface_mut().reconcile(FrameId(2));
    assert_eq!(nav(&app), (NotifRoute::Home, 1));

    // Foreground reply, foreground action button, and body click each navigate once.
    host.mem
        .schedule_or_show(mixed_request("fg", "myapp://app/chats/7"))
        .unwrap();
    host.mem.simulate_reply("fg", 1, "Opening").unwrap();
    assert_eq!(host.deliver(&mut app), 1);
    let _ = app.surface_mut().reconcile(FrameId(3));
    assert_eq!(nav(&app), (NotifRoute::Chat { id: 7, focus: None }, 2));
    host.mem
        .schedule_or_show(mixed_request("fg2", "myapp://app/orders/8"))
        .unwrap();
    host.mem.simulate_click("fg2", Some(3)).unwrap();
    show_and_click(&host.mem, "body", "myapp://app/orders/9");
    assert_eq!(host.deliver(&mut app), 2);
    let _ = app.surface_mut().reconcile(FrameId(4));
    assert_eq!(nav(&app), (NotifRoute::Order { id: 9 }, 4));

    let chat = |id| Some(NotifRoute::Chat { id, focus: None });
    assert_eq!(
        *seen.borrow(),
        [
            ("bg".into(), NotificationEventKind::Replied, chat(5)),
            (
                "bg2".into(),
                NotificationEventKind::Clicked,
                Some(NotifRoute::Order { id: 6 })
            ),
            ("fg".into(), NotificationEventKind::Replied, chat(7)),
            (
                "fg2".into(),
                NotificationEventKind::Clicked,
                Some(NotifRoute::Order { id: 8 })
            ),
            (
                "body".into(),
                NotificationEventKind::Clicked,
                Some(NotifRoute::Order { id: 9 })
            ),
        ]
    );
}

#[test]
fn hookless_routers_and_tabs_skip_background_events_and_hooks_may_navigate_manually() {
    // No hook: the background reply is drained (queue consumed) without navigating.
    let host = MockHost::new(true);
    host.mem
        .schedule_or_show(mixed_request("bg", "myapp://app/chats/11"))
        .unwrap();
    host.mem.simulate_reply("bg", 0, "ok").unwrap();
    let _ = host.take_pushed(); // Cold launch: the wake-up went nowhere.
    let nav_out: Rc<Cell<Option<Navigator<NotifRoute>>>> = Rc::default();
    let nav_view = Rc::clone(&nav_out);
    let mut app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nav_view = Rc::clone(&nav_view);
        Tabs::new(
            vec![TabSpec::new(Tab::Inbox, "inbox", NotifRoute::Home)],
            Tab::Inbox,
            move |r| {
                nav_view.set(Some(use_router::<NotifRoute>()));
                Text(format!("T:{}", r.to_path()))
            },
        )
        .with_deep_links(config())
    }));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    let depth = |app: &ReactiveRuntimeApp| {
        app.surface()
            .run_in_runtime(|| nav_out.get().expect("navigator").depth())
    };
    assert_eq!(depth(&app), 1, "background reply never navigates Tabs");
    assert!(host.mem.poll_events().unwrap().is_empty());
    show_and_click(&host.mem, "fg", "myapp://app/chats/12");
    assert_eq!(host.deliver(&mut app), 1);
    let _ = app.surface_mut().reconcile(FrameId(2));
    assert_eq!(depth(&app), 2, "foreground body click navigates Tabs");

    // A hook can opt a background event into navigation itself through `use_router()`.
    let host = MockHost::new(true);
    host.mem
        .schedule_or_show(mixed_request("bg", "myapp://app/orders/13"))
        .unwrap();
    host.mem.simulate_click("bg", Some(2)).unwrap();
    let route: Rc<RefCell<Option<NotifRoute>>> = Rc::default();
    let route_out = Rc::clone(&route);
    let mut app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, move || {
        let route_out = Rc::clone(&route_out);
        RouterProvider::new(NotifRoute::Home, move |r| {
            *route_out.borrow_mut() = Some(r.clone());
            Text(format!("R:{}", r.to_path()))
        })
        .with_deep_links(config())
        .on_notification_event(|tap| {
            if !tap.event.foreground
                && let Some(link) = &tap.link
            {
                let _ = use_router::<NotifRoute>().push(link.route.clone());
            }
            true
        })
    }));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    assert_eq!(*route.borrow(), Some(NotifRoute::Order { id: 13 }));
}
