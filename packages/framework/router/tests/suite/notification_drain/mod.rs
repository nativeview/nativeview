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
        foreground: true,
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
/// always allows navigation (background inline replies stay put on their own), capturing the
/// `Navigator` for depth checks.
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
            true
        })
    }))
}

mod background;
mod lifecycle;
mod routing;
