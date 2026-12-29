//! Async pump cap, OS appearance Direct-FFI routing, and multi-surface web host tests.

#[cfg(feature = "app-kitchen-sink")]
use crate::apps::kitchen_sink::KitchenSinkWebAppSessionExt;
#[cfg(feature = "app-studio")]
use crate::apps::studio::StudioWebAppSessionExt;

#[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
#[test]
fn pump_async_work_reports_hit_cap_and_finishes_via_continuation() {
    use crate::session::WebAppSession;
    use nativeview_abi::SurfaceId;
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::Viewport;
    use nativeview_reactive::{spawn, LocalSignal};
    use nativeview_view::Text;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::task::{Poll, Waker};

    #[derive(Clone, Default)]
    struct StepGate {
        ready: Arc<AtomicBool>,
        waker: Rc<RefCell<Option<Waker>>>,
    }

    impl StepGate {
        fn trigger(&self) {
            self.ready.store(true, Ordering::Release);
            if let Some(w) = self.waker.borrow_mut().take() {
                w.wake();
            }
        }
    }

    let gate = StepGate::default();
    let gate_view = gate.clone();
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let count = LocalSignal::new(0u32);
        let gate_for_task = gate_view.clone();
        spawn(async move {
            // 24 render-chained steps exceed MAX_PUMPS (8) so the first `pump_async_work_with`
            // MUST hit the pump cap and return `hit_cap = true` instead of stalling!
            for step in 1..=24u32 {
                core::future::poll_fn(|cx| {
                    if gate_for_task.ready.swap(false, Ordering::AcqRel) {
                        Poll::Ready(())
                    } else {
                        *gate_for_task.waker.borrow_mut() = Some(cx.waker().clone());
                        Poll::Pending
                    }
                })
                .await;
                count.set(step);
            }
        });
        let gate_render = gate_view.clone();
        Text(move || {
            let cur = count.get();
            if cur > 0 && cur < 24 {
                gate_render.trigger();
            }
            format!("STEP:{cur}")
        })
    });
    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        app,
        nativeview_web_html_web::register_web_html_systems,
        WebBackend::new(),
        Viewport::default(),
    );
    session.render_initial().unwrap();

    let waker = Waker::noop();
    let idle = session.pump_async_work_with(waker, || {}).unwrap();
    assert!(idle.timing.is_none());
    assert!(!idle.hit_cap);

    // Kick off the 24-step render-chained async burst -> first tick MUST hit MAX_PUMPS (8) before
    // reaching STEP:24 and report `hit_cap = true` so the browser host yields to paint via macrotask.
    gate.trigger();
    let first = session.pump_async_work_with(waker, || {}).unwrap();
    assert!(first.timing.is_some());
    assert!(
        first.hit_cap,
        "24-step burst must hit MAX_PUMPS (8) and signal macrotask continuation"
    );
    assert!(
        !session.render_html().contains("STEP:24"),
        "first tick must bound work at MAX_PUMPS instead of running all 24 steps: {}",
        session.render_html()
    );

    let mut final_hit_cap = true;
    for _ in 0..8 {
        let next = session.pump_async_work_with(waker, || {}).unwrap();
        final_hit_cap = next.hit_cap;
        if !next.hit_cap {
            break;
        }
    }
    assert!(!final_hit_cap, "settled burst must clear hit_cap");
    assert!(
        session.render_html().contains("STEP:24"),
        "continuation pumps must finish all 24 steps: {}",
        session.render_html()
    );
}

#[cfg(all(feature = "app-studio", feature = "app-kitchen-sink"))]
#[test]
fn host_appearance_events_reach_both_apps_and_rerender_only_on_change() {
    use crate::session::WebAppSession;
    use nativeview_abi::{ColorScheme, ContrastLevel, SurfaceId, NV_DIRECT_EVENT_FLAG_RETAINED};
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::Viewport;
    use nativeview_system_env::{
        RawThemeSnapshot, SystemEnvThemeChangedEvent, ThemeSnapshot, EVENT_THEME_CHANGED,
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
    };

    let light_ev = SystemEnvThemeChangedEvent {
        snapshot: RawThemeSnapshot::from(ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::Standard,
            ..ThemeSnapshot::default()
        }),
    };
    let light = nativeview_abi::codec::try_write_fixed::<12>(|w| {
        nativeview_abi::codec::NvEncode::encode(&light_ev, w)
    })
    .expect("encode direct theme_changed event");
    let viewport = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };
    let mut sessions = [
        (
            "studio",
            WebAppSession::new_studio_workspace(SurfaceId::ROOT, WebBackend::new(), viewport),
        ),
        (
            "kitchen-sink",
            WebAppSession::new_kitchen_sink(SurfaceId::ROOT, WebBackend::new(), viewport),
        ),
    ];
    let sample_colors = |session: &WebAppSession| {
        use nativeview_tables::{TestIdExt, tables::Typography};
        let store = session.store();
        ["ks-type-oldstyle", "ks-type-smcp", "ks-clamp-ellipsis"].map(|id| {
            let node = store.get_by_test_id(id).expect("mounted text sample");
            store.row::<Typography>(node).color()
        })
    };
    for (app, session) in &mut sessions {
        session.render_initial().expect("frame 0");
        let dark_html = session.render_html();
        let dark_samples = (*app == "kitchen-sink").then(|| sample_colors(session));
        assert!(
            session
                .dispatch_host_events(&light)
                .expect("raw 12B ignored by lean host batch")
                .is_none(),
            "{app}: raw 12-byte slice must not be sniffed as ThemeSnapshot"
        );
        let frame = session
            .dispatch_direct_event(
                NV_MOD_SYSTEM_ENV_SERVICE_ID,
                EVENT_THEME_CHANGED,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                &light,
            )
            .expect("dispatch direct light appearance");
        assert!(
            frame.is_some(),
            "{app}: a new OS appearance must commit a frame"
        );
        assert_ne!(
            session.render_html(),
            dark_html,
            "{app}: light appearance must re-theme the DOM"
        );
        if let Some(dark) = dark_samples {
            for (before, after) in dark.into_iter().zip(sample_colors(session)) {
                assert_ne!(before, after, "a text sample retained its dark-theme color");
            }
        }
    }
    // Kitchen Sink skips unchanged environments entirely.
    let (_, ks) = &mut sessions[1];
    assert!(ks
        .dispatch_direct_event(
            NV_MOD_SYSTEM_ENV_SERVICE_ID,
            EVENT_THEME_CHANGED,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            &light,
        )
        .expect("re-dispatch")
        .is_none());
}

