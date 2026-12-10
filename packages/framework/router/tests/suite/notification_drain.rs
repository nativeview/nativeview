//! Notification tap deep links (`drain::notification`): pure matching, bounded draining,
//! `ServiceSlots` fallback, and reactive `RouterProvider` / `Tabs` integration over a Direct-FFI
//! host (cold-launch queue, live `clicked` wake-ups, duplicate wake-ups, rebind, absent host).

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    FrameId, HostServiceId, InterfaceId, NvDirectEventSink, NvDirectHostEnv, NvModStatus,
    OwnedHostOps, SurfaceId, SurfaceToken, NV_DIRECT_ABI_VERSION,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::RuntimeApp;
use nativeview_host_services::ServiceSlots;
use nativeview_linking::{
    box_linking_host_ops, MemoryLinking, NvModLinkingHostOps, NV_MOD_LINKING_SCHEMA_HASH,
};
use nativeview_notifications::{
    box_notifications_host_ops, MemoryNotifications, NotificationAction, NotificationDataEntry,
    NotificationPermission, NotificationRequest, NotificationsBackend as _, NotificationsService,
    NvModNotificationsHostOps, NV_MOD_NOTIFICATIONS_SCHEMA_HASH,
};
use nativeview_router::view_ui::prelude::*;
use nativeview_view::{ReactiveSurface, Text};

