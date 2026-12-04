//! End-to-end Direct-First (`NV_IFACE_DIRECT_HOST = 6`) and lean `NV_IFACE_HOST = 5` tests for
//! `hosts/web-shell`: `WebHostServices`, `WebThemeWatcher` retained Direct-FFI events reaching
//! Studio & KitchenSink, Direct-FFI `DirectClipboardClient`/`DirectLinkingClient`/
//! `DirectHapticsClient`, async `Pending` cancellation on unbind, and `WebAppSession` drop-order
//! safety.

#[cfg(all(feature = "app-studio", feature = "app-kitchen-sink"))]
mod suite {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use nativeview_abi::{
        ColorScheme, HostServiceId, LocalAsyncTable, NvHostCallbacks, NvHostEventBatchBuilder,
        NvHostStatus, NvModStatus, NV_DIRECT_EVENT_FLAG_RETAINED,
    };
    use nativeview_backend_web::WebBackend;
    use nativeview_clipboard::spec::ClipboardBackend as DirectClipboardOps;
    use nativeview_clipboard::DirectClipboardClient;
    use nativeview_clipboard_web::WebClipboard;
    use nativeview_engine::{NvApp, Viewport};
    use nativeview_example_kitchen_sink::KitchenSinkModule;
    use nativeview_haptics::spec::HapticsBackend as DirectHapticsOps;
    use nativeview_haptics::DirectHapticsClient;
    use nativeview_host_services::{
        FfiHostServices, HostCallbackBridge, HostEvent, HostPushEvent, HostServiceProvider,
        InvokeResult, MemoryHostServices, ServiceError,
    };
    use nativeview_linking::spec::LinkingBackend as DirectLinkingOps;
    use nativeview_linking::DirectLinkingClient;
    use nativeview_studio_workspace::StudioWorkspaceModule;
    use nativeview_system_env::{
        RawThemeSnapshot, SystemEnvThemeChangedEvent, NV_MOD_SYSTEM_ENV_SERVICE_ID,
    };
    use nativeview_system_env_web::{
        locale_from_browser_fields, theme_from_media_flags, LocaleSnapshot, ThemeSnapshot,
        WebSystemEnv, EVENT_THEME_CHANGED,
    };

    use crate::host_services::WebHostServices;
    use crate::session::{WebAppSession, WebAppSessionExt, DEFAULT_SURFACE_ID};

    const TEST_CUSTOM_SERVICE_A: u32 = 0x1001;
    const TEST_CUSTOM_SERVICE_B: u32 = 0x1002;

    #[test]
    fn web_host_services_binds_studio_delivers_direct_theme_events_and_drops_safely() {
        let clip = Arc::new(WebClipboard::headless());
        let initial_light = theme_from_media_flags(false, false, false, false, 2.0, 1.0);
        let env = Arc::new(WebSystemEnv::with_initial(
            initial_light,
            LocaleSnapshot::default(),
        ));
        let web_host = WebHostServices::headless(clip, env);
        let watcher = web_host.install_theme_watcher();

        let vp = Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 2.0,
        };
        let mut session =
            WebAppSession::new_studio_workspace(DEFAULT_SURFACE_ID, WebBackend::new(), vp);
        session.bind_web_host_services(Arc::clone(&web_host));
        session.render_initial().expect("initial studio render");
        let html_light = session.render_html();
        assert!(
            html_light.contains("Light | en-US"),
            "binding WebHostServices must sync initial browser Light theme into Studio"
        );

        // Trigger a live browser matchMedia theme transition -> Direct-FFI retained event.
        let dark = theme_from_media_flags(true, true, true, false, 2.0, 1.5);
        watcher.notify_theme_change(dark);
        let timing = session
            .drain_direct_host_events(&web_host)
            .expect("drain direct theme event ok");
        assert!(
            timing.is_some(),
            "Studio must re-render on Direct-FFI theme_changed event"
        );
        let html_dark = session.render_html();
        assert!(
            html_dark.contains("Dark | en-US"),
            "Studio must reflect Dark theme pushed via Direct-FFI event"
        );

        // Live locale push (EVENT_LOCALE_CHANGED) re-renders Studio with updated locale tag.
        let de_locale = locale_from_browser_fields("de-DE", Some("Europe/Berlin"), true);
        watcher.notify_locale_change(de_locale);
        assert!(
            session
                .drain_direct_host_events(&web_host)
                .expect("drain direct locale event")
                .is_some(),
            "Studio must re-render on Direct-FFI locale_changed event"
        );
        assert!(
            session.render_html().contains("Dark | de-DE"),
            "Studio must reflect de-DE locale pushed via Direct-FFI event"
        );

