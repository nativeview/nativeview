//! Integration tests for `nativeview-app`: `ReactiveRuntimeApp`, `HostProps`,
//! `HostEventEmitter`, `HostCommands`, `DirectHostHandle`, `DirectEventBus`,
//! `use_direct_session_event`, `StateSlab` cold restore + Tier-2 3-way merge,
//! `ReactiveSurfaceApp`, `MultiSurface`, optional `hot-reload`, and `ReactiveStateFile`.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use nativeview_abi::{
    BinWriter, EventBatchBuf, EventFlags, FrameId, HostServiceId, InteractionEvent, NodeId,
    NvDirectHostEnv, NvHostEventBatchBuilder, NvPropsRef, NvSizeConstraints, NvSurfaceToken,
    SurfaceId, TimestampUs, NV_DIRECT_EVENT_FLAG_RETAINED, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_KEYBOARD_INSET_FLAG_VISIBLE, NV_TABLE_INTERACTION,
    SERVICE_WINDOW,
};
use nativeview_app::prelude::*;
use nativeview_app::{
    create_multi_surface, MultiSurface, PersistenceError, ReactiveAppSpec,
    ReactiveMultiSurfaceApp, ReactiveMultiSurfaceNvApp, ReactiveRuntimeApp, ReactiveStateFile,
    ReactiveSurfaceApp, SurfaceMountCtx, INITIAL_PROPS_PROP, SURFACE_KEY_PROP,
};
use nativeview_engine::{AppFrame, NvApp, RuntimeApp, WakeBridge};
use nativeview_interop::traits::reactive::use_trait;
use nativeview_interop::traits::{ColorScheme, KeyboardInsets, SafeAreaInsets};
use nativeview_reactive::{spawn, SharedAtom, SharedSignal, Signal};
use nativeview_tables::tables::{TextContent, Visual};

// ---------------------------------------------------------------------------
// 1. ReactiveRuntimeApp lifecycle, HostProps, HostEventEmitter, HostCommands
// ---------------------------------------------------------------------------

#[test]
fn runtime_app_host_props_reactive_update_events_and_commands() {
    let seen_title = Rc::new(RefCell::new(String::new()));
    let seen_cmds = Rc::new(RefCell::new(Vec::<(String, Vec<u8>)>::new()));
    let seen_title_c = Rc::clone(&seen_title);
    let seen_cmds_c = Rc::clone(&seen_cmds);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let props = use_host_props();
        let events = use_host_events();
        let cmds = use_host_commands();

        let props_for_effect = props.clone();
        create_effect(move || {
            let title = props_for_effect
                .get_str("title")
                .unwrap_or_else(|| "default".into());
            *seen_title_c.borrow_mut() = title;
        });

        create_effect(move || {
            let drained = cmds.drain();
            if !drained.is_empty() {
                seen_cmds_c.borrow_mut().extend(drained);
            }
        });

        events.emit_custom(NodeId::ROOT, "mounted", b"ok");
        Node::new().child(Text(move || {
            props.get_str("title").unwrap_or_else(|| "default".into())
        }))
    });

    // Frame 1: Direct mount.
    assert!(matches!(app.render_frame(FrameId(1)), AppFrame::Direct { .. }));
    assert!(app.direct_store().is_some());
    assert!(app.direct_store_mut().is_some());
    assert_eq!(seen_title.borrow().as_str(), "default");

    // Frame 2: Clean steady-state tick.
    assert!(matches!(app.render_frame(FrameId(2)), AppFrame::Clean));

    // Drain outbound custom event emitted during mount.
    let emitted = app.drain_emitted_events().expect("emitted supported");
    assert_eq!(emitted.len(), 1);
    let ev = emitted.iter().next().expect("1 event");
    assert!(ev.is_custom());
    assert_eq!(ev.custom_name(), "mounted");
    assert_eq!(ev.custom_data(), b"ok");
    // Second drain is empty.
    assert!(app.drain_emitted_events().expect("drain 2").is_empty());

    // Update HostProps via zero-copy binary map.
    let mut w = BinWriter::new();
    w.map(|m| {
        m.key("title").str("Updated");
        m.key("count").i64(42);
    });
    let bytes = w.finish().expect("bin map");
    assert!(app.set_props_binary(&bytes).expect("set binary"));
    assert!(!app.set_props_binary(&bytes).expect("dedup identical"));

    // Next frame reconciles the dirty effect & Text node.
    assert!(matches!(app.render_frame(FrameId(3)), AppFrame::Direct { .. }));
    assert_eq!(seen_title.borrow().as_str(), "Updated");
    assert_eq!(app.host_props().get_i64("count"), Some(42));
    let root_child = app.surface().store().children(NodeId::ROOT)[0];
    let text_node = app.surface().store().children(root_child)[0];
    assert_eq!(
        app.surface().store().row::<TextContent>(text_node).text(),
        "Updated"
    );

    // Surface-level imperative command dispatches into HostCommands.
    assert!(app.dispatch_command_binary("focus_search", b"q=rust"));
    let _ = app.render_frame(FrameId(4));
    assert_eq!(
        seen_cmds.borrow().as_slice(),
        &[("focus_search".to_owned(), b"q=rust".to_vec())]
    );

    // Clearing props via RuntimeApp::set_props(EMPTY) triggers reactive update back to default.
    assert!(app.set_props(NvPropsRef::EMPTY).expect("clear props"));
    assert!(matches!(app.render_frame(FrameId(5)), AppFrame::Direct { .. }));
    assert_eq!(seen_title.borrow().as_str(), "default");
}