define_routes! {
    pub enum NotifRoute {
        #[route("/", title = "Home")]
        Home,
        #[route("/chats/:id", title = "Chat")]
        Chat {
            id: u64,
            #[query]
            focus: Option<String>,
        },
        #[route("/orders/:id", title = "Order")]
        Order { id: u64 },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tab {
    Inbox,
    Orders,
}

fn config() -> DeepLinkConfig {
    DeepLinkConfig::new()
        .with_scheme("myapp")
        .with_scheme_host("app")
        .with_universal_host("example.com")
}

fn record(kind: NotificationEventKind, id: &str, url: Option<&str>) -> NotificationEventRecord {
    NotificationEventRecord {
        kind,
        id: id.to_owned(),
        action_id: None,
        action_index: None,
        reply_text: None,
        url: url.map(str::to_owned),
        data: Vec::new(),
        is_remote: false,
    }
}

fn granted() -> Arc<MemoryNotifications> {
    Arc::new(MemoryNotifications::with_permission(
        NotificationPermission::Granted,
    ))
}

/// Shows notification `id` linking to `url` (with a text-input action) and taps its body.
fn show_and_click(mem: &MemoryNotifications, id: &str, url: &str) {
    mem.schedule_or_show(request(id, url)).expect("show");
    mem.simulate_click(id, None).expect("click");
}

fn request(id: &str, url: &str) -> NotificationRequest {
    NotificationRequest::new(id, "New message")
        .url(url)
        .action(NotificationAction::text_input("reply", "Reply", "Message"))
        .data_entry("thread", "7")
}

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

/// Mock Direct-FFI host exposing notifications + linking ops over [`MemoryNotifications`] /
/// [`MemoryLinking`] (or no ops at all), recording every pushed notification event payload.
struct MockHost {
    mem: Arc<MemoryNotifications>,
    linking: Arc<MemoryLinking>,
    ops: Option<(
        OwnedHostOps<NvModNotificationsHostOps>,
        OwnedHostOps<NvModLinkingHostOps>,
    )>,
    pushed: Mutex<Vec<(u32, Vec<u8>)>>,
}

unsafe extern "C" fn get_ops(
    ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    // SAFETY: `ctx` is a live `Box<MockHost>` for the test duration.
    let host = unsafe { &*(ctx as *const MockHost) };
    let Some((notifications, linking)) = &host.ops else {
        return std::ptr::null();
    };
    if interface_id == InterfaceId(NV_MOD_NOTIFICATIONS_SERVICE_ID.raw())
        && schema_hash == NV_MOD_NOTIFICATIONS_SCHEMA_HASH
        && std::mem::size_of::<NvModNotificationsHostOps>() >= expected_size
    {
        return notifications.as_ptr().cast();
    }
    if interface_id == InterfaceId(NV_MOD_LINKING_SERVICE_ID.raw())
        && schema_hash == NV_MOD_LINKING_SCHEMA_HASH
        && std::mem::size_of::<NvModLinkingHostOps>() >= expected_size
    {
        return linking.as_ptr().cast();
    }
    std::ptr::null()
}

unsafe extern "C" fn capture(
    ctx: *mut c_void,
    _target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    payload: *const u8,
    len: usize,
) -> i32 {
    assert_eq!(service_id, NV_MOD_NOTIFICATIONS_SERVICE_ID);
    // SAFETY: `ctx` is a live `MockHost` for the test duration.
    let host = unsafe { &*(ctx as *const MockHost) };
    let bytes = if len == 0 {
        Vec::new()
    } else {
        // SAFETY: `payload..len` is valid for this synchronous emit call.
        unsafe { std::slice::from_raw_parts(payload, len) }.to_vec()
    };
    host.pushed.lock().expect("pushed").push((event_id, bytes));
    NvModStatus::Ok.as_i32()
}

impl MockHost {
    fn new(with_ops: bool) -> Box<Self> {
        let mem = granted();
        let linking = Arc::new(MemoryLinking::new());
        let ops = with_ops.then(|| {
            (
                box_notifications_host_ops(Arc::clone(&mem)),
                box_linking_host_ops(Arc::clone(&linking)),
            )
        });
        let host = Box::new(Self {
            mem,
            linking,
            ops,
            pushed: Mutex::new(Vec::new()),
        });
        host.mem.set_event_sink(Some(NvDirectEventSink {
            sink_ctx: (&*host as *const Self).cast_mut().cast(),
            emit_fn: Some(capture),
        }));
        host
    }

    fn env(&self) -> NvDirectHostEnv {
        NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: std::mem::size_of::<NvDirectHostEnv>() as u32,
            surface: SurfaceToken::new(SurfaceId::ROOT, 1),
            env_ctx: (self as *const Self).cast_mut().cast(),
            get_host_ops: Some(get_ops),
            alloc_async_slot: None,
            cancel_async_slot: None,
            async_done: None,
            wake: None,
        }
    }

    /// Takes every `(event_id, payload)` the host pushed since the last call.
    fn take_pushed(&self) -> Vec<(u32, Vec<u8>)> {
        std::mem::take(&mut *self.pushed.lock().expect("pushed"))
    }

    /// Replays every payload the host pushed since the last call onto `app`'s event bus, as the
    /// runtime's event sink would.
    fn deliver(&self, app: &mut ReactiveRuntimeApp) -> usize {
        let pushed = self.take_pushed();
        replay(app, &pushed);
        pushed.len()
    }
}

fn replay(app: &mut ReactiveRuntimeApp, pushed: &[(u32, Vec<u8>)]) {
    for (event_id, bytes) in pushed {
        app.dispatch_direct_event(NV_MOD_NOTIFICATIONS_SERVICE_ID, *event_id, 0, bytes);
    }
}

type Seen = Rc<RefCell<Vec<(String, NotificationEventKind, Option<NotifRoute>)>>>;

/// Mounts a `RouterProvider` with deep links + a recording `on_notification_event` hook that
/// skips navigation for inline replies, capturing the `Navigator` for depth checks.
fn router_app(nav_out: Rc<Cell<Option<Navigator<NotifRoute>>>>, seen: Seen) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::new(ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nav_out = Rc::clone(&nav_out);
        let seen = Rc::clone(&seen);
        RouterProvider::new(NotifRoute::Home, move |r| {
            nav_out.set(Some(use_router::<NotifRoute>()));
            Text(format!("R:{}", r.to_path()))
        })
        .with_deep_links(config())
        .on_notification_event(move |tap| {
            seen.borrow_mut().push((
                tap.event.id.clone(),
                tap.event.kind,
                tap.link.as_ref().map(|l| l.route.clone()),
            ));
            tap.event.kind != NotificationEventKind::Replied
        })
    }))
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

    // Two taps coalesced behind one wake-up route FIFO; the hook sees the inline reply (with
    // `reply_text`, `action_id`, `data`) and suppresses its navigation; dismissals wake the
    // observer but never route; unmatched URLs are ignored.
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
