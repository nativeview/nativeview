//! End-to-end Direct-First (`NV_IFACE_DIRECT_HOST = 6`) and lean `NV_IFACE_HOST = 5` tests for
//! `hosts/web-shell`: `WebHostServices`, system-env retained Direct-FFI events reaching
//! Studio & KitchenSink, Direct-FFI `DirectClipboardClient`/`DirectLinkingClient`/
//! `DirectHapticsClient`, async `Pending` cancellation on unbind, and `WebAppSession` drop-order
//! safety.

#[cfg(all(feature = "app-studio", feature = "app-kitchen-sink"))]
mod suite {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use nativeview_abi::{
        ColorScheme, HostServiceId, LocalAsyncTable, NvHostCallbacks, NvHostEventBatchBuilder,
        NvHostStatus, NvModStatus, SurfaceToken, NV_DIRECT_EVENT_FLAG_RETAINED,
    };
    use nativeview_backend_web::WebBackend;
    use nativeview_clipboard::spec::ClipboardBackend as DirectClipboardOps;
    use nativeview_clipboard::DirectClipboardClient;
    use nativeview_clipboard_web::WebClipboard;
    use nativeview_engine::{NvApp, Viewport};
    use nativeview_example_kitchen_sink_app::KitchenSinkModule;
    use nativeview_haptics::spec::HapticsBackend as DirectHapticsOps;
    use nativeview_haptics::DirectHapticsClient;
    use nativeview_host_services::{
        FfiHostServices, HostCallbackBridge, HostEvent, HostPushEvent, HostServiceProvider,
        InvokeResult, MemoryHostServices, ServiceError,
    };
    use nativeview_linking::spec::LinkingBackend as DirectLinkingOps;
    use nativeview_linking::DirectLinkingClient;
    use nativeview_studio_workspace_app::StudioWorkspaceModule;
    use nativeview_system_env::{
        emit_system_env_locale_changed, emit_system_env_theme_changed, parse_locale_tag,
        LocaleSnapshot, RawThemeSnapshot, SystemEnvEvent, SystemEnvThemeChangedEvent, ThemeSnapshot,
        EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
    };
    use crate::apps::kitchen_sink::KitchenSinkWebAppSessionExt;
    use crate::apps::studio::StudioWebAppSessionExt;
    use nativeview_system_env_web::WebSystemEnv;

    /// A browser theme snapshot (what the web host's `getTheme` reports).
    fn theme(dark: bool, high_contrast: bool, scale_factor_x100: u16, font_scale_x1000: u16) -> ThemeSnapshot {
        ThemeSnapshot {
            color_scheme: Some(if dark { ColorScheme::Dark } else { ColorScheme::Light }),
            contrast: if high_contrast { nativeview_abi::ContrastLevel::High } else { nativeview_abi::ContrastLevel::Standard },
            scale_factor_x100,
            font_scale_x1000,
            ..ThemeSnapshot::default()
        }
    }

    use crate::host_services::WebHostServices;
    use crate::session::{WebAppSession, WebAppSessionExt, DEFAULT_SURFACE_ID};

    const TEST_CUSTOM_SERVICE_A: u32 = 0x1001;
    const TEST_CUSTOM_SERVICE_B: u32 = 0x1002;

    #[test]
    fn web_host_services_binds_studio_delivers_direct_theme_events_and_drops_safely() {
        let clip = Arc::new(WebClipboard::default());
        let initial_light = theme(false, false, 200, 1000);
        let env = Arc::new(WebSystemEnv::with_initial(
            initial_light,
            LocaleSnapshot::default(),
        ));
        let web_host = WebHostServices::headless(clip, env);
        let sink = web_host.direct_event_sink();

        let vp = Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 2.0,
        };
        let mut session =
            WebAppSession::new_studio_workspace(DEFAULT_SURFACE_ID, WebBackend::new(), vp);
        session.bind_web_host_services(Arc::clone(&web_host));
        let store_has_text = |s: &WebAppSession, needle: &str| {
            s.store().live_nodes().any(|id| {
                s.store()
                    .try_row::<nativeview_tables::tables::TextContent>(id)
                    .is_some_and(|t| t.text().contains(needle))
            })
        };
        session.render_initial().expect("initial studio render");
        assert!(
            store_has_text(&session, "Light | en-US"),
            "binding WebHostServices must sync initial browser Light theme into Studio"
        );

