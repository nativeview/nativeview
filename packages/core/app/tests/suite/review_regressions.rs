//! Adversarial review regression tests for wakes, `MultiSurface`, and `DirectEventBus`
//! (Findings #2, #3, #4, #10, #12, #13).

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use nativeview_abi::{
    FrameId, HostServiceId, NodeId, NvBufferSlice, NvDirectHostEnv, NvHostCallbacks,
    NvSurfaceToken, SurfaceId, METHOD_WINDOW_REQUEST_FRAME, NV_DIRECT_EVENT_FLAG_RETAINED,
    SERVICE_WINDOW,
};
use nativeview_app::prelude::*;
use nativeview_app::{MultiSurface, ReactiveRuntimeApp};
use nativeview_engine::{RuntimeApp, WakeBridge};
use nativeview_reactive::{spawn, SharedAtom, Signal};
use nativeview_tables::tables::TextContent;

// ---------------------------------------------------------------------------
// #2: Two-round wake regression for cdylib (`bind_host`) & `MultiSurface`
// ---------------------------------------------------------------------------

static WAKE_ATOM_CDYLIB: SharedAtom<u32> = SharedAtom::new(|| 0);
static WAKE_ATOM_MULTI: SharedAtom<u32> = SharedAtom::new(|| 0);

unsafe extern "C" fn mock_host_invoke(
    host_ctx: *mut core::ffi::c_void,
    service_id: u32,
    method_id: u32,
    _req_id: u64,
    _req: NvBufferSlice,
    _out_buf: *mut u8,
    _out_cap: usize,
    _out_len: *mut usize,
) -> i32 {
    if service_id == SERVICE_WINDOW && method_id == METHOD_WINDOW_REQUEST_FRAME {
        // SAFETY: Test passes pointer to a live `AtomicUsize` for the duration of `bind_host`.
        let counter = unsafe { &*(host_ctx as *const AtomicUsize) };
        counter.fetch_add(1, Ordering::SeqCst);
    }
    0
}

#[test]
fn bind_host_two_round_wake_does_not_starve_after_first_wake() {
    let wake_hits = Box::new(AtomicUsize::new(0));
    let ctx_ptr = (&*wake_hits as *const AtomicUsize) as *mut core::ffi::c_void;

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let atom = use_shared_atom(&WAKE_ATOM_CDYLIB);
        Node::new().child(Text(move || format!("v={}", atom.get())))
    });
    app.bind_host(Some(NvHostCallbacks {
        host_ctx: ctx_ptr,
        invoke: Some(mock_host_invoke),
        channel_publish: None,
    }));
    let _ = app.reconcile(FrameId(1));
    wake_hits.store(0, Ordering::SeqCst);

    // Round 1: SharedAtom mutation fires invoke once, then reconcile clears pending latch.
    WAKE_ATOM_CDYLIB.set(1);
    assert_eq!(wake_hits.load(Ordering::SeqCst), 1);
    let _ = app.reconcile(FrameId(2));

    // Round 2: Second SharedAtom mutation MUST fire invoke again (no permanent wake starvation!).
    WAKE_ATOM_CDYLIB.set(2);
    assert_eq!(wake_hits.load(Ordering::SeqCst), 2);
    let _ = app.reconcile(FrameId(3));

    app.bind_host(None);
}

#[test]
fn multi_surface_set_wake_sink_fires_across_multiple_rounds() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let wc = Arc::clone(&wakes);

    let mut ms = MultiSurface::new();
    ms.set_wake_sink(Arc::new(move || {
        wc.fetch_add(1, Ordering::SeqCst);
    }));
    ms.add_view(SurfaceId::ROOT, || {
        let atom = use_shared_atom(&WAKE_ATOM_MULTI);
        Node::new().child(Text(move || format!("a={}", atom.get())))
    });
    ms.add_view(SurfaceId::new(2, 0), || {
        let atom = use_shared_atom(&WAKE_ATOM_MULTI);
        Node::new().child(Text(move || format!("b={}", atom.get())))
    });

    let _ = ms.reconcile_all(FrameId(1));
    wakes.store(0, Ordering::SeqCst);

    // Round 1
    WAKE_ATOM_MULTI.set(10);
    assert!(wakes.load(Ordering::SeqCst) > 0);
    assert_eq!(ms.reconcile_all(FrameId(2)), 2);

    // Round 2 (must wake again after reconcile_all cleared each surface's pending latch)
    wakes.store(0, Ordering::SeqCst);
    WAKE_ATOM_MULTI.set(20);
    assert!(wakes.load(Ordering::SeqCst) > 0);
    assert_eq!(ms.reconcile_all(FrameId(3)), 2);
}

