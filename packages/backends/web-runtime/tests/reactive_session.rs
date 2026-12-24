//! Integration tests for `ReactiveWebApp` through `WebAppSession`:
//! mount, reactive updates, DOM events, `HostProps`, `StateSlab` snapshot/restore,
//! `DirectEventBus` push delivery, `MAX_PUMPS` async wake discipline, and dev hot-patching.

#![cfg(not(target_arch = "wasm32"))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Wake, Waker};

use nativeview_abi::{BinWriter, EventBatchBuf, HostServiceId, SurfaceId, TimestampUs};
use nativeview_app::{use_direct_event, use_host_props, ReactiveRuntimeApp};
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{ReactiveWebApp, WebAppSession};
use nativeview_engine::Viewport;
use nativeview_reactive::{spawn, LocalSignal, Signal};
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, Text};

struct CounterWaker(AtomicUsize);

impl Wake for CounterWaker {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn default_vp() -> Viewport {
    Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    }
}

#[test]
fn reactive_web_app_mount_events_host_props_direct_events_and_snapshot_roundtrip() {
    let direct_seen = Rc::new(RefCell::new(Vec::<Vec<u8>>::new()));
    let direct_seen_cap = Rc::clone(&direct_seen);
    let direct_service = HostServiceId(0x0042);

    let build_app = move |sid: SurfaceId, seen: Rc<RefCell<Vec<Vec<u8>>>>| {
        ReactiveRuntimeApp::from_view(sid, move || {
            let count = Signal::new(0u32);
            let props = use_host_props();
            let title = move || props.get_str("title").unwrap_or_else(|| "default".to_owned());

            let seen_cb = Rc::clone(&seen);
            use_direct_event(direct_service, 7, move |payload| {
                seen_cb.borrow_mut().push(payload.to_vec());
            });

            Node::new()
                .child(Text(title).test_id("title"))
                .child(Text(move || format!("count={}", count.get())).test_id("count"))
                .child(
                    Node::new()
                        .test_id("inc")
                        .on_press(move |_| count.update(|v| *v += 1))
                        .child(Text("+1")),
                )
        })
    };

    let app = ReactiveWebApp::new(build_app(SurfaceId::ROOT, Rc::clone(&direct_seen_cap)), |_| {})
        .with_persistence("counter-canary", 2, move |sid| {
            build_app(sid, Rc::new(RefCell::new(Vec::new())))
        });

    let mut session = WebAppSession::with_app(
        SurfaceId::ROOT,
        Box::new(app),
        WebBackend::new(),
        default_vp(),
    );

    // 1. Frame 0 mount renders initial text and HostProps default.
    let timing = session.render_initial().expect("initial frame");
    assert!(timing.frame_id.0 == 1);
    let html = session.render_html();
    assert!(html.contains("default"), "initial HostProps default: {html}");
    assert!(html.contains("count=0"), "initial count: {html}");

    // 2. HostProps binary update triggers reactive update on next frame.
    let mut w = BinWriter::new();
    w.map(|m| {
        m.key("title").str("Canary Card");
    });
    let props_bytes = w.finish().expect("encode props");
    let changed = session
        .app_mut()
        .as_any_mut()
        .downcast_mut::<ReactiveWebApp>()
        .expect("ReactiveWebApp downcast")
        .set_props_binary(&props_bytes)
        .expect("decode props");
    assert!(changed);
    session.render_and_submit().expect("props frame");
    assert!(session.render_html().contains("Canary Card"));

    // 3. DOM press event increments Signal and re-renders.
    let btn = session.store().get_by_test_id("inc").unwrap();
    let mut evs = EventBatchBuf::with_capacity(1, 0);
    evs.push_press(SurfaceId::ROOT, btn, TimestampUs::ZERO, 4.0, 4.0);
    assert!(session.app_mut().dispatch_events(evs.as_validated()));
    session.render_and_submit().expect("press frame");
    assert!(session.render_html().contains("count=1"));

    // 4. Direct-FFI push event routes through DirectEventBus.
    let _ = session
        .dispatch_direct_event(direct_service, 7, 0, b"ping")
        .expect("direct event");
    assert_eq!(direct_seen.borrow().as_slice(), &[b"ping".to_vec()]);

    // 5. StateSlab snapshot & canonical restore preserve `count=1` on a fresh session.
    let (state_bytes, payload) = session
        .capture_canonical_snapshot(Vec::new())
        .expect("canonical snapshot");
    assert!(!state_bytes.is_empty());
    assert!(payload.html.contains("count=1"), "canonical HTML: {}", payload.html);

    let restored_app = ReactiveWebApp::new(build_app(SurfaceId::ROOT, Rc::new(RefCell::new(Vec::new()))), |_| {});
    let mut restored = WebAppSession::with_app(
        SurfaceId::ROOT,
        Box::new(restored_app),
        WebBackend::new(),
        default_vp(),
    );
    assert!(restored.try_restore_state(&state_bytes));
    restored.render_initial().expect("restored frame");
    assert!(restored.render_html().contains("count=1"));
}

