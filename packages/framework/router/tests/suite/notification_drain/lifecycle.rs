//! Router lifecycle around notification drains: remount at an unchanged binding revision, hooks
//! running before the subtree mounts, and the per-drain event cap.

use nativeview_notifications::{
    ForegroundPresentation, NotificationChannelSpec, NotificationsAsyncBackend,
    NotificationsBackend, NotificationsCapabilities, PendingNotificationInfo, PushMessageRecord,
    PushRegisterConfig, PushRegistration,
};
use nativeview_reactive::Signal;
use nativeview_view::Show;

use super::*;
use nativeview_test_support::text::live_texts;

#[test]
fn remount_at_the_same_binding_revision_drains_entries_queued_while_unmounted() {
    let host = MockHost::new(true);
    let nav_out: Rc<Cell<Option<Navigator<NotifRoute>>>> = Rc::default();
    let visible_out: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let (nav_view, visible_view) = (Rc::clone(&nav_out), Rc::clone(&visible_out));
    let mut app = ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, move || {
        let visible = Signal::new(true);
        visible_view.set(Some(visible));
        let nav_view = Rc::clone(&nav_view);
        Show::new(visible, move || {
            let nav_view = Rc::clone(&nav_view);
            RouterProvider::new(NotifRoute::Home, move |r| {
                nav_view.set(Some(use_router::<NotifRoute>()));
                Text(format!("R:{}", r.to_path()))
            })
            .with_deep_links(config())
        })
    }));
    app.bind_direct_host_sync(Some(host.env()));
    let _ = app.surface_mut().reconcile(FrameId(1));
    let route = |app: &ReactiveRuntimeApp| {
        app.surface().run_in_runtime(|| {
            let n = nav_out.get().expect("navigator");
            (n.current_route(), n.depth())
        })
    };
    let set_visible = |app: &ReactiveRuntimeApp, on: bool| {
        let visible = visible_out.get().expect("visible");
        app.surface().run_in_runtime(|| visible.set(on));
    };
    assert_eq!(route(&app), (NotifRoute::Home, 1));

    // Unmount the router; a tap and a pending URL arrive while nothing is subscribed (the tap's
    // `clicked` push reaches no subscriber). The binding revision does not change.
    set_visible(&app, false);
    let _ = app.surface_mut().reconcile(FrameId(2));
    show_and_click(&host.mem, "while-hidden", "myapp://app/orders/40");
    assert_eq!(host.deliver(&mut app), 1);
    host.linking.enqueue_url("myapp://app/chats/41").unwrap();

    // Remount at the same revision: both queues drain exactly once, URL first.
    set_visible(&app, true);
    let _ = app.surface_mut().reconcile(FrameId(3));
    assert_eq!(route(&app), (NotifRoute::Order { id: 40 }, 3));
    assert!(host.mem.poll_events().unwrap().is_empty());
    let _ = app.surface_mut().reconcile(FrameId(4));
    assert_eq!(route(&app).1, 3);
}

#[test]
fn hooks_see_navigation_contexts_on_service_slots_cold_mount() {
    let mem = granted();
    show_and_click(&mem, "cold", "myapp://app/orders/9");
    let slots = Arc::new(
        ServiceSlots::builder()
            .set_value(NotificationsService::new(Arc::clone(&mem)))
            .build(),
    );

    // RouterProvider: the hook resolves `use_router()` and sees the pre-navigation route.
    let seen: Rc<RefCell<Vec<(NotifRoute, usize)>>> = Rc::default();
    let (seen_view, slots_view) = (Rc::clone(&seen), Arc::clone(&slots));
    let mut surface = ReactiveSurface::new(SurfaceId::new(40, 0), move || {
        let seen_view = Rc::clone(&seen_view);
        RouterProvider::new(NotifRoute::Home, |r| Text(format!("R:{}", r.to_path())))
            .with_deep_links(config())
            .with_service_slots(Arc::clone(&slots_view))
            .on_notification_event(move |_tap| {
                let nav = try_use_router::<NotifRoute>().expect("Navigator in hook");
                seen_view
                    .borrow_mut()
                    .push((nav.current_route(), nav.depth()));
                true
            })
    });
    let _ = surface.reconcile(FrameId(1));
    assert_eq!(*seen.borrow(), [(NotifRoute::Home, 1)]);
    assert!(live_texts(surface.store()).contains(&"R:/orders/9".to_owned()));

    // Tabs: both `use_router()` and `use_tab_navigator()` resolve inside the hook.
    show_and_click(&mem, "cold-tab", "myapp://app/chats/10");
    let tabs_seen: Rc<Cell<Option<(bool, bool)>>> = Rc::default();
    let tabs_seen_view = Rc::clone(&tabs_seen);
    let mut tabs = ReactiveSurface::new(SurfaceId::new(41, 0), move || {
        let tabs_seen_view = Rc::clone(&tabs_seen_view);
        Tabs::new(
            vec![
                TabSpec::new(Tab::Inbox, "inbox", NotifRoute::Home),
                TabSpec::new(Tab::Orders, "orders", NotifRoute::Order { id: 1 }),
            ],
            Tab::Inbox,
            |r| Text(format!("T:{}", r.to_path())),
        )
        .with_deep_links(config())
        .with_service_slots(Arc::clone(&slots))
        .on_notification_event(move |_tap| {
            tabs_seen_view.set(Some((
                try_use_router::<NotifRoute>().is_some(),
                try_use_tab_navigator::<Tab, NotifRoute>().is_some(),
            )));
            true
        })
    });
    let _ = tabs.reconcile(FrameId(1));
    assert_eq!(tabs_seen.get(), Some((true, true)));
    assert!(live_texts(tabs.store()).contains(&"T:/chats/10".to_owned()));
}