        // Raw 12-byte ThemeSnapshot passed to lean `dispatch_host_events` MUST be ignored.
        let raw_12 = initial_light.to_repr_c_bytes();
        let ignored = session
            .dispatch_host_events(&raw_12)
            .expect("malformed non-batch must not error");
        assert!(
            ignored.is_none(),
            "non-NVHB 12-byte slice must never be sniffed as ThemeSnapshot"
        );

        // Binding an identical WebHostServices returns dirty=false (no redundant hydration render),
        // and swapping to raw bind_host(Some(...)) releases the previous owned bridge cleanly.
        assert!(
            !session.bind_web_host_services(Arc::clone(&web_host)),
            "binding matching env must not dirty Studio"
        );
        let raw_noop = NvHostCallbacks {
            host_ctx: std::ptr::null_mut(),
            invoke: None,
            channel_publish: None,
        };
        let _ = session.bind_host(Some(raw_noop));
        assert_eq!(
            Arc::strong_count(&web_host),
            1,
            "bind_host(Some(...)) must drop previously owned WebHostServices bridge immediately"
        );

        // Dropping session unbinds Studio before releasing WebHostServices.
        drop(watcher);
        drop(session);
        assert_eq!(Arc::strong_count(&web_host), 1);
    }

    #[test]
    fn web_host_services_direct_clipboard_linking_haptics_and_drop_order() {
        use nativeview_host_services::{
            CompletionSink, HandlerReply, HostServiceHandler, HostServiceRegistry,
        };

        let clip = Arc::new(WebClipboard::headless());
        let env = Arc::new(WebSystemEnv::with_initial(
            ThemeSnapshot::default(),
            LocaleSnapshot::default(),
        ));
        let web_host = WebHostServices::headless(Arc::clone(&clip), env);
        let direct_env = web_host.direct_env();
        let local_async = Arc::new(LocalAsyncTable::new());

        // Clipboard round-trip over Direct-FFI (`NV_IFACE_DIRECT_HOST = 6`).
        // SAFETY: `web_host` stays alive for the duration of these client calls.
        let clip_client = unsafe {
            DirectClipboardClient::from_env(direct_env, Arc::clone(&local_async))
                .expect("resolve DirectClipboardClient")
        };
        clip_client.write_text("hello direct web").unwrap();
        assert!(clip_client.has_text().unwrap());
        assert_eq!(
            clip_client.read_text().unwrap().as_deref(),
            Some("hello direct web")
        );
        clip_client.clear().unwrap();
        assert!(!clip_client.has_text().unwrap());

        // Linking allowlist + rejection over Direct-FFI.
        // SAFETY: `web_host` stays alive for the duration of these client calls.
        let linking = unsafe {
            DirectLinkingClient::from_env(direct_env, Arc::clone(&local_async))
                .expect("resolve DirectLinkingClient")
        };
        assert!(linking.can_open_url("https://nv.dev").unwrap());
        assert!(!linking.can_open_url("javascript:alert(1)").unwrap());
        assert_eq!(
            linking.open_url("file:///etc/passwd"),
            Err(NvModStatus::InvalidArg)
        );

        // Haptics returns Unsupported cleanly on non-browser host over Direct-FFI.
        // SAFETY: `web_host` stays alive for the duration of these client calls.
        let haptics = unsafe {
            DirectHapticsClient::from_env(direct_env, Arc::clone(&local_async))
                .expect("resolve DirectHapticsClient")
        };
        assert_eq!(haptics.selection(), Err(NvModStatus::Unsupported));

        // Desktop menu resolves over Direct-FFI and honestly reports all-false Web capabilities.
        use nativeview_desktop_menu::spec::DesktopMenuBackend as DirectDesktopMenuOps;
        use nativeview_desktop_menu::{DesktopMenuCapabilities, DirectDesktopMenuClient};
        // SAFETY: `web_host` stays alive for the duration of these client calls.
        let desktop_menu = unsafe {
            DirectDesktopMenuClient::from_env(direct_env, Arc::clone(&local_async))
                .expect("resolve DirectDesktopMenuClient")
        };
        assert_eq!(
            desktop_menu.capabilities().expect("web desktop menu caps"),
            DesktopMenuCapabilities::default()
        );
        assert_eq!(
            desktop_menu.remove_tray_icon(1),
            Err(NvModStatus::Unsupported)
        );

        // Async Pending handler over lean C ABI bridge (`NV_IFACE_HOST = 5`) + cancellation.
        struct PendingCustomHandler;
        impl HostServiceHandler for PendingCustomHandler {
            fn service_id(&self) -> u32 {
                TEST_CUSTOM_SERVICE_A
            }
            fn handle(
                &self,
                _: u32,
                _: u64,
                _: &[u8],
                _: &CompletionSink,
            ) -> Result<HandlerReply, ServiceError> {
                Ok(HandlerReply::Pending)
            }
        }
        let async_reg = Arc::new(HostServiceRegistry::new().with_handler(PendingCustomHandler));
        let async_bridge = HostCallbackBridge::new(Arc::clone(&async_reg));
        let async_ffi = FfiHostServices::with_callbacks(async_bridge.callbacks());

        let cb_results = Arc::new(Mutex::new(Vec::new()));
        let cb_clone = Arc::clone(&cb_results);
        let req_id = async_ffi
            .invoke_with_callback(TEST_CUSTOM_SERVICE_A, 1, &[], move |res| {
                cb_clone.lock().unwrap().push(res);
            })
            .unwrap()
            .expect("custom async service must return Pending");
        assert_eq!(async_reg.completion_sink().in_flight_count(), 1);
        assert_eq!(async_reg.cancel_pending(), 1);
        let cancel_batch = async_reg
            .drain_host_event_batch()
            .expect("cancelled batch");
        let stats = async_ffi.ingest_batch(&cancel_batch).unwrap();
        assert_eq!(stats.responses, 1);
        assert_eq!(
            cb_results.lock().unwrap().as_slice(),
            &[Err(ServiceError::Cancelled)]
        );
        assert_eq!(async_ffi.take_async_response(req_id), None);

        // Verify WebAppSession drops KitchenSink unbinding BEFORE bridge drops by observing
        // `!bridge_dropped` inside a real `Pending` call's `Cancelled` callback triggered on drop.
        struct DropOrderProvider {
            bridge_dropped: Arc<AtomicBool>,
        }
        impl Drop for DropOrderProvider {
            fn drop(&mut self) {
                self.bridge_dropped.store(true, Ordering::SeqCst);
            }
        }
        impl HostServiceProvider for DropOrderProvider {
            fn invoke_raw_with_id(
                &self,
                _service_id: u32,
                _method_id: u32,
                request_id: u64,
                _request: &[u8],
            ) -> Result<InvokeResult, ServiceError> {
                assert!(
                    !self.bridge_dropped.load(Ordering::SeqCst),
                    "provider invoked after drop!"
                );
                Ok(InvokeResult::Pending { request_id })
            }
            fn channel_publish(&self, _: u32, _: bool, _: &[u8]) -> Result<(), ServiceError> {
                Ok(())
            }
            fn poll_host_events(&self) -> Vec<HostEvent> {
                Vec::new()
            }
        }

        let dropped = Arc::new(AtomicBool::new(false));
        let callback_fired = Arc::new(AtomicUsize::new(0));
        let vp = Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        };
        let mut ks = WebAppSession::new_kitchen_sink(DEFAULT_SURFACE_ID, WebBackend::new(), vp);
        ks.bind_host_bridge(HostCallbackBridge::new(DropOrderProvider {
            bridge_dropped: Arc::clone(&dropped),
        }));
        ks.render_initial().expect("kitchen-sink render");

        let dropped_in_cb = Arc::clone(&dropped);
        let fired_in_cb = Arc::clone(&callback_fired);
        let pending_id = ks
            .kitchen_sink_host_services()
            .expect("kitchen sink host services")
            .invoke_with_callback(TEST_CUSTOM_SERVICE_A, 1, &[], move |res| {
                assert_eq!(res, Err(ServiceError::Cancelled));
                assert!(
                    !dropped_in_cb.load(Ordering::SeqCst),
                    "host bridge MUST stay alive until app unbind cancels pending callbacks"
                );
                fired_in_cb.fetch_add(1, Ordering::SeqCst);
            })
            .expect("invoke_with_callback ok")
            .expect("must return Pending");
        assert!(pending_id >= 1);
        assert!(!dropped.load(Ordering::SeqCst));
        drop(ks);
        assert_eq!(
            callback_fired.load(Ordering::SeqCst),
            1,
            "pending callback must fire exactly once on WebAppSession drop"
        );
        assert!(dropped.load(Ordering::SeqCst));

        // Verify ColorScheme sanity from theme_from_media_flags.
        assert_eq!(
            theme_from_media_flags(true, false, false, false, 1.0, 1.0).color_scheme,
            Some(ColorScheme::Dark)
        );
    }

    #[test]
    fn thousand_direct_theme_pushes_do_not_leak_queues_and_custom_pushes_survive_studio_ingest() {
        let host_mem = MemoryHostServices::new();
        let bridge = HostCallbackBridge::new(host_mem);
        let cbs = bridge.callbacks();

        let mut ks = KitchenSinkModule::create(DEFAULT_SURFACE_ID);
        ks.bind_host(Some(cbs));
        let mut studio = StudioWorkspaceModule::create(DEFAULT_SURFACE_ID);
        studio.bind_host(Some(cbs));
        assert!(studio.host_services().is_ffi_bound());

        let dark_ev = SystemEnvThemeChangedEvent {
            snapshot: RawThemeSnapshot::from(theme_from_media_flags(
                true, false, false, false, 2.0, 1.5,
            )),
        };
        let light_ev = SystemEnvThemeChangedEvent {
            snapshot: RawThemeSnapshot::from(theme_from_media_flags(
                false, false, false, false, 2.0, 1.0,
            )),
        };
        let dark = nativeview_abi::codec::try_write_fixed::<12>(|w| {
            nativeview_abi::codec::NvEncode::encode(&dark_ev, w)
        })
        .unwrap();
        let light = nativeview_abi::codec::try_write_fixed::<12>(|w| {
            nativeview_abi::codec::NvEncode::encode(&light_ev, w)
        })
        .unwrap();

        for i in 0..1_000usize {
            let payload = if i % 2 == 0 { &dark } else { &light };
            let _ = ks.dispatch_direct_event(
                NV_MOD_SYSTEM_ENV_SERVICE_ID,
                EVENT_THEME_CHANGED,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                payload,
            );
            let _ = studio.dispatch_direct_event(
                NV_MOD_SYSTEM_ENV_SERVICE_ID,
                EVENT_THEME_CHANGED,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                payload,
            );
        }

        assert_eq!(
            ks.host_services().typed_events().queued_len(),
            0,
            "KitchenSink typed_events queue must not leak on repeated theme pushes"
        );
        assert!(ks.host_services().poll_host_events().is_empty());
        assert_eq!(
            studio.host_services().typed_event_bus().unwrap().queued_len(),
            0,
            "Studio typed_events queue must not leak on repeated theme pushes"
        );
        assert!(studio.host_services().poll_host_events().is_empty());

        // Cancelled response MUST return false from KitchenSinkModule::dispatch_host_events.
        let mut cancel_b = NvHostEventBatchBuilder::new();
        cancel_b
            .push_response(TEST_CUSTOM_SERVICE_A, 1, 999, NvHostStatus::Cancelled, &[])
            .unwrap();
        assert!(
            !ks.dispatch_host_events(&cancel_b.into_bytes()),
            "Cancelled response must not trigger wasted render in KitchenSink"
        );

        // Non-system-env direct push events route cleanly through `DioxusSurface::direct_events()`.
        let received_direct = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let received_cb = Arc::clone(&received_direct);
        let _custom_sub = studio.surface().direct_events().subscribe(
            HostServiceId(TEST_CUSTOM_SERVICE_B),
            1,
            move |payload| {
                received_cb.lock().unwrap().push(payload.to_vec());
            },
        );
        assert!(studio.dispatch_direct_event(
            HostServiceId(TEST_CUSTOM_SERVICE_B),
            1,
            0,
            b"https://nv.dev/deep/link",
        ));
        let received = received_direct.lock().unwrap();
        assert_eq!(
            received.len(),
            1,
            "non-system-env direct push must deliver via Studio DirectEventBus"
        );
        assert_eq!(received[0], b"https://nv.dev/deep/link");
        drop(received);
        drop(_custom_sub);

        // 10,000 undrained custom pushes stay strictly bounded by DEFAULT_TYPED_EVENT_QUEUE_CAP.
        for i in 0..10_000u32 {
            let mut lb = NvHostEventBatchBuilder::new();
            let url = format!("https://nv.dev/deep/{i}");
            lb.push_push(TEST_CUSTOM_SERVICE_B, 1, url.as_bytes())
                .unwrap();
            let _ = studio
                .host_services()
                .ingest_host_batch(&lb.into_bytes())
                .unwrap();
        }
        let studio_bus = studio.host_services().typed_event_bus().unwrap();
        assert!(
            studio_bus.queued_len() <= nativeview_host_services::DEFAULT_TYPED_EVENT_QUEUE_CAP,
            "10k undrained custom pushes must remain bounded (got {})",
            studio_bus.queued_len()
        );
        assert!(studio_bus.dropped_count() > 0);
        let drained_links = studio_bus.drain_typed::<HostPushEvent>();
        assert_eq!(
            drained_links.last().unwrap().payload,
            b"https://nv.dev/deep/9999"
        );

        // dispatch_system_env_events + drain_system_env_events leaves typed_event_bus empty.
        let _ = studio.host_services().dispatch_system_env_events(&[
            nativeview_system_env_web::SystemEnvEvent::ThemeChanged(ThemeSnapshot::default()),
        ]);
        let _ = studio.host_services().drain_system_env_events();
        assert_eq!(studio_bus.queued_len(), 0);

        // Unbind before `bridge` drops so neither module holds a dangling pointer.
        ks.bind_host(None);
        studio.bind_host(None);
        drop(ks);
        drop(studio);
        drop(bridge);

        // StudioHostServices forwards invoke_raw_with_id (both unbound memory & bound FFI) and cancel_pending.
        let mem = Arc::new(MemoryHostServices::new());
        mem.inject_async_pending(TEST_CUSTOM_SERVICE_A, 1);
        mem.inject_async_pending(TEST_CUSTOM_SERVICE_A, 1);
        let studio_svc = nativeview_studio_workspace::StudioHostServices::with_memory(Arc::clone(&mem));
        let r1 = studio_svc
            .invoke_raw_with_id(TEST_CUSTOM_SERVICE_A, 1, 701, &[])
            .unwrap();
        let r2 = studio_svc
            .invoke_raw_with_id(TEST_CUSTOM_SERVICE_A, 1, 702, &[])
            .unwrap();
        assert_eq!(r1, InvokeResult::Pending { request_id: 701 });
        assert_eq!(r2, InvokeResult::Pending { request_id: 702 });
        mem.complete_async(701, NvHostStatus::Ok, b"alpha".to_vec());
        mem.complete_async(702, NvHostStatus::Ok, b"beta".to_vec());
        assert_eq!(
            studio_svc.take_async_response(701),
            Some(Ok(b"alpha".to_vec()))
        );
        assert_eq!(
            studio_svc.take_async_response(702),
            Some(Ok(b"beta".to_vec()))
        );

        let bound_mem = Arc::new(MemoryHostServices::new());
        bound_mem.inject_async_pending(TEST_CUSTOM_SERVICE_A, 1);
        let bound_bridge = HostCallbackBridge::new(Arc::clone(&bound_mem));
        studio_svc.bind_host(Some(bound_bridge.callbacks()));
        let br = studio_svc
            .invoke_raw_with_id(TEST_CUSTOM_SERVICE_A, 1, 909, &[])
            .unwrap();
        assert_eq!(br, InvokeResult::Pending { request_id: 909 });
        assert_eq!(studio_svc.cancel_pending(), 1);
        studio_svc.bind_host(None);
    }

    #[test]
    fn web_host_services_discard_pending_for_owner_preserves_sibling_owners() {
        let clip = Arc::new(WebClipboard::headless());
        let env = Arc::new(WebSystemEnv::with_initial(
            ThemeSnapshot::default(),
            LocaleSnapshot::default(),
        ));
        let web_host = WebHostServices::headless(Arc::clone(&clip), env);
        let sink = web_host
            .host_completion_sink()
            .expect("web host completion sink");

        let host_a = sink
            .register_in_flight_for_owner(101, 1, TEST_CUSTOM_SERVICE_A, 1)
            .expect("register owner 101");
        let host_b = sink
            .register_in_flight_for_owner(202, 1, TEST_CUSTOM_SERVICE_A, 1)
            .expect("register owner 202");
        assert_ne!(host_a, host_b);
        assert_eq!(sink.in_flight_count(), 2);

        assert_eq!(web_host.discard_pending_for_owner(101), 1);
        assert_eq!(sink.in_flight_count(), 1);
        assert!(!sink.complete_ok(host_a, b"stale-a".to_vec()));
        assert!(sink.complete_ok(host_b, b"alive-b".to_vec()));

        let mut b = NvHostEventBatchBuilder::new();
        assert_eq!(sink.drain_batch_for_owner_into(202, &mut b).unwrap(), 1);
        let parsed = nativeview_abi::NvHostEventBatchRef::parse(b.as_bytes()).unwrap();
        let rec = parsed.iter().next().unwrap();
        assert_eq!(rec.request_id.raw(), 1);
        assert_eq!(rec.payload, b"alive-b");
    }

    #[test]
    fn direct_async_completion_supports_synchronous_reentrant_teardown_without_deadlock() {
        use std::sync::{Arc, Mutex};

        use nativeview_abi::{LocalAsyncTable, NvModStatus};
        use nativeview_clipboard::{ClipboardAsyncBackend, DirectClipboardClient};

        let clip = Arc::new(WebClipboard::headless());
        clip.set_shadow_text(Some("reentrant-payload".to_owned()));
        let env = Arc::new(WebSystemEnv::with_initial(
            ThemeSnapshot::default(),
            LocaleSnapshot::default(),
        ));
        let web_host = WebHostServices::headless(clip, env);
        let holder: Arc<Mutex<Option<Arc<WebHostServices>>>> =
            Arc::new(Mutex::new(Some(Arc::clone(&web_host))));
        let holder_for_wake = Arc::clone(&holder);
        let teardown_ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let teardown_ran_wake = Arc::clone(&teardown_ran);

        // Arm `on_ready` to cancel pending requests and drop the host synchronously while
        // `web_direct_async_done` is still on the stack (mirrors Suite 8g re-entrant unmount).
        web_host.direct_state().set_on_ready(Some(Arc::new(move || {
            let owned = holder_for_wake.lock().unwrap().take();
            if let Some(svc) = owned {
                assert!(svc.direct_state().has_queued());
                svc.direct_state().set_on_ready(None);
                let _ = svc.cancel_pending();
                assert_eq!(svc.direct_state().in_flight_count(), 0);
                drop(svc);
            }
            teardown_ran_wake.store(true, std::sync::atomic::Ordering::Release);
        })));

        let async_table = Arc::new(LocalAsyncTable::new());
        let direct_env = web_host.direct_env();
        // Drop local `web_host` so `holder` owns the last external `Arc<WebHostServices>`.
        drop(web_host);

        type ReadRes = Result<Option<String>, NvModStatus>;
        // SAFETY: `holder` keeps `WebHostServices` alive until `on_ready` drops it mid-completion.
        let client = unsafe { DirectClipboardClient::from_env(direct_env, Arc::clone(&async_table)) }
            .expect("clipboard direct client");
        let got: Arc<Mutex<Option<ReadRes>>> = Arc::new(Mutex::new(None));
        let got_cb = Arc::clone(&got);
        let req_id = client
            .read_text_async(Box::new(move |res| {
                *got_cb.lock().unwrap() = Some(res);
            }))
            .expect("async request id");
        assert!(req_id > 0);
        assert!(teardown_ran.load(std::sync::atomic::Ordering::Acquire));
        assert!(holder.lock().unwrap().is_none());
        assert_eq!(async_table.len(), 1);
    }

    #[test]
    fn web_direct_cancel_async_slot_bails_out_safely_after_target_drop() {
        use core::ffi::c_void;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};

        unsafe extern "C" fn count_cancel(
            ctx: *mut c_void,
            _surface: SurfaceToken,
            _req_id: u64,
        ) {
            // SAFETY: Test passes pointer to stack-resident `AtomicUsize`.
            let counter = unsafe { &*ctx.cast::<AtomicUsize>() };
            counter.fetch_add(1, Ordering::Relaxed);
        }

        let clip = Arc::new(WebClipboard::headless());
        let env_svc = Arc::new(WebSystemEnv::with_initial(
            ThemeSnapshot::default(),
            LocaleSnapshot::default(),
        ));
        let web_host = WebHostServices::headless(clip, env_svc);
        let direct_env = web_host.direct_env();
        let alloc_fn = direct_env.alloc_async_slot.expect("alloc_async_slot");
        let cancel_fn = direct_env.cancel_async_slot.expect("cancel_async_slot");

        // Live cancel invokes callback exactly once; duplicate cancel returns NotFound.
        let live_cancels = AtomicUsize::new(0);
        // SAFETY: `live_cancels` outlives both cancel invocations.
        let req1 = unsafe {
            alloc_fn(
                direct_env.env_ctx,
                SurfaceToken::new(SurfaceId::ROOT, 1),
                11,
                Some(count_cancel),
                (&live_cancels as *const AtomicUsize).cast_mut().cast(),
            )
        };
        assert_ne!(req1, 0);
        assert_eq!(
            // SAFETY: `direct_env.env_ctx` is live.
            unsafe { cancel_fn(direct_env.env_ctx, req1) },
            NvModStatus::Ok.as_i32()
        );
        assert_eq!(live_cancels.load(Ordering::Relaxed), 1);
        assert_eq!(
            // SAFETY: duplicate cancel on same id must return NotFound without re-invoking callback.
            unsafe { cancel_fn(direct_env.env_ctx, req1) },
            NvModStatus::NotFound.as_i32()
        );
        assert_eq!(live_cancels.load(Ordering::Relaxed), 1);

        // Allocate a second slot, drop `web_host` (draining & freeing target), then call
        // `cancel_async_slot` with the stale `env_ctx`: must return NotFound without UAF.
        let drop_cancels = AtomicUsize::new(0);
        // SAFETY: `drop_cancels` outlives drop + stale cancel probe.
        let req2 = unsafe {
            alloc_fn(
                direct_env.env_ctx,
                SurfaceToken::new(SurfaceId::ROOT, 1),
                22,
                Some(count_cancel),
                (&drop_cancels as *const AtomicUsize).cast_mut().cast(),
            )
        };
        assert_ne!(req2, 0);
        drop(web_host);
        assert_eq!(drop_cancels.load(Ordering::Relaxed), 1);
        assert_eq!(
            // SAFETY: `env_ctx` is a generation/table integer ID; stale lookup returns NotFound.
            unsafe { cancel_fn(direct_env.env_ctx, req2) },
            NvModStatus::NotFound.as_i32()
        );
        assert_eq!(drop_cancels.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn web_host_services_resolves_direct_camera_and_validates_window_inspector() {
        use nativeview_abi::{METHOD_WINDOW_SET_INSPECTOR, SERVICE_WINDOW};
        use nativeview_camera::DirectCameraClient;

        let services = WebHostServices::new();
        let direct_env = services.direct_env();
        let local_async = Arc::new(LocalAsyncTable::new());
        // SAFETY: `services` stays alive for the duration of these client calls.
        let camera = unsafe {
            DirectCameraClient::from_env(direct_env, local_async)
                .expect("resolve DirectCameraClient")
        };
        assert!(!camera.capabilities().expect("web camera caps").has_camera);
        assert_eq!(camera.close_session(42), Err(NvModStatus::NotFound));

        assert!(matches!(
            services.invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[]),
            Ok(InvokeResult::Ready(bytes)) if bytes.is_empty()
        ));
        assert_eq!(services.take_pending_inspector(), Some(None));
        assert!(matches!(
            services.invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[0x03]),
            Ok(InvokeResult::Ready(bytes)) if bytes.is_empty()
        ));
        assert_eq!(services.take_pending_inspector(), Some(Some(0x03)));
        let err = services
            .invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[1, 2])
            .expect_err("multi-byte inspector payload must be rejected");
        assert!(matches!(err, ServiceError::InvalidArg(_)));
        assert_eq!(services.take_pending_inspector(), None);
    }

    #[test]
    fn web_host_services_stamps_real_surface_token_filters_events_and_runs_generic_teardown() {
        use nativeview_abi::{SurfaceId, SurfaceToken};
        use nativeview_camera::{CameraPosition, CameraSessionState, DirectCameraClient};
        use nativeview_camera_web::WebSessionMeta;

        let surf_a = SurfaceToken::new(SurfaceId::from_raw_or_null(10), 7);
        let surf_b = SurfaceToken::new(SurfaceId::from_raw_or_null(20), 8);
        let services_a = WebHostServices::headless_for_surface(
            surf_a,
            Arc::new(WebClipboard::new()),
            Arc::new(WebSystemEnv::new()),
        );
        assert_eq!(services_a.direct_env().surface, surf_a);
        assert!(!services_a.direct_env().surface.is_null());

        // Target filtering in `web_direct_event_emit`: broadcast (NULL) and matching `surf_a`
        // succeed, while mismatched `surf_b` is rejected with NotFound and not queued.
        let sink = services_a.direct_event_sink();
        let emit_fn = sink.emit_fn.expect("emit_fn");
        // SAFETY: `sink` belongs to live `services_a` and payload slices stay valid for the call.
        let st_mismatch = unsafe {
            emit_fn(sink.sink_ctx, surf_b, NV_MOD_SYSTEM_ENV_SERVICE_ID, 1, 0, b"x".as_ptr(), 1)
        };
        assert_eq!(st_mismatch, NvModStatus::NotFound.as_i32());
        // SAFETY: `sink` belongs to live `services_a` and payload slices stay valid for the call.
        let st_match = unsafe {
            emit_fn(sink.sink_ctx, surf_a, NV_MOD_SYSTEM_ENV_SERVICE_ID, 1, 0, b"a".as_ptr(), 1)
        };
        assert_eq!(st_match, NvModStatus::Ok.as_i32());
        // SAFETY: `sink` belongs to live `services_a` and payload slices stay valid for the call.
        let st_bcast = unsafe {
            emit_fn(
                sink.sink_ctx,
                SurfaceToken::NULL,
                NV_MOD_SYSTEM_ENV_SERVICE_ID,
                2,
                0,
                b"b".as_ptr(),
                1,
            )
        };
        assert_eq!(st_bcast, NvModStatus::Ok.as_i32());

        let (mut comps, mut evs) = (Vec::new(), Vec::new());
        services_a.drain_direct_into(&mut comps, &mut evs);
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].payload, b"a");
        assert_eq!(evs[1].payload, b"b");

        // Generic `surface_scoped` teardown closes only `surf_a`'s camera sessions.
        let meta = |sid: u32, owner_surface: SurfaceToken| WebSessionMeta {
            session_id: sid,
            owner_surface,
            device_id: "dev".into(),
            position: CameraPosition::Front,
            width: 640,
            height: 480,
            fps: 30.0,
            is_front: true,
            has_torch: false,
            min_zoom: 1.0,
            max_zoom: 2.0,
            min_ev: -1.0,
            max_ev: 1.0,
            active: true,
            state: CameraSessionState::Active,
            enable_frame_processor: false,
        };
        services_a.camera().insert_headless_session(meta(1, surf_a));
        services_a.camera().insert_headless_session(meta(2, surf_b));

        // SAFETY: `services_a` stays alive for the lifetime of `cam_client`.
        let cam_client = unsafe {
            DirectCameraClient::from_env(services_a.direct_env(), Arc::new(LocalAsyncTable::new()))
                .expect("DirectCameraClient")
        };
        services_a.notify_surface_teardown();
        assert_eq!(cam_client.set_active(1, false), Err(NvModStatus::NotFound));
        // Surface isolation: `surf_a`'s client cannot mutate `surf_b`'s surviving session,
        // while `surf_b` itself still owns session 2 after `surf_a` tore down.
        assert_eq!(cam_client.set_active(2, false), Err(NvModStatus::NotFound));
        assert_eq!(
            nativeview_camera::spec::CameraBackend::set_active(&cam_client, surf_b, 2, false),
            Ok(())
        );
    }

    #[test]
    fn web_host_services_wires_app_scene_slot_and_direct_ops() {
        use nativeview_app_scene::spec::AppSceneBackend as GeneratedAppSceneBackend;
        use nativeview_app_scene::{AppPresence, AppSceneBackend, DirectAppSceneClient};

        let services = WebHostServices::new();
        let slot_backend = services
            .service_slots()
            .get::<dyn AppSceneBackend>()
            .expect("SLOT_APP_SCENE registered on WebHostServices");
        let slot_caps = slot_backend.capabilities().expect("slot capabilities");
        assert!(!slot_caps.supports_accessory_mode);
        assert!(!slot_caps.supports_status_item_anchor);

        // SAFETY: `services` stays alive for the lifetime of `scene_client`.
        let scene_client = unsafe {
            DirectAppSceneClient::from_env(services.direct_env(), Arc::new(LocalAsyncTable::new()))
                .expect("resolve DirectAppSceneClient from WebHostServices")
        };
        let direct_caps = scene_client.capabilities().expect("direct capabilities");
        assert_eq!(direct_caps, slot_caps);
        assert_eq!(
            scene_client.set_app_presence(AppPresence::Accessory),
            Err(NvModStatus::Unsupported)
        );
    }
}