#[test]
fn reactive_web_app_snapshot_excludes_volatile_and_rejects_empty_restore() {
    let persisted_slot = Rc::new(RefCell::new(None::<Signal<u32>>));
    let volatile_slot = Rc::new(RefCell::new(None::<Signal<u32>>));
    let p_cap = Rc::clone(&persisted_slot);
    let v_cap = Rc::clone(&volatile_slot);

    let make_session = |p_out: Option<Rc<RefCell<Option<Signal<u32>>>>>,
                        v_out: Option<Rc<RefCell<Option<Signal<u32>>>>>| {
        WebAppSession::new_reactive(
            SurfaceId::ROOT,
            ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
                let saved = Signal::new(10u32);
                let ephemeral = Signal::new(99u32).volatile();
                if let Some(slot) = p_out {
                    *slot.borrow_mut() = Some(saved);
                }
                if let Some(slot) = v_out {
                    *slot.borrow_mut() = Some(ephemeral);
                }
                Node::new()
                    .child(Text(move || format!("saved={} vol={}", saved.get(), ephemeral.get())))
            }),
            |_| {},
            WebBackend::new(),
            default_vp(),
        )
    };

    let mut s1 = make_session(Some(p_cap), Some(v_cap));
    s1.render_initial().expect("initial frame");
    assert!(s1.render_html().contains("saved=10 vol=99"));

    // Empty restore bytes must always return `false`.
    assert!(
        !s1.try_restore_state(&[]),
        "try_restore_state(&[]) must return false"
    );

    let saved = persisted_slot.borrow().expect("saved signal");
    let ephemeral = volatile_slot.borrow().expect("volatile signal");
    s1.app_mut()
        .as_any_mut()
        .downcast_mut::<ReactiveWebApp>()
        .unwrap()
        .surface_mut()
        .run_in_runtime(|| {
            saved.set(42);
            ephemeral.set(777);
        });
    s1.render_and_submit().expect("updated frame");
    assert!(s1.render_html().contains("saved=42 vol=777"));

    let snap = s1.snapshot_state().expect("persisted snapshot");
    assert!(!snap.is_empty());

    let mut s2 = make_session(None, None);
    assert!(s2.try_restore_state(&snap));
    s2.render_initial().expect("restored frame");
    let html = s2.render_html();
    assert!(
        html.contains("saved=42 vol=99"),
        "persisted slot must restore (42) while volatile slot stays default (99): {html}"
    );

    // A volatile-only app produces `None` from `snapshot_state()`.
    let mut volatile_only = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
            let v = Signal::new(123u32).volatile();
            Node::new().child(Text(move || format!("v={}", v.get())))
        }),
        |_| {},
        WebBackend::new(),
        default_vp(),
    );
    volatile_only.render_initial().expect("volatile-only frame");
    assert!(
        volatile_only.snapshot_state().is_none(),
        "volatile-only app must not persist empty/volatile state"
    );
}

