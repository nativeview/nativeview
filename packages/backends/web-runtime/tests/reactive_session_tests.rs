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