// ---------------------------------------------------------------------------
// 2. Async WakeBridge + SERVICE_WINDOW inset host events
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct OneShot {
    inner: Arc<Mutex<(Option<String>, Option<Waker>)>>,
}

impl OneShot {
    fn send(&self, val: &str) {
        let waker = {
            let mut g = self.inner.lock().expect("lock");
            g.0 = Some(val.to_owned());
            g.1.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

struct OneShotFut(OneShot);

impl Future for OneShotFut {
    type Output = String;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut g = self.0.inner.lock().expect("lock");
        if let Some(v) = g.0.take() {
            Poll::Ready(v)
        } else {
            g.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[test]
fn wake_bridge_async_task_and_window_inset_traits() {
    let ch = OneShot::default();
    let ch_mount = ch.clone();
    let kb_height = Rc::new(RefCell::new(0.0f32));
    let sa_top = Rc::new(RefCell::new(0.0f32));
    let kb_c = Rc::clone(&kb_height);
    let sa_c = Rc::clone(&sa_top);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let label = Signal::new(FlatStr::from("loading"));
        let ch_spawn = ch_mount.clone();
        spawn(async move {
            let val = OneShotFut(ch_spawn).await;
            label.set_str(&val);
        });
        create_effect(move || {
            *kb_c.borrow_mut() = use_trait::<KeyboardInsets>().height;
        });
        create_effect(move || {
            *sa_c.borrow_mut() = use_trait::<SafeAreaInsets>().top;
        });
        Node::new().child(Text(label))
    });

    let bridge = Arc::new(WakeBridge::new());
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wc = Arc::clone(&wake_count);
    bridge.set_sink(Arc::new(move || {
        wc.fetch_add(1, Ordering::Release);
    }));

    let _ = app.install_wake_bridge(Arc::clone(&bridge));
    assert!(matches!(app.render_frame(FrameId(1)), AppFrame::Direct { .. }));
    // Arm the waker by polling the spawned pending task once.
    let _ = app.poll_async_work();
    let _ = bridge.take_pending();
    wake_count.store(0, Ordering::Release);

    // Resolve on a background thread -> must fire installed WakeBridge sink!
    let sender = ch.clone();
    std::thread::spawn(move || sender.send("resolved-async"))
        .join()
        .expect("worker");
    assert!(bridge.is_pending());
    assert_eq!(wake_count.load(Ordering::Acquire), 1);

    assert!(app.poll_async_work());
    assert!(matches!(app.render_frame(FrameId(2)), AppFrame::Direct { .. }));
    let root_child = app.surface().store().children(NodeId::ROOT)[0];
    let text_node = app.surface().store().children(root_child)[0];
    assert_eq!(
        app.surface().store().row::<TextContent>(text_node).text(),
        "resolved-async"
    );

    // Dispatch SERVICE_WINDOW keyboard + safe-area insets.
    let mut batch = NvHostEventBatchBuilder::new();
    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&312.0f32.to_le_bytes());
    kb_payload[4..6].copy_from_slice(&250u16.to_le_bytes());
    kb_payload[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    batch
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb_payload)
        .expect("kb push");

    let mut sa_payload = [0u8; 16];
    sa_payload[0..4].copy_from_slice(&47.0f32.to_le_bytes());
    batch
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &sa_payload)
        .expect("sa push");

    assert!(app.dispatch_host_events(batch.as_bytes()));
    let _ = app.render_frame(FrameId(3));
    assert!((*kb_height.borrow() - 312.0).abs() < 1e-4);
    assert!((*sa_top.borrow() - 47.0).abs() < 1e-4);
}

// ---------------------------------------------------------------------------
// 3. DirectHostHandle, DirectEventBus, use_direct_session_event & cleanup
// ---------------------------------------------------------------------------

static CANCELLED_SLABS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn mock_cancel(_ctx: *mut core::ffi::c_void, _slab_id: u64) -> i32 {
    CANCELLED_SLABS.fetch_add(1, Ordering::SeqCst);
    0
}

#[test]
fn direct_host_bind_unbind_and_session_event_cleanup() {
    let svc = HostServiceId(0x0042);
    let show_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let sid_h = Rc::new(RefCell::new(None::<LocalSignal<Option<u32>>>));
    let retained_seen = Rc::new(RefCell::new(Vec::<Vec<u8>>::new()));
    let session_seen = Rc::new(RefCell::new(Vec::<Vec<u8>>::new()));
    let bound_transitions = Rc::new(RefCell::new(Vec::<bool>::new()));

    let sh = Rc::clone(&show_h);
    let sid_c = Rc::clone(&sid_h);
    let ret_c = Rc::clone(&retained_seen);
    let ses_c = Rc::clone(&session_seen);
    let bt_c = Rc::clone(&bound_transitions);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let host = use_direct_host();
        create_effect(move || {
            bt_c.borrow_mut().push(host.is_bound());
        });

        let ret_inner = Rc::clone(&ret_c);
        use_direct_event(svc, 1, move |payload| {
            ret_inner.borrow_mut().push(payload.to_vec());
        });

        let show = Signal::new(true);
        let session = LocalSignal::new(Some(7u32));
        *sh.borrow_mut() = Some(show);
        *sid_c.borrow_mut() = Some(session);

        let ses_outer = Rc::clone(&ses_c);
        Node::new().child(Show::new(show, move || {
            let ses_inner = Rc::clone(&ses_outer);
            use_direct_session_event(svc, 2, session, move |payload| {
                ses_inner.borrow_mut().push(payload.to_vec());
            });
            Node::new()
        }))
    });

    // Seed a retained event BEFORE Frame-0 mount -> must deliver on mount!
    assert!(!app.dispatch_direct_event(svc, 1, NV_DIRECT_EVENT_FLAG_RETAINED, b"theme=dark"));
    assert_eq!(app.direct_events().retained_count(), 1);

    // Mount Frame 1.
    let _ = app.render_frame(FrameId(1));
    assert_eq!(retained_seen.borrow().as_slice(), &[b"theme=dark".to_vec()]);
    assert_eq!(app.direct_events().subscriber_count(), 2);
    assert_eq!(bound_transitions.borrow().as_slice(), &[false]);

    // Session 7 matches; session 99 is filtered out.
    let mut p7 = 7u32.to_le_bytes().to_vec();
    p7.extend_from_slice(b"hello7");
    let mut p99 = 99u32.to_le_bytes().to_vec();
    p99.extend_from_slice(b"hello99");
    assert!(app.dispatch_direct_event(svc, 2, 0, &p7));
    assert!(!app.dispatch_direct_event(svc, 2, 0, &p99));
    assert_eq!(session_seen.borrow().len(), 1);

    // Update reactive session_id signal to 99 in place (zero re-subscription).
    app.surface()
        .run_in_runtime(|| sid_h.borrow().expect("sid").set(Some(99)));
    let _ = app.render_frame(FrameId(2));
    assert!(!app.dispatch_direct_event(svc, 2, 0, &p7));
    assert!(app.dispatch_direct_event(svc, 2, 0, &p99));
    assert_eq!(session_seen.borrow().len(), 2);

    // Toggle Show off -> child scope disposes -> use_direct_session_event unregisters cleanly!
    app.surface()
        .run_in_runtime(|| show_h.borrow().expect("show").set(false));
    let _ = app.render_frame(FrameId(3));
    assert_eq!(app.direct_events().subscriber_count(), 1);
    assert!(!app.dispatch_direct_event(svc, 2, 0, &p99));

    // Bind DirectHostEnv, allocate a slab slot, then unbind -> cancels slab slot & clears retained.
    let before_cancels = CANCELLED_SLABS.load(Ordering::SeqCst);
    let mut env = NvDirectHostEnv::EMPTY;
    env.surface = NvSurfaceToken::new(SurfaceId::ROOT, 1);
    env.cancel_async_slot = Some(mock_cancel);
    app.bind_direct_host(Some(env));
    let _ = app.render_frame(FrameId(4));
    assert_eq!(bound_transitions.borrow().as_slice(), &[false, true]);
    assert!(app.direct_host().matches_env(Some(env)));

    let req_id = app
        .direct_host()
        .local_async()
        .insert(Box::new(|_, _| {}));
    app.direct_host().local_async().bind_slab_id(req_id, 77);
    assert_eq!(app.direct_host().local_async().len(), 1);

    // Unbinding must cancel slab 77 and clear retained snapshots.
    app.bind_direct_host(None);
    let _ = app.render_frame(FrameId(5));
    assert_eq!(CANCELLED_SLABS.load(Ordering::SeqCst), before_cancels + 1);
    assert_eq!(app.direct_host().local_async().len(), 0);
    assert_eq!(app.direct_events().retained_count(), 0);
    assert_eq!(bound_transitions.borrow().as_slice(), &[false, true, false]);
}