#[test]
fn reactive_web_app_apply_initial_viewport_and_canonical_snapshot() {
    use nativeview_interop::traits::{use_trait, SizeClass};
    use nativeview_tables::tables::{Layout, LayoutEvent};
    use nativeview_view::{ChildTarget, Modifier, MountCx, TypedEventModifier, View};

    /// Attaches a `LayoutEvent::Layout` listener directly onto `target.parent()` (`ROOT_NODE_ID`).
    struct RootLayoutSpy {
        on_width: Rc<dyn Fn(f32)>,
    }

    impl View for RootLayoutSpy {
        fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
            let root = target.parent();
            let cb = self.on_width;
            TypedEventModifier::<Layout> {
                event: LayoutEvent::Layout,
                listener: Rc::new(move |ev| {
                    cb(ev.event().width());
                }),
            }
            .apply(cx, root);
        }
    }

    let build_app = |sid: SurfaceId| {
        ReactiveRuntimeApp::from_view(sid, || {
            let saved = Signal::new(7u32);
            let vp_width = LocalSignal::new(0u32);
            (
                RootLayoutSpy {
                    on_width: Rc::new(move |w| vp_width.set(w.round() as u32)),
                },
                Node::new().child(Text(move || {
                    format!("s={} w={} sc={:?}", saved.get(), vp_width.get(), use_trait::<SizeClass>())
                })),
            )
        })
    };

    let narrow = Viewport { width: 390.0, height: 844.0, scale_factor: 2.0 };
    let app = ReactiveWebApp::new(build_app(SurfaceId::ROOT), |_| {})
        .with_persistence("vp-canary", 1, build_app);
    let mut session = WebAppSession::with_app(
        SurfaceId::ROOT,
        Box::new(app),
        WebBackend::new(),
        narrow,
    );

    // Invalid (non-positive / NaN) viewport is ignored.
    session
        .app_mut()
        .apply_initial_viewport(SurfaceId::ROOT, Viewport { width: 0.0, height: 100.0, scale_factor: 1.0 });
    session
        .app_mut()
        .apply_initial_viewport(SurfaceId::ROOT, Viewport { width: f32::NAN, height: 100.0, scale_factor: 1.0 });

    // Valid pre-mount initial viewport from `with_app` (SSR & direct session path) is applied
    // automatically on Frame 0 without any manual `apply_initial_viewport` call!
    session.render_initial().expect("frame 0 with initial viewport");
    assert!(
        session.render_html().contains("s=7 w=390 sc=Compact"),
        "Frame 0 HTML must reflect automatic initial viewport and SizeClass: {}",
        session.render_html()
    );

    // Post-mount `replace_backend_with_viewport` dispatches immediately too.
    let wide = Viewport { width: 1280.0, height: 720.0, scale_factor: 1.0 };
    session.replace_backend_with_viewport(WebBackend::new(), wide);
    session.render_and_submit().expect("post-mount viewport frame");
    assert!(
        session.render_html().contains("s=7 w=1280 sc=Expanded"),
        "post-mount replace_backend_with_viewport must update layout & SizeClass: {}",
        session.render_html()
    );

    // Canonical Frame-0 snapshot must ALSO apply `wide` viewport automatically via `with_app`!
    let (_bytes, payload) = session
        .capture_canonical_snapshot(Vec::new())
        .expect("canonical snapshot");
    assert!(
        payload.html.contains("s=7 w=1280 sc=Expanded"),
        "canonical snapshot HTML must reflect automatic viewport & SizeClass: {}",
        payload.html
    );
}

#[test]
fn reactive_web_app_async_poll_work_and_max_pumps_yield_discipline() {
    #[derive(Clone, Default)]
    struct Gate {
        ready: Arc<AtomicBool>,
        waker: Arc<Mutex<Option<Waker>>>,
    }

    let gate = Gate::default();
    let gate_for_view = gate.clone();

    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
            let status = LocalSignal::new("loading".to_owned());
            let g = gate_for_view.clone();
            spawn(async move {
                core::future::poll_fn(|cx| {
                    if g.ready.load(Ordering::Acquire) {
                        Poll::Ready(())
                    } else {
                        *g.waker.lock().unwrap() = Some(cx.waker().clone());
                        if g.ready.load(Ordering::Acquire) {
                            Poll::Ready(())
                        } else {
                            Poll::Pending
                        }
                    }
                })
                .await;
                status.set("loaded".to_owned());
            });
            Node::new().child(Text(status))
        }),
        |_| {},
        WebBackend::new(),
        default_vp(),
    );

    session.render_initial().expect("frame 0");
    assert!(session.render_html().contains("loading"));

    let counter = Arc::new(CounterWaker(AtomicUsize::new(0)));
    let waker = Waker::from(Arc::clone(&counter));
    let before_out = session
        .pump_async_work_with(&waker, || {})
        .expect("initial pump");
    assert!(!before_out.hit_cap);

    // Resolve the future externally -> waker fires, next pump renders "loaded" cleanly.
    gate.ready.store(true, Ordering::Release);
    if let Some(w) = gate.waker.lock().unwrap().take() {
        w.wake();
    }
    assert!(counter.0.load(Ordering::SeqCst) >= 1);
    let after_out = session
        .pump_async_work_with(&waker, || {})
        .expect("resolved pump");
    assert!(!after_out.hit_cap);
    assert!(after_out.timing.is_some());
    assert!(session.render_html().contains("loaded"));

    // Verify MAX_PUMPS cap on a self-waking async loop yields (`hit_cap == true`).
    let mut looping = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
            let ticks = LocalSignal::new(0u32);
            spawn(async move {
                for i in 1..=20u32 {
                    let mut yielded = false;
                    core::future::poll_fn(|cx| {
                        if yielded {
                            Poll::Ready(())
                        } else {
                            yielded = true;
                            cx.waker().wake_by_ref();
                            Poll::Pending
                        }
                    })
                    .await;
                    ticks.set(i);
                }
            });
            Node::new().child(Text(move || format!("tick={}", ticks.get())))
        }),
        |_| {},
        WebBackend::new(),
        default_vp(),
    );
    looping.render_initial().expect("loop frame 0");
    let cap_out = looping
        .pump_async_work_with(&waker, || {})
        .expect("bounded pump");
    assert!(
        cap_out.hit_cap,
        "self-waking async burst must hit MAX_PUMPS cap to yield to browser paint"
    );
}