// ---------------------------------------------------------------------------
// #3 & #4: MultiSurface per-surface DirectEventBus fan-out + per-surface DirectHostEnv
// ---------------------------------------------------------------------------

#[test]
fn multi_surface_dispatch_direct_event_mutates_per_surface_signals_and_seeds_retained() {
    let svc = HostServiceId(0x0066);
    let id_a = SurfaceId::ROOT;
    let id_b = SurfaceId::new(2, 0);

    let mut ms = MultiSurface::new();
    ms.add_view(id_a, move || {
        let sig_a = Signal::new(0i32);
        use_direct_event(svc, 1, move |payload| {
            sig_a.set(i32::from(payload[0]));
        });
        Node::new().child(Text(move || format!("A:{}", sig_a.get())))
    });
    assert_eq!(ms.reconcile_all(FrameId(1)), 1);
    assert!(ms.dispatch_direct_event(svc, 1, NV_DIRECT_EVENT_FLAG_RETAINED, &[11]));
    assert_eq!(ms.retained_direct_event_count(), 1);

    // Add Surface B late: must inherit retained `[11]` inside its own runtime on mount!
    ms.add_view(id_b, move || {
        let sig_b = Signal::new(0i32);
        use_direct_event(svc, 1, move |payload| {
            sig_b.set(i32::from(payload[0]) * 10);
        });
        Node::new().child(Text(move || format!("B:{}", sig_b.get())))
    });
    let _ = ms.reconcile_all(FrameId(2));

    let read_text = |ms: &MultiSurface, id: SurfaceId| -> String {
        let store = ms.get(id).expect("surface").surface().store();
        let child = store.children(NodeId::ROOT)[0];
        let txt = store.children(child)[0];
        store.row::<TextContent>(txt).text().to_owned()
    };
    assert_eq!(read_text(&ms, id_a), "A:11");
    assert_eq!(read_text(&ms, id_b), "B:110");

    // Fan-out non-retained event mutates BOTH surfaces' Signals in their own runtimes cleanly!
    assert!(ms.dispatch_direct_event(svc, 1, 0, &[5]));
    assert_eq!(ms.reconcile_all(FrameId(3)), 2);
    assert_eq!(read_text(&ms, id_a), "A:5");
    assert_eq!(read_text(&ms, id_b), "B:50");
}

#[test]
fn multi_surface_per_surface_bind_direct_host_and_unbind_all() {
    let svc = HostServiceId(0x0067);
    let id_a = SurfaceId::ROOT;
    let id_b = SurfaceId::new(2, 0);

    let mut ms = MultiSurface::new();
    ms.add_view(id_a, Node::new);
    ms.add_view(id_b, Node::new);
    let _ = ms.reconcile_all(FrameId(1));

    let mut env_a = NvDirectHostEnv::EMPTY;
    env_a.surface = NvSurfaceToken::new(id_a, 1);
    let mut env_b = NvDirectHostEnv::EMPTY;
    env_b.surface = NvSurfaceToken::new(id_b, 2);

    // Mismatched SurfaceId token must be rejected without mutating binding!
    assert!(!ms.bind_direct_host(id_a, Some(env_b)));
    assert!(ms.get(id_a).unwrap().direct_host().peek_env().is_none());

    // Missing surface must return false.
    let mut env_missing = NvDirectHostEnv::EMPTY;
    env_missing.surface = NvSurfaceToken::new(SurfaceId::new(99, 0), 1);
    assert!(!ms.bind_direct_host(SurfaceId::new(99, 0), Some(env_missing)));

    // Binding each surface with its own env succeeds without cross-surface broadcast.
    assert!(ms.bind_direct_host(id_a, Some(env_a)));
    assert!(ms.get(id_a).unwrap().direct_host().matches_env(Some(env_a)));
    assert!(ms.get(id_b).unwrap().direct_host().peek_env().is_none());

    assert!(ms.bind_direct_host(id_b, Some(env_b)));
    assert!(ms.get(id_b).unwrap().direct_host().matches_env(Some(env_b)));

    // Seed retained event then unbind all -> clears both surfaces and shared retained cache.
    let _ = ms.dispatch_direct_event(svc, 1, NV_DIRECT_EVENT_FLAG_RETAINED, b"x");
    assert_eq!(ms.retained_direct_event_count(), 1);
    ms.unbind_direct_host_all();
    assert_eq!(ms.retained_direct_event_count(), 0);
    assert!(ms.get(id_a).unwrap().direct_host().peek_env().is_none());
    assert!(ms.get(id_b).unwrap().direct_host().peek_env().is_none());
    assert_eq!(ms.get(id_a).unwrap().direct_events().retained_count(), 0);
    assert_eq!(ms.get(id_b).unwrap().direct_events().retained_count(), 0);
}