// ---------------------------------------------------------------------------
// 4. StateSlab cold-restore + Tier-2 hot-reload 3-way merge across restart
// ---------------------------------------------------------------------------

#[test]
fn state_slab_cold_restore_and_hot_reload_three_way_merge() {
    fn build_v1(
        count_default: i32,
        title_default: &'static str,
        count_out: Rc<RefCell<Option<Signal<i32>>>>,
        title_out: Rc<RefCell<Option<Signal<FlatStr>>>>,
    ) -> ReactiveRuntimeApp {
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
            let count = Signal::persisted("counter", count_default);
            let title = Signal::persisted("title", FlatStr::from(title_default));
            *count_out.borrow_mut() = Some(count);
            *title_out.borrow_mut() = Some(title);
            Node::new().child(Text(title))
        })
    }

    // Step 1: Mount base v0 (defaults: count=1, title="v0") and capture base snapshot.
    let c0 = Rc::new(RefCell::new(None));
    let t0 = Rc::new(RefCell::new(None));
    let mut app_v0 = build_v1(1, "v0", Rc::clone(&c0), Rc::clone(&t0));
    let _ = app_v0.render_frame(FrameId(1));
    let base_snap = app_v0.snapshot_state().expect("snap v0").to_vec();

    // User mutates `counter` (1 -> 50) while leaving `title` untouched ("v0").
    app_v0.surface().run_in_runtime(|| {
        c0.borrow().expect("c0").set(50);
    });
    let archived_snap = app_v0.snapshot_state().expect("snap user").to_vec();

    // Step 2: Cold restore into a fresh app instance (adopts counter=50, title="v0").
    let c_cold = Rc::new(RefCell::new(None));
    let t_cold = Rc::new(RefCell::new(None));
    let mut app_cold = build_v1(1, "v0", Rc::clone(&c_cold), Rc::clone(&t_cold));
    app_cold
        .restore_state(&archived_snap)
        .expect("restore cold");
    let _ = app_cold.render_frame(FrameId(1));
    assert_eq!(
        app_cold
            .surface()
            .run_in_runtime(|| c_cold.borrow().expect("c").get()),
        50
    );
    assert_eq!(app_cold.hydration_report().adopted, 2);

    // Step 3: Tier-2 hot-reload 3-way merge!
    // Code changed `title` default from "v0" -> "v2_new_title", while user only mutated `counter` (1 -> 50).
    // Result: `counter` keeps user's 50 (LocalOnlyDirty), `title` adopts code's "v2_new_title" (IncomingOnly)!
    let c_hr = Rc::new(RefCell::new(None));
    let t_hr = Rc::new(RefCell::new(None));
    let mut app_hr = build_v1(1, "v2_new_title", Rc::clone(&c_hr), Rc::clone(&t_hr));
    app_hr
        .stage_hot_reload(Some(&base_snap), &archived_snap, SlabConflictPolicy::PreferLocal)
        .expect("stage hot reload");
    let _ = app_hr.render_frame(FrameId(1));
    assert_eq!(
        app_hr
            .surface()
            .run_in_runtime(|| c_hr.borrow().expect("c_hr").get()),
        50
    );
    let root_child = app_hr.surface().store().children(NodeId::ROOT)[0];
    let text_node = app_hr.surface().store().children(root_child)[0];
    assert_eq!(
        app_hr.surface().store().row::<TextContent>(text_node).text(),
        "v2_new_title"
    );
    let report = app_hr.hydration_report();
    assert_eq!(report.adopted, 1);
    assert_eq!(report.adopted_incoming, 1);
}

