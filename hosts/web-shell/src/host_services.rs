//! Thin `hosts/web-shell` composition wiring `nve-clipboard-web`, `nve-system-env-web`,
//! `nve-linking-web`, and `nve-haptics-web` through Direct-First Hybrid FFI
//! (`NVE_IFACE_DIRECT_HOST = 6` + [`ServiceSlots`]), while keeping lean [`HostCallbackBridge`]
//! (`NVE_IFACE_HOST = 5`) strictly for `SERVICE_WINDOW` (`METHOD_WINDOW_SET_INSPECTOR`) and
//! `NveChannelBus`, with microtask-deferred draining backed by `nve_backend_web::microtask`.

use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex};

use nve_abi::{
    NveDirectEventSink, NveDirectHostEnv, METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW,
};
use nve_clipboard::ClipboardBackend;
use nve_clipboard_web::WebClipboard;
use nve_desktop_menu::DesktopMenuBackend;
use nve_desktop_menu_web::WebDesktopMenu;
use nve_haptics::HapticsBackend;
use nve_haptics_web::WebHaptics;
use nve_host_services::{
    CompletionSink, HostCallbackBridge, HostEvent, HostServiceProvider, HostServiceRegistry,
    InvokeResult, ServiceError, ServiceSlots, TypedEventBus,
};
use nve_interop::NveChannelBus;
use nve_linking::LinkingBackend;
use nve_linking_web::WebLinking;
use nve_system_env::SystemEnvBackend;
use nve_system_env_web::{WebSystemEnv, WebThemeWatcher};

use crate::host_direct::{WebDirectCompletion, WebDirectEvent, WebDirectState};

