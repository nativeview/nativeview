//! Thin `hosts/web-shell` composition wiring `nve-clipboard-web`, `nve-system-env-web`,
//! `nve-linking-web`, `nve-haptics-web`, and `NveChannelBus` through [`HostCallbackBridge`]
//! (`NVE_IFACE_HOST = 5`) with microtask-deferred `NveHostEventBatch` flushing.

use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex};

use nve_clipboard_web::WebClipboard;
use nve_haptics_web::WebHaptics;
use nve_host_services::{
    CompletionSink, HostCallbackBridge, HostEvent, HostServiceProvider, HostServiceRegistry,
    InvokeResult, ServiceError, TypedEventBus,
};
use nve_interop::NveChannelBus;
use nve_linking_web::WebLinking;
use nve_system_env_web::{WebSystemEnv, WebThemeWatcher};

/// Composite browser host-capability service bound to web-hosted NVE apps via
/// [`HostCallbackBridge<Arc<WebHostServices>>`] (`NVE_IFACE_HOST = 5`).
pub struct WebHostServices {
    registry: HostServiceRegistry,
    clipboard: Arc<WebClipboard>,
    system_env: Arc<WebSystemEnv>,
}

impl WebHostServices {
    /// Constructs a live browser [`WebHostServices`] registering clipboard, system-env,
    /// linking, haptics, and `NveChannelBus`.
    pub fn new() -> Arc<Self> {
        Self::with_components(Arc::new(WebClipboard::new()), Arc::new(WebSystemEnv::new()))
    }

    /// Constructs a deterministic headless [`WebHostServices`] for native host unit tests.
    pub fn headless(clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        Self::with_components(clipboard, system_env)
    }

    fn with_components(clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        let registry = HostServiceRegistry::new();
        registry.register_arc(clipboard.clone());
        registry.register_arc(system_env.clone());
        registry.register(WebLinking::new());
        registry.register(WebHaptics::new());
        Arc::new(Self {
            registry,
            clipboard,
            system_env,
        })
    }

    /// Builds a pinned C-ABI [`HostCallbackBridge`] backed by this `Arc<WebHostServices>`.
    pub fn into_bridge(self: &Arc<Self>) -> HostCallbackBridge<Arc<Self>> {
        HostCallbackBridge::new(Arc::clone(self))
    }

    pub fn clipboard(&self) -> &Arc<WebClipboard> {
        &self.clipboard
    }

    pub fn system_env(&self) -> &Arc<WebSystemEnv> {
        &self.system_env
    }

    pub fn channel_bus(&self) -> Arc<Mutex<NveChannelBus>> {
        self.registry.channel_bus()
    }

    pub fn completion_sink(&self) -> &CompletionSink {
        self.registry.completion_sink()
    }

    /// Installs a live [`WebThemeWatcher`] feeding `SERVICE_SYSTEM_ENV` `Push` records into
    /// this service's [`CompletionSink`].
    pub fn install_theme_watcher(&self) -> WebThemeWatcher {
        WebThemeWatcher::install(
            Arc::clone(&self.system_env),
            self.registry.completion_sink().clone(),
        )
    }

    /// Cancels all in-flight async requests and drops pending browser Promise closures.
    pub fn cancel_pending(&self) -> usize {
        self.clipboard.cancel_pending();
        self.registry.cancel_pending()
    }

    /// Drains all queued async `Response`, `Push`, and `Channel` records into a canonical
    /// `NveHostEventBatch` (`NVHB` v1) byte buffer.
    pub fn drain_host_event_batch(&self) -> Option<Vec<u8>> {
        WebClipboard::reap_settled_closures();
        self.registry.drain_host_event_batch()
    }
}