// ---------------------------------------------------------------------------
// 5. MultiSurface: cross-surface SharedAtom / SharedSignal, DirectEventBus, traits
// ---------------------------------------------------------------------------

static GLOBAL_THEME_LABEL: SharedAtom<String> = SharedAtom::new(|| "light".to_owned());

#[test]
fn multi_surface_shared_atom_signal_direct_bus_and_traits() {
    let shared_sig = SharedSignal::new(10i32);
    let sig_a = shared_sig.clone();
    let sig_b = shared_sig.clone();

    let svc = HostServiceId(0x0055);
    let seen_bus_a = Rc::new(RefCell::new(0usize));
    let seen_bus_b = Rc::new(RefCell::new(0usize));
    let ba = Rc::clone(&seen_bus_a);
    let bb = Rc::clone(&seen_bus_b);

    let scheme_a = Rc::new(RefCell::new(ColorScheme::Light));
    let scheme_b = Rc::new(RefCell::new(ColorScheme::Light));
    let sa_c = Rc::clone(&scheme_a);
    let sb_c = Rc::clone(&scheme_b);

    let mut ms = MultiSurface::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let wc = Arc::clone(&wakes);
    ms.set_wake_sink(Arc::new(move || {
        wc.fetch_add(1, Ordering::Release);
    }));

    let id_a = SurfaceId::ROOT;
    let id_b = SurfaceId::new(2, 0);

    ms.add_view(id_a, move || {
        let atom = use_shared_atom(&GLOBAL_THEME_LABEL);
        let sig = sig_a.subscribe();
        use_direct_event(svc, 7, move |_| *ba.borrow_mut() += 1);
        create_effect(move || *sa_c.borrow_mut() = use_trait::<ColorScheme>());
        Node::new().child(Text(move || format!("{}:{}", atom.get(), sig.get())))
    });

    ms.add_view(id_b, move || {
        let atom = use_shared_atom(&GLOBAL_THEME_LABEL);
        let sig = sig_b.subscribe();
        use_direct_event(svc, 7, move |_| *bb.borrow_mut() += 1);
        create_effect(move || *sb_c.borrow_mut() = use_trait::<ColorScheme>());
        Node::new().child(Text(move || format!("{}:{}", atom.get(), sig.get())))
    });

    assert_eq!(ms.len(), 2);
    assert_eq!(ms.reconcile_all(FrameId(1)), 2);
    assert_eq!(ms.direct_event_subscriber_count(), 2);

    // Mutate SharedAtom + SharedSignal from outside -> wakes & syncs both surfaces!
    GLOBAL_THEME_LABEL.set("dark".to_owned());
    shared_sig.set(99);
    assert!(wakes.load(Ordering::Acquire) > 0);
    assert_eq!(ms.reconcile_all(FrameId(2)), 2);

    for id in [id_a, id_b] {
        let store = ms.get(id).expect("surface").surface().store();
        let child = store.children(NodeId::ROOT)[0];
        let txt = store.children(child)[0];
        assert_eq!(store.row::<TextContent>(txt).text(), "dark:99");
    }

    // Shared DirectEventBus fans out to both surfaces.
    assert!(ms.dispatch_direct_event(svc, 7, 0, b"ping"));
    assert_eq!(*seen_bus_a.borrow(), 1);
    assert_eq!(*seen_bus_b.borrow(), 1);

    // Broadcast trait update hits both surfaces.
    assert_eq!(ms.set_trait_all::<ColorScheme>(ColorScheme::Dark), 2);
    let _ = ms.reconcile_all(FrameId(3));
    assert_eq!(*scheme_a.borrow(), ColorScheme::Dark);
    assert_eq!(*scheme_b.borrow(), ColorScheme::Dark);

    // Removing surface A cleans up ONLY A's subscription while keeping B alive!
    let removed = ms.remove_surface(id_a);
    assert!(removed.is_some());
    drop(removed);
    assert_eq!(ms.direct_event_subscriber_count(), 1);
    assert!(ms.dispatch_direct_event(svc, 7, 0, b"ping2"));
    assert_eq!(*seen_bus_a.borrow(), 1);
    assert_eq!(*seen_bus_b.borrow(), 2);
}