/// Composite browser host-capability service bound to web-hosted NVE apps via Direct-First
/// `NVE_IFACE_DIRECT_HOST = 6` + [`ServiceSlots`] and lean `NVE_IFACE_HOST = 5` (`SERVICE_WINDOW`
/// / `SERVICE_CHANNEL`).
pub struct WebHostServices {
    registry: HostServiceRegistry,
    direct: Arc<WebDirectState>,
    slots: ServiceSlots,
    clipboard: Arc<WebClipboard>,
    system_env: Arc<WebSystemEnv>,
    pending_inspector: Mutex<Option<Option<u8>>>,
    inspector_wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl WebHostServices {
    /// Constructs a live browser [`WebHostServices`] registering clipboard, system-env,
    /// linking, haptics (Direct-FFI + `ServiceSlots`), and `NveChannelBus`.
    pub fn new() -> Arc<Self> {
        Self::with_components(Arc::new(WebClipboard::new()), Arc::new(WebSystemEnv::new()))
    }

    /// Constructs a deterministic headless [`WebHostServices`] for native host unit tests.
    pub fn headless(clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        Self::with_components(clipboard, system_env)
    }

    fn with_components(clipboard: Arc<WebClipboard>, system_env: Arc<WebSystemEnv>) -> Arc<Self> {
        let registry = HostServiceRegistry::new();
        let linking = Arc::new(WebLinking::new());
        let haptics = Arc::new(WebHaptics::new());
        let desktop_menu = Arc::new(WebDesktopMenu::new());
        let direct = WebDirectState::new(
            Arc::clone(&clipboard),
            Arc::clone(&system_env),
            Arc::clone(&linking),
            Arc::clone(&haptics),
            Arc::clone(&desktop_menu),
        );
        let slots = ServiceSlots::builder()
            .set::<dyn ClipboardBackend>(Arc::clone(&clipboard) as Arc<dyn ClipboardBackend>)
            .set::<dyn SystemEnvBackend>(Arc::clone(&system_env) as Arc<dyn SystemEnvBackend>)
            .set::<dyn LinkingBackend>(linking as Arc<dyn LinkingBackend>)
            .set::<dyn HapticsBackend>(haptics as Arc<dyn HapticsBackend>)
            .set::<dyn DesktopMenuBackend>(desktop_menu as Arc<dyn DesktopMenuBackend>)
            .build();
        Arc::new(Self {
            registry,
            direct,
            slots,
            clipboard,
            system_env,
            pending_inspector: Mutex::new(None),
            inspector_wake: Mutex::new(None),
        })
    }

    /// Builds a pinned lean C-ABI [`HostCallbackBridge`] (`NVE_IFACE_HOST = 5`) backed by this
    /// `Arc<WebHostServices>`.
    pub fn into_bridge(self: &Arc<Self>) -> HostCallbackBridge<Arc<Self>> {
        HostCallbackBridge::new(Arc::clone(self))
    }

    /// Returns the Direct-First `NveDirectHostEnv` (`NVE_IFACE_DIRECT_HOST = 6`) for this host.
    pub fn direct_env(&self) -> NveDirectHostEnv {
        self.direct.direct_env()
    }

    /// Returns the Direct-First event sink routing typed events into this host's queue.
    pub fn direct_event_sink(&self) -> NveDirectEventSink {
        self.direct.event_sink()
    }

    /// Returns the single-binary typed [`ServiceSlots`] snapshot for in-process callers.
    pub fn service_slots(&self) -> &ServiceSlots {
        &self.slots
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn direct_state(&self) -> &Arc<WebDirectState> {
        &self.direct
    }

    pub(crate) fn drain_direct_into(
        &self,
        completions_out: &mut Vec<WebDirectCompletion>,
        events_out: &mut Vec<WebDirectEvent>,
    ) -> usize {
        WebClipboard::reap_settled_closures();
        self.direct.drain_into(completions_out, events_out)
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

    /// Installs a live [`WebThemeWatcher`] emitting retained Direct-FFI `theme_changed` /
    /// `locale_changed` events into this host's [`NveDirectEventSink`].
    pub fn install_theme_watcher(&self) -> WebThemeWatcher {
        WebThemeWatcher::install(Arc::clone(&self.system_env), self.direct.event_sink())
    }

    /// Cancels all in-flight Direct-FFI & lean `NVE_IFACE_HOST = 5` async requests and drops
    /// pending browser Promise closures.
    pub fn cancel_pending(&self) -> usize {
        let direct_cancelled = self.direct.cancel_pending();
        let legacy_cancelled = self.registry.cancel_pending();
        self.clipboard.cancel_pending();
        direct_cancelled + legacy_cancelled
    }

    /// Drains all queued lean `NVE_IFACE_HOST = 5` (`SERVICE_WINDOW` / `SERVICE_CHANNEL`) records
    /// into a canonical `NveHostEventBatch` (`NVHB` v1) byte buffer.
    pub fn drain_host_event_batch(&self) -> Option<Vec<u8>> {
        WebClipboard::reap_settled_closures();
        self.registry.drain_host_event_batch()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn set_inspector_wake(&self, wake: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self
            .inspector_wake
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = wake;
    }

    pub fn take_pending_inspector(&self) -> Option<Option<u8>> {
        self.pending_inspector
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    fn handle_window_inspector(&self, request: &[u8]) -> Result<InvokeResult, ServiceError> {
        if request.len() > 1 {
            return Err(ServiceError::InvalidArg(
                "METHOD_WINDOW_SET_INSPECTOR expects 0 or 1 byte".to_owned(),
            ));
        }
        let bits = request.first().copied();
        *self
            .pending_inspector
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(bits);
        let wake = self
            .inspector_wake
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = wake {
            cb();
        }
        Ok(InvokeResult::Ready(Vec::new().into()))
    }
}

impl HostServiceProvider for WebHostServices {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id == SERVICE_WINDOW && method_id == METHOD_WINDOW_SET_INSPECTOR {
            return self.handle_window_inspector(request);
        }
        self.registry
            .invoke_raw_with_id(service_id, method_id, request_id, request)
    }

    fn invoke_raw_with_id_for_owner(
        &self,
        owner_tag: u64,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if service_id == SERVICE_WINDOW && method_id == METHOD_WINDOW_SET_INSPECTOR {
            return self.handle_window_inspector(request);
        }
        self.registry.invoke_raw_with_id_for_owner(
            owner_tag,
            service_id,
            method_id,
            request_id,
            request,
        )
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

    fn host_completion_sink(&self) -> Option<&CompletionSink> {
        Some(self.registry.completion_sink())
    }

    fn take_async_response(&self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        self.registry.take_async_response(request_id)
    }

    fn cancel_pending(&self) -> usize {
        self.cancel_pending()
    }

    fn discard_pending(&self) -> usize {
        let direct_cancelled = self.direct.cancel_pending();
        let discarded = self.registry.discard_pending();
        self.clipboard.cancel_pending();
        direct_cancelled + discarded
    }

    fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        self.registry.discard_pending_for_owner(owner_tag)
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) mod wasm_drain {
    use std::cell::{Cell, RefCell};
    #[cfg(feature = "dev")]
    use std::collections::HashMap;
    use std::rc::{Rc, Weak};
    #[cfg(feature = "dev")]
    use std::sync::Mutex;
    use std::sync::Arc;

    use nve_abi::NveHostEventBatchBuilder;
    #[cfg(feature = "dev")]
    use nve_backend_web::microtask::debug_microtask_counts;
    use nve_backend_web::microtask::{
        cancel_owner_microtasks, enqueue_macrotask, enqueue_microtask,
    };
    use nve_system_env_web::WebThemeWatcher;

    use super::WebHostServices;
    use crate::host_direct::{WebDirectCompletion, WebDirectEvent};
    use crate::session::WebAppSession;

    /// Microtask retries before yielding to macrotasks when `WebAppSession` is momentarily borrowed.
    const MICROTASK_BORROW_RETRY_LIMIT: u8 = 4;
    /// Hard retry cap preventing unbounded spinning if a session borrow is permanently stuck.
    const MAX_BORROW_RETRIES: u8 = 16;

    type WakeTrampoline = Box<dyn Fn(bool)>;
    #[cfg(feature = "dev")]
    type ProbeResultsMap = Arc<Mutex<HashMap<u64, Result<Option<String>, nve_abi::NveModStatus>>>>;

    thread_local! {
        static WAKE_TRAMPOLINES: RefCell<Vec<(usize, WakeTrampoline)>> =
            const { RefCell::new(Vec::new()) };
    }

    #[cfg(feature = "dev")]
    pub(crate) fn debug_drain_counts() -> (usize, usize, usize) {
        let (rust_tasks, js_tasks) = debug_microtask_counts();
        (
            rust_tasks,
            WAKE_TRAMPOLINES.with(|l| l.borrow().len()),
            js_tasks,
        )
    }

    /// Owns the live browser theme watcher, reusable batch/direct scratch buffers, and microtask
    /// drain guard for a mounted surface.
    pub(crate) struct WebHostRuntimeGuard {
        services: Arc<WebHostServices>,
        _theme_watcher: WebThemeWatcher,
        active: Rc<Cell<bool>>,
        #[cfg(feature = "dev")]
        probe_async: Arc<nve_abi::LocalAsyncTable>,
        #[cfg(feature = "dev")]
        probe_results: ProbeResultsMap,
    }

    impl WebHostRuntimeGuard {
        #[cfg(feature = "dev")]
        pub(crate) fn cached_scale_factor_x100(&self) -> u16 {
            self.services.system_env().current_theme().scale_factor_x100
        }

        #[cfg(feature = "dev")]
        pub(crate) fn cached_contrast_high(&self) -> bool {
            self.services.system_env().current_theme().contrast == nve_abi::ContrastLevel::High
        }

        #[cfg(feature = "dev")]
        pub(crate) fn debug_start_clipboard_read(&self) -> u64 {
            use nve_clipboard::{ClipboardAsyncBackend, DirectClipboardClient};
            let env = self.services.direct_env();
            // SAFETY: `self.services` stays alive for the lifetime of this guard and the
            // Direct-FFI client is dropped before returning.
            let Some(client) =
                (unsafe { DirectClipboardClient::from_env(env, Arc::clone(&self.probe_async)) })
            else {
                return 0;
            };
            match client.read_text_async(Box::new(|_| {})) {
                Some(req_id) if self.services.direct_state().in_flight_count() > 0 => req_id,
                _ => 0,
            }
        }

        #[cfg(feature = "dev")]
        pub(crate) fn debug_set_clipboard_shadow(&self, text: Option<String>) {
            self.services.clipboard().set_shadow_text(text);
        }

        /// Starts a clipboard read without letting `wasm_drain` consume it, or returns sync text.
        #[cfg(feature = "dev")]
        pub(crate) fn debug_clipboard_read_probe(&self) -> String {
            use nve_abi::NveModStatus;
            use nve_clipboard::ClipboardAsyncBackend;

            type ClipboardReadResult = Result<Option<String>, NveModStatus>;
            let sync_res: Arc<Mutex<Option<ClipboardReadResult>>> = Arc::new(Mutex::new(None));
            let tok_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
            let sync_cb = Arc::clone(&sync_res);
            let tok_cb = Arc::clone(&tok_slot);
            let results_cb = Arc::clone(&self.probe_results);

            let token = ClipboardAsyncBackend::read_text_async(
                self.services.clipboard().as_ref(),
                Box::new(move |res| {
                    let tok = *tok_cb.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(tok) = tok {
                        results_cb
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(tok, res);
                    } else {
                        *sync_cb.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
                    }
                }),
            );
            match token {
                None => {
                    let res = sync_res.lock().unwrap_or_else(|e| e.into_inner()).take();
                    match res {
                        Some(Ok(Some(t))) => format!("sync:{t}"),
                        Some(Ok(None)) | None => "sync-none".to_owned(),
                        Some(Err(st)) => format!("err:{}", st.as_i32()),
                    }
                }
                Some(tok) => {
                    *tok_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tok);
                    let already = sync_res.lock().unwrap_or_else(|e| e.into_inner()).take();
                    if let Some(already) = already {
                        self.probe_results
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(tok, already);
                    }
                    // Pause auto-drain so the E2E probe can inspect the resolved status directly.
                    self.active.set(false);
                    format!("pending:{tok}")
                }
            }
        }

        #[cfg(feature = "dev")]
        pub(crate) fn debug_take_clipboard_result(&self, request_id: u64) -> String {
            match self
                .probe_results
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&request_id)
            {
                None => "none".to_owned(),
                Some(Ok(Some(t))) => format!("ok:{t}"),
                Some(Ok(None)) => "ok-none".to_owned(),
                Some(Err(st)) => format!("err:{}", st.as_i32()),
            }
        }

        #[cfg(feature = "dev")]
        pub(crate) fn debug_arm_reentrant_unmount_on_ready(&self, surface_id: nve_abi::SurfaceId) {
            self.services
                .direct_state()
                .set_on_ready(Some(Arc::new(move || {
                    crate::wasm_api::teardown_surface_reentrant(surface_id);
                })));
        }

        pub(crate) fn install(
            services: Arc<WebHostServices>,
            session: Weak<RefCell<WebAppSession>>,
            host_theme_override: crate::wasm_appearance::HostThemeOverride,
        ) -> Self {
            let active = Rc::new(Cell::new(true));
            let scheduled = Rc::new(Cell::new(false));
            let borrow_retries = Rc::new(Cell::new(0u8));
            let batch_builder = Rc::new(RefCell::new(NveHostEventBatchBuilder::with_capacity(
                1024,
            )));
            let direct_completions = Rc::new(RefCell::new(Vec::<WebDirectCompletion>::with_capacity(
                16,
            )));
            let direct_events = Rc::new(RefCell::new(Vec::<WebDirectEvent>::with_capacity(16)));
            let theme_watcher = services.install_theme_watcher();
            let owner_key = Arc::as_ptr(&services) as usize;

            let active_for_wake = Rc::clone(&active);
            let scheduled_for_wake = Rc::clone(&scheduled);
            let retries_for_wake = Rc::clone(&borrow_retries);
            let services_for_wake = Arc::clone(&services);
            let builder_for_wake = Rc::clone(&batch_builder);
            let comps_for_wake = Rc::clone(&direct_completions);
            let events_for_wake = Rc::clone(&direct_events);
            let theme_override_for_wake = Rc::clone(&host_theme_override);

            let schedule_drain = move |use_macrotask: bool| {
                if !active_for_wake.get() || scheduled_for_wake.replace(true) {
                    return;
                }
                let active_inner = Rc::clone(&active_for_wake);
                let scheduled_inner = Rc::clone(&scheduled_for_wake);
                let retries_inner = Rc::clone(&retries_for_wake);
                let services_inner = Arc::clone(&services_for_wake);
                let builder_inner = Rc::clone(&builder_for_wake);
                let comps_inner = Rc::clone(&comps_for_wake);
                let events_inner = Rc::clone(&events_for_wake);
                let theme_override_inner = Rc::clone(&theme_override_for_wake);
                let session_inner = session.clone();
                let run = move || {
                    scheduled_inner.set(false);
                    if !active_inner.get() {
                        return;
                    }
                    let Some(session_rc) = session_inner.upgrade() else {
                        return;
                    };
                    match session_rc.try_borrow_mut() {
                        Ok(mut guard) => {
                            retries_inner.set(0);
                            if let Some(cmd) = services_inner.take_pending_inspector() {
                                match cmd {
                                    Some(bits) => {
                                        let _ = guard.set_inspector_flags_synced(
                                            nve_inspector_web::InspectorFlags::from_bits_truncate(bits),
                                        );
                                    }
                                    None => {
                                        let _ = guard.toggle_inspector_synced();
                                    }
                                }
                            }
                            let mut builder = builder_inner.borrow_mut();
                            builder.clear();
                            if let Ok(written) = services_inner
                                .completion_sink()
                                .drain_batch_into(&mut builder)
                                && written > 0
                            {
                                let _ = guard.dispatch_host_events(builder.as_bytes());
                            }
                            drop(builder);

                            let mut comps = comps_inner.borrow_mut();
                            let mut evs = events_inner.borrow_mut();
                            comps.clear();
                            evs.clear();
                            if services_inner.drain_direct_into(&mut comps, &mut evs) > 0 {
                                crate::wasm_appearance::apply_host_theme_override_to_events(
                                    &services_inner,
                                    &theme_override_inner,
                                    &mut evs,
                                );
                                let _ = guard.dispatch_direct_items(&comps, &evs);
                            }
                            drop(evs);
                            drop(comps);

                            if services_inner.completion_sink().queued_count() > 0
                                || services_inner.direct_state().has_queued()
                            {
                                invoke_wake_trampoline(owner_key, false);
                            }
                        }
                        Err(_) => {
                            let next = retries_inner.get().saturating_add(1);
                            retries_inner.set(next);
                            if next < MAX_BORROW_RETRIES {
                                let yield_macro = next >= MICROTASK_BORROW_RETRY_LIMIT;
                                invoke_wake_trampoline(owner_key, yield_macro);
                            }
                        }
                    }
                };
                if use_macrotask {
                    enqueue_macrotask(owner_key, run);
                } else {
                    enqueue_microtask(owner_key, run);
                }
            };

            WAKE_TRAMPOLINES.with(|list| {
                let mut guard = list.borrow_mut();
                guard.retain(|(k, _)| *k != owner_key);
                guard.push((owner_key, Box::new(schedule_drain)));
            });
            services.direct_state().set_on_ready(Some(Arc::new(move || {
                invoke_wake_trampoline(owner_key, false);
            })));
            services.completion_sink().set_on_ready(Some(Arc::new(move || {
                invoke_wake_trampoline(owner_key, false);
            })));
            services.set_inspector_wake(Some(Arc::new(move || {
                invoke_wake_trampoline(owner_key, false);
            })));

            Self {
                services,
                _theme_watcher: theme_watcher,
                active,
                #[cfg(feature = "dev")]
                probe_async: Arc::new(nve_abi::LocalAsyncTable::new()),
                #[cfg(feature = "dev")]
                probe_results: Arc::new(Mutex::new(HashMap::new())),
            }
        }
    }

    impl Drop for WebHostRuntimeGuard {
        fn drop(&mut self) {
            self.active.set(false);
            let owner_key = Arc::as_ptr(&self.services) as usize;
            self.services.direct_state().set_on_ready(None);
            self.services.completion_sink().set_on_ready(None);
            self.services.set_inspector_wake(None);
            WAKE_TRAMPOLINES.with(|list| {
                list.borrow_mut().retain(|(k, _)| *k != owner_key);
            });
            cancel_owner_microtasks(owner_key);
            let _ = self.services.cancel_pending();
        }
    }

    fn invoke_wake_trampoline(owner_key: usize, use_macrotask: bool) {
        WAKE_TRAMPOLINES.with(|list| {
            if let Some((_, f)) = list.borrow().iter().find(|(k, _)| *k == owner_key) {
                f(use_macrotask);
            }
        });
    }
}

#[cfg(test)]
mod inspector_service_tests {
    use super::*;

    #[test]
    fn web_host_services_validates_window_set_inspector_payload() {
        let services = WebHostServices::new();

        // 0-byte payload queues toggle (`Some(None)`).
        assert!(matches!(
            services.invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[]),
            Ok(InvokeResult::Ready(bytes)) if bytes.is_empty()
        ));
        assert_eq!(services.take_pending_inspector(), Some(None));

        // 1-byte payload queues explicit flag bits (`Some(Some(bits))`).
        assert!(matches!(
            services.invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[0x03]),
            Ok(InvokeResult::Ready(bytes)) if bytes.is_empty()
        ));
        assert_eq!(services.take_pending_inspector(), Some(Some(0x03)));

        // >1-byte payload returns `ServiceError::InvalidArg` without mutating pending state.
        let err = services
            .invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[1, 2])
            .expect_err("multi-byte inspector payload must be rejected");
        assert!(
            matches!(err, ServiceError::InvalidArg(_)),
            "expected InvalidArg, got {err:?}"
        );
        assert_eq!(services.take_pending_inspector(), None);
    }
}