// ---------------------------------------------------------------------------
// #10: install_wake_bridge external guard, waker re-arming, and dirty_work check
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct ReadyChannel {
    inner: Arc<Mutex<(bool, Option<Waker>)>>,
}

impl ReadyChannel {
    fn trigger(&self) {
        let waker = {
            let mut g = self.inner.lock().expect("lock");
            g.0 = true;
            g.1.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

struct ReadyFut(ReadyChannel);

impl Future for ReadyFut {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut g = self.0.inner.lock().expect("lock");
        if g.0 {
            Poll::Ready(())
        } else {
            g.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[test]
fn install_wake_bridge_protects_external_sink_rearms_tasks_and_reports_dirty_work() {
    let ch = ReadyChannel::default();
    let ch_spawn = ch.clone();
    let sig_h = Rc::new(RefCell::new(None::<Signal<i32>>));
    let sh = Rc::clone(&sig_h);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let sig = Signal::new(0i32);
        *sh.borrow_mut() = Some(sig);
        let ch_inner = ch_spawn.clone();
        spawn(async move {
            ReadyFut(ch_inner).await;
            sig.set(99);
        });
        Node::new().child(Text(move || format!("{}", sig.get())))
    });

    // Mount and park the async task on the internal wake bridge FIRST.
    let _ = app.render_frame(FrameId(1));
    assert!(!app.poll_async_work());

    // Now install an external WakeBridge -> must re-arm the surface's host_waker!
    let ext_bridge = Arc::new(WakeBridge::new());
    let ext_hits = Arc::new(AtomicUsize::new(0));
    let eh = Arc::clone(&ext_hits);
    ext_bridge.set_sink(Arc::new(move || {
        eh.fetch_add(1, Ordering::SeqCst);
    }));
    assert!(!app.install_wake_bridge(Arc::clone(&ext_bridge)));

    // Calling set_wake_sink / clear_wake_sink must be a no-op once external bridge is installed.
    let rogue_hits = Arc::new(AtomicUsize::new(0));
    let rh = Arc::clone(&rogue_hits);
    app.set_wake_sink(Arc::new(move || {
        rh.fetch_add(1, Ordering::SeqCst);
    }));
    app.clear_wake_sink();

    // Resolving the previously-parked task WITHOUT another poll_async_work MUST wake ext_bridge!
    let sender = ch.clone();
    std::thread::spawn(move || sender.trigger())
        .join()
        .expect("join");
    assert!(ext_bridge.is_pending());
    assert_eq!(ext_hits.load(Ordering::SeqCst), 1);
    assert_eq!(rogue_hits.load(Ordering::SeqCst), 0);

    assert!(app.poll_async_work());
    let _ = app.render_frame(FrameId(2));

    // Mutate a signal so has_dirty_work() is true -> install_wake_bridge must return true!
    app.surface()
        .run_in_runtime(|| sig_h.borrow().unwrap().set(100));
    let ext_bridge_2 = Arc::new(WakeBridge::new());
    assert!(app.install_wake_bridge(ext_bridge_2));
}

// ---------------------------------------------------------------------------
// #12: DirectEventBus re-check filter, lazy prune, FIFO order, instant pre-flush session filter
// ---------------------------------------------------------------------------

#[test]
fn direct_event_bus_recheck_filter_lazy_prune_fifo_and_instant_session_filter() {
    let svc = HostServiceId(0x0088);
    let bus = DirectEventBus::new();

    // (a) Re-check filter inside invoke when S1 mutates S2's filter during dispatch.
    let s2_ran = Rc::new(Cell::new(false));
    let s2_ran_c = Rc::clone(&s2_ran);
    let s2_holder: Rc<RefCell<Option<DirectEventSubscription>>> = Rc::new(RefCell::new(None));
    let s2_for_s1 = Rc::clone(&s2_holder);

    let _s1 = bus.subscribe_for_session(svc, 1, Some(7), move |_| {
        if let Some(ref s2) = *s2_for_s1.borrow() {
            s2.set_session_id(Some(99));
        }
    });
    *s2_holder.borrow_mut() = Some(bus.subscribe_for_session(svc, 1, Some(7), move |_| {
        s2_ran_c.set(true);
    }));

    let mut p7 = 7u32.to_le_bytes().to_vec();
    p7.extend_from_slice(b"data");
    assert!(bus.dispatch(svc, 1, 0, &p7));
    assert!(!s2_ran.get(), "S2 must be skipped after S1 changed its filter");
    drop(_s1);
    *s2_holder.borrow_mut() = None;

    // (b) Lazy prune when unsubscribe happens during with_retained (try_borrow_mut == Err).
    let _ = bus.dispatch(svc, 2, NV_DIRECT_EVENT_FLAG_RETAINED, b"snap");
    let sub_drop = Rc::new(RefCell::new(Some(bus.subscribe(svc, 3, |_| {}))));
    assert_eq!(bus.subscriber_count(), 1);
    let sd = Rc::clone(&sub_drop);
    bus.with_retained(svc, 2, |_| {
        let taken = sd.borrow_mut().take();
        drop(taken);
    });
    assert_eq!(bus.subscriber_count(), 0);
    assert!(!bus.dispatch(svc, 3, 0, b"after_prune"));
    assert_eq!(bus.subscriber_count(), 0);

    // (c) FIFO ordering preserved after unsubscribing an earlier subscriber.
    let order = Rc::new(RefCell::new(Vec::<u32>::new()));
    let o1 = Rc::clone(&order);
    let o2 = Rc::clone(&order);
    let o3 = Rc::clone(&order);
    let sub1 = bus.subscribe(svc, 4, move |_| o1.borrow_mut().push(1));
    let _sub2 = bus.subscribe(svc, 4, move |_| o2.borrow_mut().push(2));
    let _sub3 = bus.subscribe(svc, 4, move |_| o3.borrow_mut().push(3));
    drop(sub1);
    assert!(bus.dispatch(svc, 4, 0, b"go"));
    assert_eq!(order.borrow().as_slice(), &[2, 3]);

    // (d) Instant pre-flush filtering in use_direct_session_event (FlushMode::Manual).
    let sid_h = Rc::new(RefCell::new(None::<LocalSignal<Option<u32>>>));
    let seen = Rc::new(RefCell::new(Vec::<u32>::new()));
    let sh = Rc::clone(&sid_h);
    let sc = Rc::clone(&seen);
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let sid = LocalSignal::new(Some(7u32));
        *sh.borrow_mut() = Some(sid);
        use_direct_session_event(svc, 5, sid, move |payload| {
            let id = u32::from_le_bytes(payload[..4].try_into().unwrap());
            sc.borrow_mut().push(id);
        });
        Node::new()
    });
    let _ = app.render_frame(FrameId(1));

    let p99 = 99u32.to_le_bytes();
    // Mutate session signal WITHOUT calling render_frame / flush!
    app.surface()
        .run_in_runtime(|| sid_h.borrow().unwrap().set(Some(99)));
    assert!(!app.dispatch_direct_event(svc, 5, 0, &p7));
    assert!(app.dispatch_direct_event(svc, 5, 0, &p99));
    assert_eq!(seen.borrow().as_slice(), &[99]);
}

// ---------------------------------------------------------------------------
// #13: MultiSurface::insert_surface drops old surface BEFORE constructing/binding replacement
// ---------------------------------------------------------------------------

#[test]
fn multi_surface_insert_surface_drops_old_before_binding_replacement() {
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let log1 = Rc::clone(&log);
    let log2 = Rc::clone(&log);

    let mut ms = MultiSurface::new();
    let id = SurfaceId::ROOT;
    ms.add_view(id, move || {
        let l = Rc::clone(&log1);
        on_cleanup(move || l.borrow_mut().push("old_dropped"));
        Node::new()
    });
    let _ = ms.reconcile_all(FrameId(1));

    let replacement = ReactiveSurface::new(id, move || {
        log2.borrow_mut().push("new_mounted");
        Node::new()
    });
    assert!(log.borrow().is_empty());
    let _ = ms.insert_surface(replacement);
    assert_eq!(
        log.borrow().as_slice(),
        &["old_dropped"],
        "old surface must drop inside insert_surface before replacement mounts"
    );
    let _ = ms.reconcile_all(FrameId(2));
    assert_eq!(log.borrow().as_slice(), &["old_dropped", "new_mounted"]);
}

// ---------------------------------------------------------------------------
// #14: ReactiveRuntimeApp root LayoutEvent::Layout updates SizeClass & survives inherit_host_state_from
// ---------------------------------------------------------------------------

#[test]
fn root_layout_event_updates_reactive_size_class_and_preserves_across_inherit() {
    use nativeview_abi::{EventBatchBuf, TimestampUs};
    use nativeview_interop::traits::{use_trait, SizeClass};
    use nativeview_view::Text;

    let observed = Rc::new(RefCell::new(Vec::<SizeClass>::new()));
    let obs = Rc::clone(&observed);
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let obs = Rc::clone(&obs);
        Text(move || {
            let sc = use_trait::<SizeClass>();
            obs.borrow_mut().push(sc);
            format!("{sc:?}")
        })
    });

    // Pre-mount initial viewport (desktop 1280x840) sets SizeClass::Expanded before Frame 0.
    let mut ev = EventBatchBuf::with_capacity(1, 0);
    ev.push_viewport(SurfaceId::ROOT, TimestampUs::ZERO, 1280.0, 840.0);
    let _ = app.dispatch_events(ev.as_validated());
    let _ = app.render_frame(FrameId(1));
    assert_eq!(observed.borrow().as_slice(), &[SizeClass::Expanded]);

    // 1px resize within Expanded does NOT dirty a SizeClass-only observer.
    ev.clear();
    ev.push_viewport(SurfaceId::ROOT, TimestampUs::ZERO, 1281.0, 840.0);
    assert!(!app.dispatch_events(ev.as_validated()));

    // Crossing Expanded -> Compact -> Expanded dirties and updates reactively both ways.
    ev.clear();
    ev.push_viewport(SurfaceId::ROOT, TimestampUs::ZERO, 390.0, 844.0);
    assert!(app.dispatch_events(ev.as_validated()));
    let _ = app.render_frame(FrameId(2));
    ev.clear();
    ev.push_viewport(SurfaceId::ROOT, TimestampUs::ZERO, 1280.0, 840.0);
    assert!(app.dispatch_events(ev.as_validated()));
    let _ = app.render_frame(FrameId(3));
    assert_eq!(
        observed.borrow().as_slice(),
        &[SizeClass::Expanded, SizeClass::Compact, SizeClass::Expanded]
    );

    // State-restore rebuild preserves viewport SizeClass via inherit_host_state_from.
    let mut rebuilt = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    rebuilt.inherit_host_state_from(&mut app);
    assert_eq!(rebuilt.traits().peek::<SizeClass>(), SizeClass::Expanded);

    // inherit_host_state_from does NOT clobber an already-set viewport on `self`.
    let mut preconfigured = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    ev.clear();
    ev.push_viewport(SurfaceId::ROOT, TimestampUs::ZERO, 390.0, 844.0);
    let _ = preconfigured.dispatch_events(ev.as_validated());
    preconfigured.inherit_host_state_from(&mut rebuilt);
    assert_eq!(preconfigured.traits().peek::<SizeClass>(), SizeClass::Compact);

    // inherit_host_state_from ignores non-finite dimensions on `prev`.
    let mut bad = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    bad.surface().run_in_runtime(|| {
        bad.traits().set::<nativeview_interop::traits::ContainerSize>(nativeview_interop::traits::ContainerSize {
            width: f32::NAN,
            height: f32::INFINITY,
            class: SizeClass::Expanded,
        });
    });
    let mut clean = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    clean.inherit_host_state_from(&mut bad);
    assert_eq!(clean.traits().peek::<nativeview_interop::traits::ContainerSize>().width, 0.0);
}