// ---------------------------------------------------------------------------
// 6. ReactiveSurfaceApp (NvApp) + ReactiveMultiSurfaceNvApp routing
// ---------------------------------------------------------------------------

struct DemoSpec;

impl ReactiveAppSpec for DemoSpec {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        ReactiveSurface::new(surface_id, || {
            let props = use_host_props();
            Node::new().child(Text(move || {
                props.get_str("label").unwrap_or_else(|| "init".into())
            }))
        })
    }

    fn on_command(surface: &mut ReactiveSurface, name: &str, _payload: &[u8]) -> bool {
        let _ = surface;
        name == "handled_directly"
    }
}

#[test]
fn reactive_surface_app_nv_app_and_route_keyed_multi_surface() {
    let mut app = ReactiveSurfaceApp::<DemoSpec>::create(SurfaceId::ROOT);
    let frame1 = app.render(FrameId(1));
    assert!(!frame1.is_empty(), "NV02 frame 1 must emit bytes");

    let mut w = BinWriter::new();
    w.map(|m| {
        m.key("label").str("hello-nv-app");
    });
    assert!(app.set_props_binary(&w.finish().expect("map")).expect("set"));
    let frame2 = app.render(FrameId(2));
    assert!(!frame2.is_empty());

    // Handled command skips HostCommands queue; unhandled command enqueues.
    assert!(app.dispatch_command_binary("handled_directly", b""));
    assert!(app.host_commands().drain().is_empty());
    assert!(app.dispatch_command_binary("queued_cmd", b"123"));
    assert_eq!(
        app.host_commands().drain(),
        vec![("queued_cmd".to_owned(), b"123".to_vec())]
    );

    let sz = app.measure(NvSizeConstraints {
        min_w: 10.0,
        max_w: 320.0,
        min_h: 20.0,
        max_h: 200.0,
    });
    assert_eq!((sz.width, sz.height), (320.0, 200.0));

    // Route-keyed multi-surface app.
    struct RoutedApp;
    impl ReactiveMultiSurfaceApp for RoutedApp {
        fn mount_surface(ctx: SurfaceMountCtx) -> AnyView {
            let label = format!("route:{}:{}", ctx.surface_key(), ctx.initial_props().len());
            AnyView::new(Node::new().child(Text(label)))
        }

        fn default_surface_key(_surface_id: SurfaceId) -> &'static str {
            "home"
        }
    }

    let mut routed = create_multi_surface::<RoutedApp>(SurfaceId::ROOT, "popover", vec![1, 2, 3]);
    let _ = routed.render_frame(FrameId(1));
    let child = routed.surface().store().children(NodeId::ROOT)[0];
    let txt = routed.surface().store().children(child)[0];
    assert_eq!(
        routed.surface().store().row::<TextContent>(txt).text(),
        "route:popover:3"
    );

    // Switching SURFACE_KEY_PROP dynamically remounts to the new route.
    let mut pw = BinWriter::new();
    pw.map(|m| {
        m.key(SURFACE_KEY_PROP).str("settings");
        m.key(INITIAL_PROPS_PROP).bytes(b"xy");
    });
    assert!(routed
        .set_props_binary(&pw.finish().expect("props"))
        .expect("set route props"));
    let _ = routed.render_frame(FrameId(2));
    let child2 = routed.surface().store().children(NodeId::ROOT)[0];
    let txt2 = routed.surface().store().children(child2)[0];
    assert_eq!(
        routed.surface().store().row::<TextContent>(txt2).text(),
        "route:settings:2"
    );

    let mut nv_routed = ReactiveMultiSurfaceNvApp::<RoutedApp>::create(SurfaceId::ROOT);
    assert!(!nv_routed.render(FrameId(1)).is_empty());
}

