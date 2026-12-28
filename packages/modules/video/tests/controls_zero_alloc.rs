//! `CountingAlloc` zero-allocation guards for `nativeview-video` familiar controls hot paths:
//! - Steady-state `VideoControlsController` ticks, snapshots, pointer moves, scrub updates,
//!   keyboard shortcuts, and `VideoCommandSink` collection
//! - Steady-state `MemoryResumeStore::save` updates for existing media keys
//! - `format_media_time_into` & `format_rate_label_into` into pre-sized buffers
//! - Mounted `VideoPlayerView` steady-state playback/pointer reconciles (`--features view`)

#[cfg(not(target_arch = "wasm32"))]
use nativeview_test_support::assert_counts_only_this_thread;
use nativeview_test_support::count_allocs;
use nativeview_video::{
    format_media_time_into, format_rate_label_into, MemoryResumeStore, ResumePositionStore,
    ScrubPreviewFrame, VideoCapabilities, VideoCommandSink, VideoControlsConfig,
    VideoControlsController, VideoKey, VideoKeyInput, VideoPlaybackSnapshot, VideoPlaybackState,
};

nativeview_test_support::install_counting_allocator!();

fn full_caps() -> VideoCapabilities {
    VideoCapabilities {
        supported: true,
        supports_hardware_decode: true,
        supports_external_texture: true,
        supports_rate_control: true,
        supports_pip: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    }
}

fn playing_snap(position_ms: u64, duration_ms: u64) -> VideoPlaybackSnapshot {
    VideoPlaybackSnapshot {
        position_ms,
        duration_ms,
        buffered_ms: 60_000,
        volume: 0.8,
        playback_rate: 1.0,
        video_width: 1920,
        video_height: 1080,
        state: VideoPlaybackState::Playing,
        muted: false,
        looping: false,
        allow_background_audio: false,
        reserved: 0,
    }
}

#[test]
fn counting_allocator_positive_control() {
    #[cfg(not(target_arch = "wasm32"))]
    assert_counts_only_this_thread();
    let (len, allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![1u8; 64]);
        v.len()
    });
    assert_eq!(len, 64);
    assert!(allocs > 0, "positive control must observe heap allocation");
}

#[test]
fn controls_steady_state_ticks_input_scrub_resume_and_formatting_allocate_zero_bytes() {
    let store = MemoryResumeStore::new();
    store.save("episode-42", 10_000);

    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    ctrl.set_resume_store(Some(Box::new(store)));
    let mut cmds = VideoCommandSink::new();
    let generation = ctrl.set_media_key("episode-42", 300_000, 100, &mut cmds);
    ctrl.ack_resume_seek();

    // Warm up pre-allocated announcement buffer before measuring steady-state hot paths.
    let snap = playing_snap(15_000, 300_000);
    ctrl.sync_snapshot_for_generation(generation, snap, 1_000, &mut cmds);
    ctrl.toggle_pip(&mut cmds);
    ctrl.on_pip_changed_for_gen(true, ctrl.state().pip_request_gen);
    ctrl.toggle_pip(&mut cmds);
    ctrl.on_pip_changed_for_gen(false, ctrl.state().pip_request_gen);
    cmds.clear();

    let mut time_buf = String::with_capacity(16);
    let mut rate_buf = String::with_capacity(16);

    let ((), allocs) = count_allocs(|| {
        for i in 0..64u64 {
            let now = 5_000 + i * 100;
            let mut s = snap;
            s.position_ms = 15_000 + i * 100;
            cmds.clear();
            ctrl.sync_snapshot_for_generation(generation, s, now, &mut cmds);
            let _ = ctrl.next_deadline_ms();
            ctrl.tick(now + 50, &mut cmds);
            ctrl.pointer_move(now + 60, false);
            let _ = ctrl.handle_key(VideoKeyInput::plain(VideoKey::ArrowRight), now + 70, &mut cmds);
            let _ = ctrl.handle_key(VideoKeyInput::plain(VideoKey::ArrowUp), now + 75, &mut cmds);
            ctrl.begin_scrub::<fn(u64, u64) -> Option<ScrubPreviewFrame>>(now + 80, 0.2, None, &mut cmds);
            ctrl.update_scrub::<fn(u64, u64) -> Option<ScrubPreviewFrame>>(now + 85, 0.4, None);
            let _ = ctrl.commit_scrub_at(now + 90, Some(0.5), &mut cmds);

            time_buf.clear();
            format_media_time_into(s.position_ms, &mut time_buf);
            rate_buf.clear();
            format_rate_label_into(1.5, &mut rate_buf);
        }
    });

    assert_eq!(
        allocs, 0,
        "steady-state video controls hot path must allocate 0 bytes, observed {allocs}"
    );
}