        // A live browser matchMedia theme transition, as the web host emits it: retained event.
        let dark = ThemeSnapshot { reduced_motion: true, ..theme(true, true, 200, 1500) };
        assert_eq!(emit_system_env_theme_changed(sink, SurfaceToken::NULL, RawThemeSnapshot::from(dark)), NvModStatus::Ok);
        let timing = session
            .drain_direct_host_events(&web_host)
            .expect("drain direct theme event ok");
        assert!(
            timing.is_some(),
            "Studio must re-render on Direct-FFI theme_changed event"
        );
        assert!(
            store_has_text(&session, "Dark | en-US"),
            "Studio must reflect Dark theme pushed via Direct-FFI event"
        );

        // Live locale push (EVENT_LOCALE_CHANGED) re-renders Studio with updated locale tag.
        let de_locale = parse_locale_tag("de-DE", Some("Europe/Berlin".to_owned()), true);
        assert_eq!(emit_system_env_locale_changed(sink, SurfaceToken::NULL, de_locale), NvModStatus::Ok);
        assert!(
            session
                .drain_direct_host_events(&web_host)
                .expect("drain direct locale event")
                .is_some(),
            "Studio must re-render on Direct-FFI locale_changed event"
        );
        assert!(
            store_has_text(&session, "Dark | de-DE"),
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
        drop(session);
        assert_eq!(Arc::strong_count(&web_host), 1);
    }

    #[test]
    fn web_host_services_direct_clipboard_linking_haptics_and_drop_order() {
        use nativeview_host_services::{
            CompletionSink, HandlerReply, HostServiceHandler, HostServiceRegistry,
        };

        let clip = Arc::new(WebClipboard::default());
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

        // Linking over Direct-FFI (native `WebLinking` is the shared `MemoryLinking`; the browser
        // allowlist runs in the `NV_E2E_ONLY=linking` E2E).
        // SAFETY: `web_host` stays alive for the duration of these client calls.
        let linking = unsafe {
            DirectLinkingClient::from_env(direct_env, Arc::clone(&local_async))
                .expect("resolve DirectLinkingClient")
        };
        assert!(linking.can_open_url("https://nv.dev").unwrap());
        assert!(!linking.can_open_url("javascript:alert(1)").unwrap());
        assert_eq!(
            linking.open_url("file:///etc/passwd"),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(linking.open_url(" "), Err(NvModStatus::InvalidArg));
        assert_eq!(linking.take_pending_url(), Ok(None));

        // Haptics resolves over Direct-FFI (`WebHaptics` is the shared `MemoryHaptics` off wasm32).
        // SAFETY: `web_host` stays alive for the duration of these client calls.
        let haptics = unsafe {
            DirectHapticsClient::from_env(direct_env, Arc::clone(&local_async))
                .expect("resolve DirectHapticsClient")
        };
        assert_eq!(haptics.selection(), Ok(()));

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
            snapshot: RawThemeSnapshot::from(theme(true, false, 200, 1500)),
        };
        let light_ev = SystemEnvThemeChangedEvent {
            snapshot: RawThemeSnapshot::from(theme(false, false, 200, 1000)),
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

        // Non-system-env direct push events route cleanly through `StudioWorkspaceModule::direct_events()`.
        let received_direct = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let received_cb = Arc::clone(&received_direct);
        let _custom_sub = studio.direct_events().subscribe(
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
            SystemEnvEvent::ThemeChanged(ThemeSnapshot::default()),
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
        let studio_svc = nativeview_studio_workspace_app::StudioHostServices::with_memory(Arc::clone(&mem));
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

}

#[path = "direct_tests.rs"]
mod direct_tests;
