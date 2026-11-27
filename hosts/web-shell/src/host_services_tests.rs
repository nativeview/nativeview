//! End-to-end `NVE_IFACE_HOST = 5` tests for `hosts/web-shell`: `WebHostServices` via
//! `HostCallbackBridge`, `WebThemeWatcher` push batching reaching Studio, async `Pending`
//! cancellation on unbind, and `WebAppSession` drop-order safety.

#[cfg(all(feature = "app-studio", feature = "app-kitchen-sink"))]
mod suite {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use nve_abi::{ColorScheme, SERVICE_CLIPBOARD, SERVICE_HAPTICS, SERVICE_LINKING};
    use nve_backend_web::WebBackend;
    use nve_clipboard_web::WebClipboard;
    use nve_engine::Viewport;
    use nve_host_services::{
        FfiHostServices, HostCallbackBridge, HostEvent, HostServiceProvider, InvokeResult,
        ServiceError,
    };
    use nve_linking_web::LinkingClient;
    use nve_system_env_web::{theme_from_media_flags, LocaleSnapshot, ThemeSnapshot, WebSystemEnv};

    use crate::host_services::WebHostServices;
    use crate::session::{WebAppSession, DEFAULT_SURFACE_ID};

    #[test]
    fn web_host_services_binds_studio_delivers_theme_push_batch_and_drops_safely() {
        let clip = Arc::new(WebClipboard::headless());
        let initial_light = theme_from_media_flags(false, false, false, false, 2.0);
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

        // Trigger a live browser matchMedia theme transition -> canonical NveHostEventBatch Push.
        let dark = theme_from_media_flags(true, true, true, false, 2.0);
        watcher.notify_theme_change(dark);
        let batch = web_host
            .drain_host_event_batch()
            .expect("watcher must emit canonical NveHostEventBatch");
        let timing = session
            .dispatch_host_events(&batch)
            .expect("dispatch batch ok");
        assert!(
            timing.is_some(),
            "Studio must re-render on canonical SERVICE_SYSTEM_ENV Push batch"
        );
        let html_dark = session.render_html();
        assert!(
            html_dark.contains("Dark | en-US"),
            "Studio must reflect Dark theme pushed via NveHostEventBatch"
        );

        // Raw 12-byte ThemeSnapshot (non-batch) MUST be ignored (zero repr-sniffing).
        let raw_12 = initial_light.to_repr_c_bytes();
        let ignored = session
            .dispatch_host_events(&raw_12)
            .expect("malformed non-batch must not error");
        assert!(
            ignored.is_none(),
            "non-NVHB 12-byte slice must never be sniffed as ThemeSnapshot"
        );

        // Dropping session unbinds Studio before releasing WebHostServices.
        drop(watcher);
        drop(session);
        assert_eq!(Arc::strong_count(&web_host), 1);
    }

    #[test]
    fn web_host_services_async_clipboard_linking_haptics_and_drop_order() {
        let clip = Arc::new(WebClipboard::headless());
        clip.set_force_async_read(true);
        let env = Arc::new(WebSystemEnv::with_initial(
            ThemeSnapshot::default(),
            LocaleSnapshot::default(),
        ));
        let web_host = WebHostServices::headless(Arc::clone(&clip), env);

        let bridge = web_host.into_bridge();
        let ffi = FfiHostServices::with_callbacks(bridge.callbacks());

        // Linking allowlist + rejection over C ABI bridge.
        let linking = LinkingClient::new(&ffi);
        assert!(linking.can_open_url("https://nve.dev").unwrap());
        assert!(!linking.can_open_url("javascript:alert(1)").unwrap());
        assert!(matches!(
            linking.open_url("file:///etc/passwd"),
            Err(ServiceError::InvalidArg(_))
        ));

        // Haptics returns Unsupported cleanly on non-browser host.
        assert_eq!(
            ffi.invoke_sync(SERVICE_HAPTICS, 3, &[]),
            Err(ServiceError::Unsupported)
        );
        assert_eq!(
            ffi.invoke_sync(SERVICE_LINKING, 99, &[]),
            Err(ServiceError::Unsupported)
        );

        // Async Pending clipboard read + cancellation on unbind.
        let cb_results = Arc::new(Mutex::new(Vec::new()));
        let cb_clone = Arc::clone(&cb_results);
        let req_id = ffi
            .invoke_with_callback(SERVICE_CLIPBOARD, 1, &[], move |res| {
                cb_clone.lock().unwrap().push(res);
            })
            .unwrap()
            .expect("clipboard read must return Pending");
        assert_eq!(web_host.completion_sink().in_flight_count(), 1);
        assert_eq!(web_host.cancel_pending(), 1);
        let cancel_batch = web_host
            .drain_host_event_batch()
            .expect("cancelled batch");
        let stats = ffi.ingest_batch(&cancel_batch).unwrap();
        assert_eq!(stats.responses, 1);
        assert_eq!(
            cb_results.lock().unwrap().as_slice(),
            &[Err(ServiceError::Cancelled)]
        );
        assert_eq!(ffi.take_async_response(req_id), None);

        // Verify WebAppSession drops KitchenSink unbinding BEFORE bridge drops.
        struct DropOrderProvider {
            bridge_dropped: Arc<AtomicBool>,
        }
        impl Drop for DropOrderProvider {
            fn drop(&mut self) {
                self.bridge_dropped.store(true, Ordering::SeqCst);
            }
        }
        impl HostServiceProvider for DropOrderProvider {
            fn invoke_raw(
                &self,
                _service_id: u32,
                _method_id: u32,
                _request: &[u8],
            ) -> Result<InvokeResult, ServiceError> {
                assert!(
                    !self.bridge_dropped.load(Ordering::SeqCst),
                    "provider invoked after drop!"
                );
                Err(ServiceError::Unsupported)
            }
            fn channel_publish(&self, _: u32, _: bool, _: &[u8]) -> Result<(), ServiceError> {
                Ok(())
            }
            fn poll_host_events(&self) -> Vec<HostEvent> {
                Vec::new()
            }
        }

        let dropped = Arc::new(AtomicBool::new(false));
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
        assert!(!dropped.load(Ordering::SeqCst));
        drop(ks);
        assert!(dropped.load(Ordering::SeqCst));

        // Verify ColorScheme sanity from theme_from_media_flags.
        assert_eq!(
            theme_from_media_flags(true, false, false, false, 1.0).color_scheme,
            Some(ColorScheme::Dark)
        );
    }
}