/// Backend whose `poll_events()` returns `count` records at once (more than any OS queue holds).
struct FloodBackend {
    inner: MemoryNotifications,
    count: usize,
}

impl NotificationsBackend for FloodBackend {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        self.inner.capabilities()
    }
    fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        self.inner.check_permission()
    }
    fn schedule_or_show(&self, request: NotificationRequest) -> Result<(), NvModStatus> {
        self.inner.schedule_or_show(request)
    }
    fn cancel_notification(&self, id: &str) -> Result<(), NvModStatus> {
        self.inner.cancel_notification(id)
    }
    fn cancel_all(&self) -> Result<(), NvModStatus> {
        self.inner.cancel_all()
    }
    fn cancel_all_package(&self) -> Result<(), NvModStatus> {
        self.inner.cancel_all_package()
    }
    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        self.inner.list_pending()
    }
    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        self.inner.list_delivered()
    }
    fn upsert_channel(&self, channel: NotificationChannelSpec) -> Result<(), NvModStatus> {
        self.inner.upsert_channel(channel)
    }
    fn delete_channel(&self, channel_id: &str) -> Result<(), NvModStatus> {
        self.inner.delete_channel(channel_id)
    }
    fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus> {
        self.inner.set_badge_count(count)
    }
    fn set_foreground_presentation(
        &self,
        policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        self.inner.set_foreground_presentation(policy)
    }
    fn current_push_registration(&self) -> Result<Option<PushRegistration>, NvModStatus> {
        self.inner.current_push_registration()
    }
    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        Ok((0..self.count)
            .map(|i| {
                record(
                    NotificationEventKind::Clicked,
                    &format!("n{i}"),
                    Some(&format!("myapp://app/orders/{i}")),
                )
            })
            .collect())
    }
    fn poll_push_messages(&self) -> Result<Vec<PushMessageRecord>, NvModStatus> {
        self.inner.poll_push_messages()
    }
}

impl NotificationsAsyncBackend for FloodBackend {
    fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.inner.request_permission(on_done)
    }
    fn register_push(
        &self,
        config: PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.inner.register_push(config, on_done)
    }
    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.inner.unregister_push(on_done)
    }
}

#[test]
fn drain_caps_each_poll_at_the_newest_max_pending_events_in_fifo_order() {
    let extra = 6;
    let flood = Arc::new(FloodBackend {
        inner: MemoryNotifications::new(),
        count: MAX_NOTIFICATION_PENDING_EVENTS + extra,
    });
    let slots = ServiceSlots::builder()
        .set_value(NotificationsService::new(flood))
        .build();
    let mut ids = Vec::new();
    let matched = drain_notification_routes::<NotifRoute>(&config(), None, Some(&slots), |tap| {
        ids.push(tap.event.id);
    });
    assert_eq!(matched, MAX_NOTIFICATION_PENDING_EVENTS);
    let expected: Vec<String> = (extra..MAX_NOTIFICATION_PENDING_EVENTS + extra)
        .map(|i| format!("n{i}"))
        .collect();
    assert_eq!(ids, expected);
}