#[cfg(feature = "dev")]
#[test]
fn reactive_web_app_applies_hot_patch_through_web_app_session() {
    use nativeview_backend_web_runtime::HotReloadAction;
    use nativeview_engine::HotPatchMsg;
    use nativeview_view::AnchoredView;

    const ANCHOR: u64 = 0xDEAD_BEEF_1020_3040;
    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
            AnchoredView::new(ANCHOR, Node::new().child(Text("before-patch")))
        }),
        |_| {},
        WebBackend::new(),
        default_vp(),
    );
    session.render_initial().expect("initial frame");
    assert!(session.render_html().contains("before-patch"));

    let action = session
        .handle_hot_patch(HotPatchMsg::TemplatePatch {
            generation: 1,
            template_key: ANCHOR,
            node_path: Vec::new(),
            target_test_id: None,
            row_patch_words: Vec::new(),
            text_updates: vec![(0, "after-patch".into())],
            text_replacements: Vec::new(),
        })
        .expect("hot patch");
    assert!(matches!(
        action,
        HotReloadAction::TemplatePatched {
            generation: 1,
            template_key: ANCHOR,
            mutations,
        } if mutations > 0
    ));
    assert!(session.render_html().contains("after-patch"));
}

#[test]
fn root_viewport_layout_and_child_node_layout_do_not_fight_or_duplicate() {
    use nativeview_abi::{LayoutEventInput, TimestampUs};
    use nativeview_tables::tables::{Layout, LayoutEvent};
    use nativeview_view::{
        use_node_rect, use_node_ref, ChildTarget, Modifier, MountCx, TypedEventModifier, View,
    };

    struct RootLayoutCounter {
        count: Rc<std::cell::Cell<u32>>,
        last_w: Rc<std::cell::Cell<f32>>,
    }

    impl View for RootLayoutCounter {
        fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
            let root = target.parent();
            let count = self.count;
            let last_w = self.last_w;
            TypedEventModifier::<Layout> {
                event: LayoutEvent::Layout,
                listener: Rc::new(move |ev| {
                    count.set(count.get() + 1);
                    last_w.set(ev.event().width());
                }),
            }
            .apply(cx, root);
        }
    }

    let root_fires = Rc::new(std::cell::Cell::new(0u32));
    let root_last_w = Rc::new(std::cell::Cell::new(0.0f32));
    let child_fires = Rc::new(std::cell::Cell::new(0u32));
    let child_node_id = Rc::new(std::cell::Cell::new(None));

    let root_fires_v = Rc::clone(&root_fires);
    let root_last_w_v = Rc::clone(&root_last_w);
    let child_fires_v = Rc::clone(&child_fires);
    let child_id_v = Rc::clone(&child_node_id);

    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
            let nref = use_node_ref();
            let rect = use_node_rect(nref);
            let cid = Rc::clone(&child_id_v);
            let cf = Rc::clone(&child_fires_v);
            (
                RootLayoutCounter {
                    count: Rc::clone(&root_fires_v),
                    last_w: Rc::clone(&root_last_w_v),
                },
                Node::new()
                    .node_ref(nref)
                    .on_layout(move |ev| {
                        cid.set(Some(ev.target()));
                        cf.set(cf.get() + 1);
                    })
                    .child(Text(move || match rect.get() {
                        Some(r) => format!("child={:.0}x{:.0}", r.width, r.height),
                        None => "child=none".to_owned(),
                    })),
            )
        }),
        |_| {},
        WebBackend::new(),
        Viewport { width: 1024.0, height: 768.0, scale_factor: 1.0 },
    );

    session.render_initial().expect("frame 0");
    assert_eq!(root_fires.get(), 1, "ROOT_NODE_ID must receive initial viewport once");
    assert_eq!(root_last_w.get(), 1024.0);
    assert_eq!(child_fires.get(), 0, "viewport layout must not fire child on_layout");
    assert!(session.render_html().contains("child=none"));

    // Locate the non-root child node subscribed to LayoutEvent::Layout.
    let child = session
        .store()
        .live_nodes()
        .find(|&id| {
            id != nativeview_store::NodeId::ROOT
                && session
                    .store()
                    .try_row::<Layout>(id)
                    .is_some_and(|l| l.listeners().contains(LayoutEvent::Layout))
        })
        .expect("child layout subscriber");

    // Simulate a per-node ResizeObserver LayoutEvent::Layout queued on WebBackend.
    session.backend_mut().with_pending_events(|q| {
        q.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT,
            node: child,
            timestamp: TimestampUs(100),
            x: 16.0,
            y: 24.0,
            width: 320.0,
            height: 88.0,
        });
    });
    assert!(session.pump_events().expect("pump child layout").is_some());
    assert_eq!(child_fires.get(), 1);
    assert_eq!(child_node_id.get(), Some(child));
    assert_eq!(root_fires.get(), 1, "child layout event must not duplicate ROOT_NODE_ID");
    assert!(session.render_html().contains("child=320x88"));

    // Viewport resize delivers only to ROOT_NODE_ID without duplicating child events.
    session
        .resize_viewport(Viewport { width: 640.0, height: 480.0, scale_factor: 1.0 })
        .expect("resize viewport");
    assert_eq!(root_fires.get(), 2);
    assert_eq!(root_last_w.get(), 640.0);
    assert_eq!(child_fires.get(), 1);
}