impl HostServiceProvider for WebHostServices {
    fn invoke_raw(
        &self,
        service_id: u32,
        method_id: u32,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        self.registry.invoke_raw(service_id, method_id, request)
    }

    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        self.registry
            .invoke_raw_with_id(service_id, method_id, request_id, request)
    }

    fn typed_service(
        &self,
        service_id: u32,
        method_id: u32,
        type_id: TypeId,
    ) -> Option<Arc<dyn Any + Send + Sync>> {
        self.registry.typed_service(service_id, method_id, type_id)
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), ServiceError> {
        self.registry.channel_publish(channel_id, retain, payload)
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        self.registry.poll_host_events()
    }

    fn typed_event_bus(&self) -> Option<&TypedEventBus> {
        self.registry.typed_event_bus()
    }

    fn take_async_response(&self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        self.registry.take_async_response(request_id)
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) mod wasm_drain {
    use std::cell::{Cell, RefCell};
    use std::rc::{Rc, Weak};
    use std::sync::Arc;

    use nve_system_env_web::WebThemeWatcher;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;

    use super::WebHostServices;
    use crate::session::WebAppSession;

    #[wasm_bindgen(inline_js = "
const pendingMicrotasks = new Map();
export function nve_web_queue_microtask(id, cb) {
  pendingMicrotasks.set(id, cb);
  const run = () => {
    const fn = pendingMicrotasks.get(id);
    if (!fn) return;
    pendingMicrotasks.delete(id);
    try { fn(); } catch (_) {}
  };
  if (typeof queueMicrotask === 'function') {
    queueMicrotask(run);
  } else {
    Promise.resolve().then(run);
  }
}
export function nve_web_cancel_microtask(id) {
  pendingMicrotasks.delete(id);
}
")]
    extern "C" {
        fn nve_web_queue_microtask(id: f64, cb: &JsValue);
        fn nve_web_cancel_microtask(id: f64);
    }

    type WakeTrampoline = Box<dyn Fn()>;

    struct MicrotaskSlot {
        task_id: u64,
        owner_key: usize,
        _cb: Closure<dyn FnMut()>,
    }

    thread_local! {
        static NEXT_TASK_ID: Cell<u64> = const { Cell::new(1) };
        static PENDING_TASKS: RefCell<Vec<MicrotaskSlot>> = const { RefCell::new(Vec::new()) };
        static SETTLED_TASKS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
        static WAKE_TRAMPOLINES: RefCell<Vec<(usize, WakeTrampoline)>> =
            const { RefCell::new(Vec::new()) };
    }

    fn reap_settled_tasks() {
        let settled = SETTLED_TASKS.with(|v| std::mem::take(&mut *v.borrow_mut()));
        if settled.is_empty() {
            return;
        }
        PENDING_TASKS.with(|list| {
            list.borrow_mut()
                .retain(|slot| !settled.contains(&slot.task_id));
        });
    }

    fn enqueue_microtask(owner_key: usize, f: impl FnOnce() + 'static) {
        reap_settled_tasks();
        let id = NEXT_TASK_ID.with(|c| {
            let v = c.get();
            c.set(v.wrapping_add(1).max(1));
            v
        });
        let cb = Closure::once(move || {
            f();
            SETTLED_TASKS.with(|v| v.borrow_mut().push(id));
        });
        nve_web_queue_microtask(id as f64, cb.as_ref());
        PENDING_TASKS.with(|list| {
            list.borrow_mut().push(MicrotaskSlot {
                task_id: id,
                owner_key,
                _cb: cb,
            });
        });
    }

    fn cancel_owner_microtasks(owner_key: usize) {
        reap_settled_tasks();
        let ids: Vec<u64> = PENDING_TASKS.with(|list| {
            list.borrow()
                .iter()
                .filter_map(|s| (s.owner_key == owner_key).then_some(s.task_id))
                .collect()
        });
        for id in &ids {
            nve_web_cancel_microtask(*id as f64);
        }
        PENDING_TASKS.with(|list| {
            list.borrow_mut().retain(|s| s.owner_key != owner_key);
        });
    }

    /// Owns the live browser theme watcher and microtask drain guard for a mounted surface.
    pub(crate) struct WebHostRuntimeGuard {
        services: Arc<WebHostServices>,
        _theme_watcher: WebThemeWatcher,
        active: Rc<Cell<bool>>,
    }

    impl WebHostRuntimeGuard {
        pub(crate) fn install(
            services: Arc<WebHostServices>,
            session: Weak<RefCell<WebAppSession>>,
        ) -> Self {
            let active = Rc::new(Cell::new(true));
            let scheduled = Rc::new(Cell::new(false));
            let theme_watcher = services.install_theme_watcher();
            let owner_key = Arc::as_ptr(&services) as usize;

            let active_for_wake = Rc::clone(&active);
            let scheduled_for_wake = Rc::clone(&scheduled);
            let services_for_wake = Arc::clone(&services);

            let schedule_drain = move || {
                if !active_for_wake.get() || scheduled_for_wake.replace(true) {
                    return;
                }
                let active_inner = Rc::clone(&active_for_wake);
                let scheduled_inner = Rc::clone(&scheduled_for_wake);
                let services_inner = Arc::clone(&services_for_wake);
                let session_inner = session.clone();
                enqueue_microtask(owner_key, move || {
                    scheduled_inner.set(false);
                    if !active_inner.get() {
                        return;
                    }
                    let Some(session_rc) = session_inner.upgrade() else {
                        return;
                    };
                    match session_rc.try_borrow_mut() {
                        Ok(mut guard) => {
                            if let Some(batch) = services_inner.drain_host_event_batch() {
                                let _ = guard.dispatch_host_events(&batch);
                            }
                        }
                        Err(_) => {
                            // Session momentarily borrowed; re-arm wake so records flush next microtask.
                            invoke_wake_trampoline(owner_key);
                        }
                    }
                });
            };

            WAKE_TRAMPOLINES.with(|list| {
                let mut guard = list.borrow_mut();
                guard.retain(|(k, _)| *k != owner_key);
                guard.push((owner_key, Box::new(schedule_drain)));
            });
            services.completion_sink().set_on_ready(Some(Arc::new(move || {
                invoke_wake_trampoline(owner_key);
            })));

            Self {
                services,
                _theme_watcher: theme_watcher,
                active,
            }
        }
    }

    impl Drop for WebHostRuntimeGuard {
        fn drop(&mut self) {
            self.active.set(false);
            let owner_key = Arc::as_ptr(&self.services) as usize;
            self.services.completion_sink().set_on_ready(None);
            WAKE_TRAMPOLINES.with(|list| {
                list.borrow_mut().retain(|(k, _)| *k != owner_key);
            });
            cancel_owner_microtasks(owner_key);
            let _ = self.services.cancel_pending();
        }
    }

    fn invoke_wake_trampoline(owner_key: usize) {
        WAKE_TRAMPOLINES.with(|list| {
            if let Some((_, f)) = list.borrow().iter().find(|(k, _)| *k == owner_key) {
                f();
            }
        });
    }
}