#[test]
fn inherit_host_state_from_preserves_every_builtin_and_host_trait() {
    use nativeview_abi::keyboard::{KeyboardInsetFlags, KeyboardInsets};
    use nativeview_abi::{ColorScheme, DeviceTier, DisplayCornerRadii, DisplayCutout};
    use nativeview_interop::traits::{
        BuiltinTraits, CanHover, ContainerSize, DeviceFormFactor, HasHardwareKeyboard, HighContrast,
        HostToolkit, Locale, PlatformOs, PointerKind, Printing, RealizedTables, ReducedMotion,
        SafeAreaInsets, ScaleFactor, SizeClass, TextScale, TraitOverrides, UiDensity,
    };

    let mut prev = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    let cutout = DisplayCutout::dynamic_island(393.0);
    let corners = DisplayCornerRadii::uniform(55.0, true);
    let safe = SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0);
    let kb = KeyboardInsets::new(310.0, 250, KeyboardInsetFlags::VISIBLE);
    let locale = Locale::new("de-DE");
    let tables = RealizedTables::from_keys([1, 4, 7]);
    let mut ov = TraitOverrides::new();
    ov.set::<PlatformOs>(PlatformOs::Ios);
    ov.set::<DeviceFormFactor>(DeviceFormFactor::Phone);
    ov.set::<HostToolkit>(HostToolkit::UiKit);
    ov.set::<SafeAreaInsets>(safe);
    ov.set::<KeyboardInsets>(kb);
    ov.set::<ScaleFactor>(3.0);
    ov.set::<PointerKind>(PointerKind::Coarse);
    ov.set::<CanHover>(false);
    ov.set::<HasHardwareKeyboard>(false);
    ov.set::<ColorScheme>(ColorScheme::Dark);
    ov.set::<ReducedMotion>(true);
    ov.set::<HighContrast>(true);
    ov.set::<TextScale>(1.5);
    ov.set::<UiDensity>(UiDensity::Compact);
    ov.set::<Locale>(locale);
    ov.set::<DeviceTier>(DeviceTier::Constrained);
    ov.set::<DisplayCutout>(cutout);
    ov.set::<DisplayCornerRadii>(corners);
    ov.set::<RealizedTables>(tables.clone());
    ov.set::<Printing>(true);
    prev.surface().run_in_runtime(|| {
        prev.traits().apply_overrides(&ov);
        let _ = prev.traits().update_viewport(393.0, 852.0);
    });

    let mut rebuilt = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    rebuilt.inherit_host_state_from(&mut prev);

    // Exhaustive destructure so adding a new BuiltinTraits field fails to compile until checked.
    let BuiltinTraits {
        platform_os, device_form_factor, host_toolkit, size_class, vertical_size_class,
        container_size, orientation, safe_area, keyboard_insets, scale_factor, pointer_kind,
        can_hover, has_hardware_keyboard, color_scheme, reduced_motion, high_contrast,
        text_scale, ui_density, locale: got_locale, device_tier, display_cutout, display_corners,
        browser_viewport_alignment: _,
    } = *rebuilt.traits().peek_environment().builtins();
    assert_eq!(platform_os, PlatformOs::Ios);
    assert_eq!(device_form_factor, DeviceFormFactor::Phone);
    assert_eq!(host_toolkit, HostToolkit::UiKit);
    assert_eq!(size_class, SizeClass::Compact);
    assert_eq!(vertical_size_class, SizeClass::Medium);
    assert_eq!(container_size, ContainerSize::new(393.0, 852.0));
    assert_eq!(orientation, nativeview_interop::traits::ViewportOrientation::Portrait);
    assert_eq!(safe_area, safe);
    assert_eq!(keyboard_insets, kb);
    assert_eq!(scale_factor, 3.0);
    assert_eq!(pointer_kind, PointerKind::Coarse);
    assert!(!can_hover);
    assert!(!has_hardware_keyboard);
    assert_eq!(color_scheme, ColorScheme::Dark);
    assert!(reduced_motion);
    assert!(high_contrast);
    assert_eq!(text_scale, 1.5);
    assert_eq!(ui_density, UiDensity::Compact);
    assert_eq!(got_locale, locale);
    assert_eq!(device_tier, DeviceTier::Constrained);
    assert_eq!(display_cutout, cutout);
    assert_eq!(display_corners, corners);
    assert_eq!(rebuilt.traits().peek::<RealizedTables>(), tables);
    assert!(rebuilt.traits().peek::<Printing>());
}