// ---------------------------------------------------------------------------
// 7. Edits of the source while the app runs (`feature = "origins"`)
// ---------------------------------------------------------------------------

#[cfg(feature = "origins")]
#[test]
fn an_edit_of_the_source_is_on_screen_with_the_next_frame() {
    use nativeview_codec::NvEncode;
    use nativeview_engine::{CapabilityUnsupported, HotPatchMsg};
    use nativeview_style_live::{Code, Edit, Expr};

    let line = line!() + 1;
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || Text("before"));
    assert!(matches!(app.render_frame(FrameId(1)), AppFrame::Direct { .. }));
    let text = app.surface().store().children(NodeId::ROOT)[0];
    let edits = |line: u32| {
        let code = Code::Value(Expr::Str("after".into()));
        let edit = Edit { file: file!().into(), line, column: 69, code };
        HotPatchMsg::SourceEdits { generation: 1, edits: vec![edit].encode_to_vec().unwrap() }
    };
    assert_eq!(app.apply_hot_patch(&edits(line)), Ok(true));
    assert!(matches!(app.render_frame(FrameId(2)), AppFrame::Direct { .. }));
    assert_eq!(app.surface().store().row::<TextContent>(text).text(), "after");
    // What it does not know has to be built.
    let status = HotPatchMsg::DevStatus { message: String::new(), latency_ms: 0 };
    assert_eq!(app.apply_hot_patch(&status), Err(CapabilityUnsupported));
}