#[cfg(feature = "view")]
#[test]
fn mounted_video_player_view_steady_state_reconcile_allocates_zero_bytes() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_reactive::LocalSignal;
    use nativeview_view::{view, ReactiveSurface};
    use nativeview_video::{VideoPlayerView, VideoPlayerViewProps};

    let ctrl_slot: Rc<RefCell<Option<LocalSignal<VideoControlsController>>>> =
        Rc::new(RefCell::new(None));
    let ctrl_slot_mount = Rc::clone(&ctrl_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = LocalSignal::new(VideoControlsController::new(
            VideoControlsConfig::default(),
            full_caps(),
        ));
        *ctrl_slot_mount.borrow_mut() = Some(ctrl);
        let props = VideoPlayerViewProps {
            session_id: nativeview_video::VideoSessionId(7),
            poster_uri: "https://cdn.example.com/poster-1080p.webp".into(),
            initial_src: "https://cdn.example.com/movie-1080p.mp4".into(),
            aria_label: "Featured playback surface".into(),
            ..VideoPlayerViewProps::default()
        };
        let on_cmd: Arc<dyn Fn(nativeview_video::VideoControlCommand) + Send + Sync> =
            Arc::new(|_| {});
        view! { VideoPlayerView(props: props, controller: ctrl, on_command: on_cmd) }
    });

    // Mount frame 1 and warm up steady-state Playing snapshot + controls visibility.
    let _ = surface.reconcile(FrameId(1));
    let ctrl = ctrl_slot.borrow().expect("controller mounted");
    let mut cmds = VideoCommandSink::new();
    surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            c.sync_snapshot(playing_snap(15_100, 300_000), 1_000, &mut cmds);
            c.pointer_move(1_050, false);
        });
    });
    let _ = surface.reconcile(FrameId(2));

    // Steady-state sub-second playback progress & pointer movement must not clone source/poster
    // strings or heap-allocate during reactive flush/reconcile.
    let ((), allocs) = count_allocs(|| {
        for i in 0..32u64 {
            let now = 1_100 + i * 16;
            surface.run_in_runtime(|| {
                ctrl.with_mut(|c| {
                    cmds.clear();
                    c.sync_snapshot(playing_snap(15_100 + i * 16, 300_000), now, &mut cmds);
                    c.pointer_move(now + 4, false);
                });
            });
            let _ = surface.reconcile(FrameId(3 + i));
        }
    });

    assert_eq!(
        allocs, 0,
        "mounted VideoPlayerView steady-state reconcile must allocate 0 bytes, observed {allocs}"
    );
}