#[test]
fn subpixel_scroll_and_prepare_commit_synchronously_in_one_pass() {
    use nativeview_abi::{ScrollEventInput, ScrollPrepareEventInput};

    let last_scroll = Rc::new(RefCell::new((0.0f32, 0.0f32)));
    let last_prepare = Rc::new(RefCell::new((0.0f32, 0.0f32, 0.0f32, 0.0f32)));
    let last_scroll_cb = Rc::clone(&last_scroll);
    let last_prepare_cb = Rc::clone(&last_prepare);

    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
            let scroll_y = LocalSignal::new(0.0f32);
            let prep_y = LocalSignal::new(-1.0f32);
            let ls = Rc::clone(&last_scroll_cb);
            let lp = Rc::clone(&last_prepare_cb);
            Node::new()
                .test_id("scroller")
                .on_scroll(move |ev| {
                    let e = ev.event();
                    *ls.borrow_mut() = (e.x(), e.y());
                    scroll_y.set(e.y());
                })
                .on_scroll_prepare(move |ev| {
                    let e = ev.event();
                    *lp.borrow_mut() = (e.x(), e.y(), e.width(), e.height());
                    prep_y.set(e.y());
                })
                .child(Text(move || {
                    format!("sy={:.2} py={:.2}", scroll_y.get(), prep_y.get())
                }))
        }),
        |_| {},
        WebBackend::new(),
        default_vp(),
    );

    session.render_initial().expect("frame 0");
    assert_eq!(session.frame_id().0, 1);
    assert!(session.render_html().contains("sy=0.00 py=-1.00"));

    let scroller = session.store().get_by_test_id("scroller").expect("scroller node");

    // 1. Subpixel DOM scroll event commits updated DOM synchronously in a single pump pass.
    session.backend_mut().with_pending_events(|q| {
        q.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node: scroller,
            timestamp: TimestampUs(100),
            x: 12.25,
            y: 245.5,
            content_width: 800.0,
            content_height: 4000.0,
        });
    });
    let timing = session
        .pump_events()
        .expect("synchronous scroll pump")
        .expect("scroll must commit a frame in 1 pass");
    assert_eq!(timing.frame_id.0, 2);
    assert_eq!(*last_scroll.borrow(), (12.25, 245.5));
    assert!(
        session.render_html().contains("sy=245.50 py=-1.00"),
        "single-pass DOM commit must reflect subpixel scroll offset: {}",
        session.render_html()
    );

    // 2. ScrollEvent::Prepare commits speculative pre-mount without altering scroll offset.
    session.backend_mut().with_pending_events(|q| {
        q.push_scroll_prepare(ScrollPrepareEventInput {
            surface: SurfaceId::ROOT,
            node: scroller,
            timestamp: TimestampUs(200),
            x: 0.0,
            y: 800.25,
            width: 800.0,
            height: 600.0,
        });
    });
    let prep_timing = session
        .pump_events()
        .expect("synchronous prepare pump")
        .expect("prepare must commit a frame in 1 pass");
    assert_eq!(prep_timing.frame_id.0, 3);
    assert_eq!(*last_prepare.borrow(), (0.0, 800.25, 800.0, 600.0));
    assert!(
        session.render_html().contains("sy=245.50 py=800.25"),
        "prepare must update prepared state without mutating scroll_y: {}",
        session.render_html()
    );
}