// ---------------------------------------------------------------------------
// 8. StateFile disk roundtrip + corrupt file rejection
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn state_file_roundtrip_and_corrupt_rejection() {
    let dir = std::env::temp_dir().join(format!(
        "nv_app_state_file_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("app_state.nv");

    // 1. Mount app with persisted + volatile signals, mutate both, save to disk.
    let p_sig = Rc::new(RefCell::new(None::<Signal<i32>>));
    let v_sig = Rc::new(RefCell::new(None::<Signal<i32>>));
    let p1 = Rc::clone(&p_sig);
    let v1 = Rc::clone(&v_sig);
    let mut app1 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let persisted = Signal::persisted("score", 0i32);
        let volatile = Signal::new(100i32).volatile();
        *p1.borrow_mut() = Some(persisted);
        *v1.borrow_mut() = Some(volatile);
        Node::new().opacity(1.0f32)
    });
    let _ = app1.render_frame(FrameId(1));
    app1.surface().run_in_runtime(|| {
        p_sig.borrow().expect("p").set(777);
        v_sig.borrow().expect("v").set(999);
    });

    let outcome = nativeview_app::save_persisted_state(&path, 1, app1.surface()).expect("save");
    assert!(outcome.byte_len.0 > 24);

    // 2. Cold restart: persisted slot restores 777; volatile slot stays at default 100!
    let p2_sig = Rc::new(RefCell::new(None::<Signal<i32>>));
    let v2_sig = Rc::new(RefCell::new(None::<Signal<i32>>));
    let p2 = Rc::clone(&p2_sig);
    let v2 = Rc::clone(&v2_sig);
    let mut app2 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let persisted = Signal::persisted("score", 0i32);
        let volatile = Signal::new(100i32).volatile();
        *p2.borrow_mut() = Some(persisted);
        *v2.borrow_mut() = Some(volatile);
        Node::new().opacity(1.0f32)
    });
    assert!(nativeview_app::load_persisted_state(&path, 1, app2.surface()).expect("load"));
    let _ = app2.render_frame(FrameId(1));
    assert_eq!(
        app2.surface().run_in_runtime(|| p2_sig.borrow().expect("p2").get()),
        777
    );
    assert_eq!(
        app2.surface().run_in_runtime(|| v2_sig.borrow().expect("v2").get()),
        100
    );

    // 3. Corrupt outer NV_STATE envelope -> rejected & quarantined.
    std::fs::write(&path, b"CORRUPT_GARBAGE_BYTES_0123456789").expect("write corrupt");
    let app3 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || Node::new().opacity(1.0f32));
    assert!(matches!(
        nativeview_app::load_persisted_state(&path, 1, app3.surface()),
        Err(PersistenceError::Corrupt(_))
    ));

    // 4. Valid NV_STATE envelope wrapping corrupt inner NVSS slab -> rejected & quarantined.
    let mut store = ReactiveStateFile::open(&path, 1).expect("open fresh");
    store
        .inner_mut()
        .save(b"NOT_A_VALID_NVSS_SLAB_PAYLOAD_1234567890")
        .expect("write bad inner slab");
    let mut app4 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || Node::new().opacity(1.0f32));
    assert!(matches!(
        store.load_into_app(&mut app4),
        Err(PersistenceError::Corrupt(_))
    ));

    // 5. Verify direct_store_mut works cleanly with Visual table mutation.
    let _ = app4.render_frame(FrameId(1));
    let node = app4.surface().store().children(NodeId::ROOT)[0];
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_table_event(nativeview_abi::TableEventInput { table: NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node, timestamp: TimestampUs(1), flags: EventFlags::EMPTY, payload: [0; 6] }, InteractionEvent::PointerDown.event_id(), &[]);
    let _ = app4.dispatch_events(batch.as_validated());
    assert!((app4.direct_store().expect("store").row::<Visual>(node).opacity() - 1.0).abs() < 1e-6);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn take_key_outcome_round_trips_through_reactive_runtime_and_surface_app() {
    struct KeySpec;
    impl ReactiveAppSpec for KeySpec {
        fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
            ReactiveSurface::new(surface_id, || Node::new().opacity(1.0f32))
        }
    }

    let mut rt_app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || Node::new().opacity(1.0f32));
    let _ = rt_app.render_frame(FrameId(1));

    let mut key_batch = EventBatchBuf::new();
    key_batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "x", code: "KeyX", flags: EventFlags::EMPTY, key_code: 88 });
    assert!(!rt_app.dispatch_events(key_batch.as_validated()));
    assert!(
        rt_app.take_key_outcome().is_unconsumed(),
        "ReactiveRuntimeApp must forward take_key_outcome from ReactiveSurface"
    );
    assert!(
        !rt_app.take_key_outcome().is_unconsumed(),
        "take_key_outcome must clear after reading"
    );

    let mut press_batch = EventBatchBuf::new();
    press_batch.push_press(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(2), 1.0, 1.0);
    let _ = rt_app.dispatch_events(press_batch.as_validated());
    assert!(!rt_app.take_key_outcome().is_unconsumed());

    let mut surface_app = ReactiveSurfaceApp::<KeySpec>::create(SurfaceId::ROOT);
    let _ = surface_app.render(FrameId(1));
    assert!(!surface_app.dispatch_events(key_batch.as_validated()));
    assert!(
        surface_app.take_key_outcome().is_unconsumed(),
        "ReactiveSurfaceApp must forward take_key_outcome from ReactiveRuntimeApp"
    );
    assert!(!surface_app.take_key_outcome().is_unconsumed());
}