#[cfg(feature = "view")]
#[test]
fn mounted_video_player_view_pip_subscription_fences_session_gen_and_disposes() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_reactive::LocalSignal;
    use nativeview_video::{VideoEvent, VideoEventSubscriber, VideoPlayerView, VideoPlayerViewProps};
    use nativeview_view::{view, ReactiveSurface};

    let ctrl_slot: Rc<RefCell<Option<LocalSignal<VideoControlsController>>>> =
        Rc::new(RefCell::new(None));
    let ctrl_slot_mount = Rc::clone(&ctrl_slot);
    let disposed_count = Arc::new(AtomicUsize::new(0));
    let disposed_ref = Arc::clone(&disposed_count);

    thread_local! {
        static TL_CB: RefCell<Option<Box<dyn Fn(VideoEvent) + 'static>>> = RefCell::new(None);
    }
    let subscriber: VideoEventSubscriber = Arc::new(move |_sid, cb| {
        TL_CB.with(|slot| *slot.borrow_mut() = Some(cb));
        let d = Arc::clone(&disposed_ref);
        Box::new(move || {
            d.fetch_add(1, Ordering::SeqCst);
            TL_CB.with(|slot| *slot.borrow_mut() = None);
        })
    });

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = LocalSignal::new(VideoControlsController::new(
            VideoControlsConfig::default(),
            full_caps(),
        ));
        *ctrl_slot_mount.borrow_mut() = Some(ctrl);
        let props = VideoPlayerViewProps {
            session_id: nativeview_video::VideoSessionId(7),
            subscribe_events: Some(Arc::clone(&subscriber)),
            ..VideoPlayerViewProps::default()
        };
        let on_cmd: Arc<dyn Fn(nativeview_video::VideoControlCommand) + Send + Sync> =
            Arc::new(|_| {});
        view! { VideoPlayerView(props: props, controller: ctrl, on_command: on_cmd) }
    });

    let _ = surface.reconcile(FrameId(1));
    let ctrl = ctrl_slot.borrow().expect("controller mounted");
    let mut cmds = VideoCommandSink::new();
    let req_gen = surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert!(c.toggle_pip(&mut cmds));
            c.state().pip_request_gen
        })
    });
    assert_eq!(req_gen, 1);

    // Mismatched session_id is ignored; matching session_id + request_gen confirms PiP.
    surface.run_in_runtime(|| {
        TL_CB.with(|slot| {
            let cb = slot.borrow();
            let f = cb.as_ref().expect("subscribed");
            f(VideoEvent::PipChanged { session_id: 99, active: true, rejected: false, request_gen: req_gen });
        });
    });
    assert!(!surface.run_in_runtime(|| ctrl.with(|c| c.state().pip_active)));

    surface.run_in_runtime(|| {
        TL_CB.with(|slot| {
            let cb = slot.borrow();
            let f = cb.as_ref().expect("subscribed");
            f(VideoEvent::PipChanged { session_id: 7, active: true, rejected: false, request_gen: req_gen });
        });
    });
    assert!(surface.run_in_runtime(|| ctrl.with(|c| c.state().pip_active)));

    // Dropping the mounted surface disposes the scoped subscription automatically.
    drop(surface);
    assert_eq!(disposed_count.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[cfg(feature = "view")]
#[test]
fn video_player_view_pip_prop_precedence_and_unsubscribed_gating() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_reactive::LocalSignal;
    use nativeview_tables::tables::{DebugId, Interaction};
    use nativeview_video::{
        VideoEvent, VideoEventSubscriber, VideoPlayer, VideoPlayerView, VideoPlayerViewProps,
    };
    use nativeview_view::{view, ReactiveSurface};

    // 1. Unsubscribed default view disables PiP button so `pip_in_flight` cannot strand.
    let mut unsub = ReactiveSurface::new(SurfaceId::ROOT, || {
        let ctrl = LocalSignal::new(VideoControlsController::new(
            VideoControlsConfig::default(),
            full_caps(),
        ));
        let props = VideoPlayerViewProps {
            session_id: nativeview_video::VideoSessionId(7),
            pip: false,
            subscribe_events: None,
            ..VideoPlayerViewProps::default()
        };
        let on_cmd: Arc<dyn Fn(nativeview_video::VideoControlCommand) + Send + Sync> = Arc::new(|_| {});
        view! { VideoPlayerView(props: props, controller: ctrl, on_command: on_cmd) }
    });
    let _ = unsub.reconcile(FrameId(1));
    let pip_btn = unsub
        .store()
        .live_nodes()
        .find(|&n| unsub.store().try_row::<DebugId>(n).is_some_and(|d| d.test_id() == "nv-video-pip-btn"))
        .expect("pip button mounted");
    let inter = unsub.store().try_row::<Interaction>(pip_btn).expect("Interaction row");
    assert!(inter.disabled(), "PiP button must be disabled when no reconciliation subscriber is attached");

    // 2. Subscribed view starting with `props.pip = true`: user exit must NOT be swallowed by prop!
    let ctrl_slot: Rc<RefCell<Option<LocalSignal<VideoControlsController>>>> =
        Rc::new(RefCell::new(None));
    let ctrl_slot_mount = Rc::clone(&ctrl_slot);
    thread_local! {
        static TL_CB2: RefCell<Option<Box<dyn Fn(VideoEvent) + 'static>>> = RefCell::new(None);
    }
    let subscriber: VideoEventSubscriber = Arc::new(|_sid, cb| {
        TL_CB2.with(|slot| *slot.borrow_mut() = Some(cb));
        Box::new(|| TL_CB2.with(|slot| *slot.borrow_mut() = None))
    });
    let mut sub_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = LocalSignal::new(VideoControlsController::new(
            VideoControlsConfig::default(),
            full_caps(),
        ));
        *ctrl_slot_mount.borrow_mut() = Some(ctrl);
        let props = VideoPlayerViewProps {
            session_id: nativeview_video::VideoSessionId(9),
            pip: true,
            subscribe_events: Some(Arc::clone(&subscriber)),
            ..VideoPlayerViewProps::default()
        };
        let on_cmd: Arc<dyn Fn(nativeview_video::VideoControlCommand) + Send + Sync> = Arc::new(|_| {});
        view! { VideoPlayerView(props: props, controller: ctrl, on_command: on_cmd) }
    });
    let _ = sub_surface.reconcile(FrameId(1));
    let stage = *sub_surface.store().row_owners::<VideoPlayer>().first().expect("VideoPlayer stage");
    let row1 = sub_surface.store().try_row::<VideoPlayer>(stage).expect("VideoPlayer row");
    assert!(row1.pip(), "initial props.pip=true enters PiP");
    let g1 = row1.pip_request_gen();
    assert_eq!(g1, 1);

    // Host confirms entry, then user clicks exit: table MUST write pip=false & gen=2!
    sub_surface.run_in_runtime(|| {
        TL_CB2.with(|s| {
            let b = s.borrow();
            b.as_ref().expect("sub")(VideoEvent::PipChanged {
                session_id: 9, active: true, rejected: false, request_gen: g1,
            });
        });
    });
    let ctrl = ctrl_slot.borrow().expect("ctrl");
    let mut cmds = VideoCommandSink::new();
    let g2 = sub_surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert!(c.toggle_pip(&mut cmds));
            c.state().pip_request_gen
        })
    });
    assert_eq!(g2, 2);
    let _ = sub_surface.reconcile(FrameId(2));
    let row2 = sub_surface.store().try_row::<VideoPlayer>(stage).expect("VideoPlayer row");
    assert!(!row2.pip(), "user exit must take precedence over static props.pip=true");
    assert_eq!(row2.pip_request_gen(), g2);

    // Host confirms exit: pip_in_flight clears cleanly.
    sub_surface.run_in_runtime(|| {
        TL_CB2.with(|s| {
            let b = s.borrow();
            b.as_ref().expect("sub")(VideoEvent::PipChanged {
                session_id: 9, active: false, rejected: false, request_gen: g2,
            });
        });
    });
    assert!(!sub_surface.run_in_runtime(|| ctrl.with(|c| c.state().pip_in_flight)));
}