#[test]
fn reentrant_scroll_events_drain_inline_and_continue_past_drain_cap_without_stranding() {
    use nativeview_abi::{FrameId, ScrollEventInput};
    use nativeview_backend_web_runtime::{
        next_pump_after, PumpNext, ScheduleKind, WakeScheduler, WebSessionApp,
    };
    use nativeview_engine::{BackendApplyStats, BackendError};
    use nativeview_store::{NodeId, NodeStore};
    use std::any::Any;
    use std::collections::VecDeque;

    struct ReentrantCommitApp {
        inner: ReactiveWebApp,
        followups: Rc<RefCell<VecDeque<(NodeId, f32)>>>,
    }

    impl WebSessionApp for ReentrantCommitApp {
        fn register_web_systems(&self, backend: &mut WebBackend) {
            self.inner.register_web_systems(backend);
        }
        fn apply_initial_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
            self.inner.apply_initial_viewport(surface_id, viewport);
        }
        fn store(&self) -> &NodeStore {
            self.inner.store()
        }
        fn store_mut(&mut self) -> Option<&mut NodeStore> {
            self.inner.store_mut()
        }
        fn dispatch_events(&mut self, events: nativeview_abi::ValidatedEvents<'_>) -> bool {
            self.inner.dispatch_events(events)
        }
        fn poll_work(&mut self, waker: &Waker) -> bool {
            self.inner.poll_work(waker)
        }
        fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
            self.inner.take_key_outcome()
        }
        fn commit_to_timed(
            &mut self,
            frame_id: FrameId,
            backend: &mut WebBackend,
        ) -> Result<(u64, BackendApplyStats), BackendError> {
            let res = self.inner.commit_to_timed(frame_id, backend)?;
            if let Some((node, y)) = self.followups.borrow_mut().pop_front() {
                backend.with_pending_events(|q| {
                    q.push_scroll(ScrollEventInput {
                        surface: SurfaceId::ROOT,
                        node,
                        timestamp: TimestampUs(frame_id.0 * 10),
                        x: 0.0,
                        y,
                        content_width: 800.0,
                        content_height: 4000.0,
                    });
                });
            }
            Ok(res)
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    let seen_offsets = Rc::new(RefCell::new(Vec::<f32>::new()));
    let seen_cb = Rc::clone(&seen_offsets);
    let followups = Rc::new(RefCell::new(VecDeque::<(NodeId, f32)>::new()));
    let inner = ReactiveWebApp::new(
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
            let y_sig = LocalSignal::new(0.0f32);
            let seen = Rc::clone(&seen_cb);
            Node::new()
                .test_id("reentrant-scroller")
                .on_scroll(move |ev| {
                    let y = ev.event().y();
                    seen.borrow_mut().push(y);
                    y_sig.set(y);
                })
                .child(Text(move || format!("y={:.0}", y_sig.get())))
        }),
        |_| {},
    );
    let mut session = WebAppSession::with_app(
        SurfaceId::ROOT,
        Box::new(ReentrantCommitApp {
            inner,
            followups: Rc::clone(&followups),
        }),
        WebBackend::new(),
        default_vp(),
    );
    session.render_initial().expect("frame 0");
    let scroller = session
        .store()
        .get_by_test_id("reentrant-scroller")
        .expect("scroller");

    // 1. Within MAX_EVENT_DRAIN_PASSES (3): 1 initial + 2 re-entrant commits drain in one pump_events().
    followups.borrow_mut().extend([(scroller, 200.0), (scroller, 300.0)]);
    session.backend_mut().with_pending_events(|q| {
        q.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node: scroller,
            timestamp: TimestampUs(1),
            x: 0.0,
            y: 100.0,
            content_width: 800.0,
            content_height: 4000.0,
        });
    });
    assert!(session.has_pending_events());
    assert!(session.pump_events().expect("inline drain").is_some());
    assert!(!session.has_pending_events(), "3 passes must drain cleanly");
    assert_eq!(seen_offsets.borrow().as_slice(), &[100.0, 200.0, 300.0]);
    assert!(session.render_html().contains("y=300"));
    assert_eq!(next_pump_after(false, false, session.has_pending_events()), PumpNext::Done);

    // 2. Exceeding MAX_EVENT_DRAIN_PASSES (3): 1 initial + 4 re-entrant events leave pending work
    //    after pass 3; next_pump_after schedules Macrotask (never Done) and follow-up drains all.
    seen_offsets.borrow_mut().clear();
    followups
        .borrow_mut()
        .extend([(scroller, 20.0), (scroller, 30.0), (scroller, 40.0), (scroller, 50.0)]);
    session.backend_mut().with_pending_events(|q| {
        q.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node: scroller,
            timestamp: TimestampUs(2),
            x: 0.0,
            y: 10.0,
            content_width: 800.0,
            content_height: 4000.0,
        });
    });
    let mut sched = WakeScheduler::new();
    sched.on_direct_pump_enter().expect("direct pump");
    assert!(session.pump_events().expect("capped drain").is_some());
    let hit_event_cap = session.has_pending_events();
    assert!(hit_event_cap, "4th re-entrant event must remain queued after MAX_EVENT_DRAIN_PASSES");
    assert_eq!(seen_offsets.borrow().as_slice(), &[10.0, 20.0, 30.0]);
    let next = next_pump_after(false, hit_event_cap, session.has_pending_events());
    assert_eq!(next, PumpNext::Macrotask);
    let (kind, token) = sched
        .on_pump_exit(next)
        .expect("pending events past cap must schedule Macrotask continuation");
    assert_eq!(kind, ScheduleKind::Macrotask);

    assert!(sched.on_scheduled_tick_enter(token));
    assert!(session.pump_events().expect("continuation drain").is_some());
    assert!(!session.has_pending_events());
    assert_eq!(seen_offsets.borrow().as_slice(), &[10.0, 20.0, 30.0, 40.0, 50.0]);
    assert!(session.render_html().contains("y=50"));
    assert_eq!(
        sched.on_pump_exit(next_pump_after(false, false, session.has_pending_events())),
        None
    );

    // 3. Re-entrant event queued after pump_events (e.g. during async poll) schedules Microtask.
    assert_eq!(next_pump_after(false, false, true), PumpNext::Microtask);
    assert_eq!(next_pump_after(true, false, true), PumpNext::Macrotask);
}

#[test]
fn work_a_render_leaves_for_the_next_frame_gets_one_without_an_event() {
    let app = ReactiveWebApp::new(
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
            Node::new().child(
                nativeview_view::Deferred::new(|| Text("ready").test_id("ready"))
                    .fallback(|| Text("skeleton").test_id("skeleton")),
            )
        }),
        |_| {},
    );
    let mut session = WebAppSession::with_app(SurfaceId::ROOT, Box::new(app), WebBackend::new(), default_vp());
    session.render_initial().expect("initial render");
    let has = |session: &WebAppSession, id: &str| session.store().find_by_test_id(id).is_some();
    assert!(has(&session, "skeleton"));
    assert_eq!(session.sync_tick_demand(0), nativeview_engine::TickDemand::NextFrame);
    let (timing, demand) = session.tick_at(16).expect("tick");
    assert!(timing.is_some());
    assert!(has(&session, "ready") && !has(&session, "skeleton"));
    assert_eq!(demand, nativeview_engine::TickDemand::Idle);
}
