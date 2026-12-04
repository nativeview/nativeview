//! Direct-FFI teardown, cancellation, surface token isolation, and capability slot tests for
//! `WebHostServices`.

#[cfg(all(feature = "app-studio", feature = "app-kitchen-sink"))]
mod suite {
    use std::sync::Arc;

    use nativeview_abi::{LocalAsyncTable, NvHostEventBatchBuilder, NvModStatus};
    use nativeview_clipboard_web::WebClipboard;
    use nativeview_host_services::{HostServiceProvider, InvokeResult, ServiceError};
    use nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID;
    use nativeview_system_env_web::{LocaleSnapshot, ThemeSnapshot, WebSystemEnv};

    use crate::host_services::WebHostServices;

    const TEST_CUSTOM_SERVICE_A: u32 = 0x1001;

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