#[cfg(feature = "view")]
#[test]
fn video_player_view_external_pip_reconciles_after_in_flight_late_sub_and_token_fence() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_reactive::LocalSignal;
    use nativeview_video::{
        VideoEvent, VideoEventSubscriber, VideoPlayer, VideoPlayerView, VideoPlayerViewProps,
    };
    use nativeview_view::{view, ReactiveSurface};

    let props_sig_slot: Rc<RefCell<Option<LocalSignal<VideoPlayerViewProps>>>> =
        Rc::new(RefCell::new(None));
    let ctrl_slot: Rc<RefCell<Option<LocalSignal<VideoControlsController>>>> =
        Rc::new(RefCell::new(None));
    let props_mount = Rc::clone(&props_sig_slot);
    let ctrl_mount = Rc::clone(&ctrl_slot);
    thread_local! {
        static TL_CB3: RefCell<Vec<Box<dyn Fn(VideoEvent) + 'static>>> = RefCell::new(Vec::new());
    }
    let subscriber: VideoEventSubscriber = Arc::new(|_sid, cb| {
        TL_CB3.with(|v| v.borrow_mut().push(cb));
        Box::new(|| {})
    });
    let sub_for_late = Arc::clone(&subscriber);

    // Mount with `pip = true` BEFORE subscriber attaches (late subscriber case).
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = LocalSignal::new(VideoControlsController::new(
            VideoControlsConfig::default(),
            full_caps(),
        ));
        let p = LocalSignal::new(VideoPlayerViewProps {
            session_id: nativeview_video::VideoSessionId(11),
            pip: true,
            subscribe_events: None,
            ..VideoPlayerViewProps::default()
        });
        *ctrl_mount.borrow_mut() = Some(ctrl);
        *props_mount.borrow_mut() = Some(p);
        let on_cmd: Arc<dyn Fn(nativeview_video::VideoControlCommand) + Send + Sync> = Arc::new(|_| {});
        view! { VideoPlayerView(props: move || p.get(), controller: ctrl, on_command: on_cmd) }
    });
    let _ = surface.reconcile(FrameId(1));
    let ctrl = ctrl_slot.borrow().expect("ctrl");
    let props_sig = props_sig_slot.borrow().expect("props");
    assert!(!surface.run_in_runtime(|| ctrl.with(|c| c.state().pip_in_flight)));

    // Attach subscriber later: unapplied `pip = true` must now initiate PiP entry (gen 1).
    surface.run_in_runtime(|| {
        props_sig.with_mut(|p| p.subscribe_events = Some(Arc::clone(&sub_for_late)));
    });
    let _ = surface.reconcile(FrameId(2));
    let stage = *surface.store().row_owners::<VideoPlayer>().first().expect("stage");
    let r2 = surface.store().try_row::<VideoPlayer>(stage).expect("row");
    assert!(r2.pip() && r2.pip_request_gen() == 1);

    // Flip external `props.pip` `true -> false` WHILE entry gen 1 is still in-flight!
    // Unrelated `pip` prop change must NOT re-subscribe or cancel gen 1.
    surface.run_in_runtime(|| props_sig.with_mut(|p| p.pip = false));
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(TL_CB3.with(|v| v.borrow().len()), 1, "pip change must not dispose/resubscribe");
    assert!(surface.run_in_runtime(|| ctrl.with(|c| c.state().pip_in_flight)));

    // Confirm entry gen 1: queued external `false` desire must immediately trigger exit (gen 2)!
    surface.run_in_runtime(|| {
        TL_CB3.with(|v| v.borrow()[0](VideoEvent::PipChanged {
            session_id: 11, active: true, rejected: false, request_gen: 1,
        }));
    });
    let _ = surface.reconcile(FrameId(4));
    let r4 = surface.store().try_row::<VideoPlayer>(stage).expect("row");
    assert!(!r4.pip() && r4.pip_request_gen() == 2, "queued external false must fire exit gen 2");

    // Switching session resets session-specific `pip_active`/`pip_in_flight` (incoming session
    // must NOT inherit outgoing `pip_active = true`) and fences delayed callbacks from old sub[0].
    surface.run_in_runtime(|| props_sig.with_mut(|p| p.session_id = nativeview_video::VideoSessionId(12)));
    let _ = surface.reconcile(FrameId(5));
    assert!(!surface.run_in_runtime(|| ctrl.with(|c| c.state().pip_in_flight)));
    assert!(!surface.run_in_runtime(|| ctrl.with(|c| c.state().pip_active)), "new session must not inherit old pip_active");
    surface.run_in_runtime(|| {
        TL_CB3.with(|v| v.borrow()[0](VideoEvent::PipChanged {
            session_id: 11, active: true, rejected: false, request_gen: 0,
        }));
    });
    assert!(!surface.run_in_runtime(|| ctrl.with(|c| c.state().pip_active)), "stale sub[0] callback must be ignored");
}