#[cfg(all(
    feature = "app-studio",
    feature = "app-kitchen-sink",
    feature = "multi-window"
))]
#[test]
fn multi_surface_web_host_isolates_sessions_cascades_popovers_and_applies_typed_commands() {
    use crate::session::WebAppSession;
    use crate::{PopupWindowError, PopupWindowSpec, WebMultiWindowHost};
    use nativeview_abi::{SurfaceId, TimestampUs};
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::Viewport;
    use nativeview_interop::{
        SurfacePresentation, WindowCommand, WindowDescriptor, WindowLifecycleEvent, WindowRect,
    };
    use nativeview_tables::TestIdExt;

    let mut host = WebMultiWindowHost::new();

    let s1 = SurfaceId::ROOT;
    let s2 = SurfaceId::new(2, 0);
    let s3 = SurfaceId::new(3, 0);

    assert!(matches!(
        host.mount_surface(
            SurfaceId::new(0, 1),
            WebAppSession::new_kitchen_sink(s1, WebBackend::new(), Viewport::default()),
            SurfacePresentation::PrimaryWindow(WindowDescriptor::default()),
        ),
        Err(PopupWindowError::InvalidSurfaceId)
    ));

    let mut studio = WebAppSession::new_studio_workspace(s1, WebBackend::new(), Viewport::default());
    studio.render_initial().unwrap();
    let mut kitchen_sink =
        WebAppSession::new_kitchen_sink(s2, WebBackend::new(), Viewport::default());
    kitchen_sink.render_initial().unwrap();

    let h1 = host
        .mount_surface(
            s1,
            studio,
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Studio", 1280.0, 800.0)),
        )
        .unwrap();
    let spec2 = PopupWindowSpec::new(s2, "Kitchen Sink Popup", 420, 360).unwrap();
    let h2 = host
        .mount_surface(s2, kitchen_sink, spec2.to_presentation(Some(s1)))
        .unwrap();

    let mut popover =
        WebAppSession::new_kitchen_sink(s3, WebBackend::new(), Viewport::default());
    popover.render_initial().unwrap();
    let _h3 = host
        .mount_surface(
            s3,
            popover,
            SurfacePresentation::AnchoredFlyout {
                anchor: nativeview_interop::FlyoutAnchor::SurfaceRect {
                    surface_id: s1,
                    rect: WindowRect::new(10.0, 10.0, 80.0, 24.0),
                },
                sizing: nativeview_interop::FlyoutSizing::Fixed,
                preferred_edge: nativeview_interop::FlyoutEdge::Auto,
                chrome: nativeview_interop::FlyoutChrome::FloatingPanel,
                dismiss: nativeview_interop::DismissPolicy::Transient,
                material: nativeview_interop::SurfaceMaterial::PopoverVibrancy,
                descriptor: WindowDescriptor::new("Quick Menu", 200.0, 140.0),
            },
        )
        .unwrap();

    assert_eq!(host.active_surface_ids(), vec![s1, s2, s3]);
    assert!(matches!(
        host.mount_surface(
            s1,
            WebAppSession::new_kitchen_sink(s1, WebBackend::new(), Viewport::default()),
            SurfacePresentation::PrimaryWindow(WindowDescriptor::default()),
        ),
        Err(PopupWindowError::DuplicateSurface(sid)) if sid == s1
    ));

    let inc_node = host
        .session(s2)
        .unwrap()
        .store()
        .get_by_test_id("ks-counter-inc")
        .unwrap_or_else(|e| panic!("{e}"));
    host.session_mut(s2).unwrap().backend_mut().with_pending_events(|evs| {
        evs.push_press(s2, inc_node, TimestampUs(1000), 20.0, 20.0);
    });
    host.session_mut(s2).unwrap().pump_events().unwrap().unwrap();
    assert!(host.session(s2).unwrap().render_html().contains("Count: 1"));
    assert!(host.session(s3).unwrap().render_html().contains("Count: 0"));

    assert_eq!(
        host.apply_window_commands(&[
            WindowCommand::SetTitle {
                surface_id: h2,
                title: "Counter Synced".into(),
            },
            WindowCommand::FocusWindow { surface_id: h1 },
        ])
        .unwrap(),
        2
    );
    assert_eq!(
        host.window_manager().get(h2).unwrap().descriptor.title,
        "Counter Synced"
    );
    assert_eq!(host.window_manager().focused_window(), Some(h1));

    let events = host.drain_lifecycle_events();
    assert!(events.iter().any(
        |e| matches!(e, WindowLifecycleEvent::Opened { surface_id, .. } if *surface_id == s2)
    ));

    let removed = host.unmount_surface(s1);
    assert_eq!(removed, vec![s3, s1]);
    assert_eq!(host.active_surface_ids(), vec![s2]);
    assert_eq!(host.surface_count(), 1);
}
