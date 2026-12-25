//! Behavioral & C ABI tests for `SurfaceRuntime::tick_ex`, `FrameWaker` / `SlotWaker` wake
//! binding, priority ordering, `remove_tick_hook`, scroll-physics ticking, and `NvRuntimeApi::tick_ex`.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    NvRuntimeConfig, NvRuntimeStatus, NvTickOutcome, SurfaceId, NV_RUNTIME_ABI_VERSION,
    NV_TICK_DEMAND_AFTER_MS, NV_TICK_DEMAND_IDLE, NV_TICK_DEMAND_NEXT_FRAME,
};
use nativeview_engine::Viewport;
use nativeview_layout::{
    InstantScrollPhysics, ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult,
    ScrollInputKind, ScrollOffsets, ScrollPhysicsEngine,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{Layout, Scroll};
use nv_runtime::{
    nv_runtime_get_interface, FrameTickHook, RuntimeBuilder, TickDemand, TickOutcome, TickPriority,
};

struct DemandHook {
    demand: Arc<Mutex<TickDemand>>,
    ticks: Arc<AtomicU32>,
    tag: &'static str,
    log: Option<Arc<Mutex<Vec<&'static str>>>>,
}

impl FrameTickHook for DemandHook {
    fn demand(&self) -> TickDemand {
        *self.demand.lock().expect("demand lock")
    }

    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        if let Some(ref log) = self.log {
            log.lock().expect("log lock").push(self.tag);
        }
        self.demand()
    }
}

#[test]
fn tick_ex_does_not_spin_wake_bridge_and_legacy_tick_wakes_only_next_frame() {
    let wake_count = Arc::new(AtomicU32::new(0));
    let wc = Arc::clone(&wake_count);

    let demand = Arc::new(Mutex::new(TickDemand::AfterMs(500)));
    let ticks = Arc::new(AtomicU32::new(0));
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .tick_hook_with_priority(
            TickPriority::TIMER,
            Box::new(DemandHook {
                demand: Arc::clone(&demand),
                ticks: Arc::clone(&ticks),
                tag: "timer",
                log: None,
            }),
        )
        .build();
    rt.set_wake_callback(Arc::new(move || {
        wc.fetch_add(1, Ordering::Relaxed);
    }));

    // Initial tick_ex at t=100: timer deadline is 500 -> returns AfterMs(400), NO wake callback!
    let o1 = rt.tick_ex(0.016, 100).expect("tick_ex 1");
    assert_eq!(o1.demand, TickDemand::AfterMs(400));
    assert!(!rt.wake_bridge().is_pending());
    assert_eq!(wake_count.load(Ordering::Relaxed), 0);
    assert_eq!(ticks.load(Ordering::Relaxed), 0);

    // At t=500: timer fires and reschedules AfterMs(500); still NO synchronous wake callback!
    let o2 = rt.tick_ex(0.016, 500).expect("tick_ex 2");
    assert_eq!(o2.demand, TickDemand::AfterMs(500));
    assert!(!rt.wake_bridge().is_pending());
    assert_eq!(wake_count.load(Ordering::Relaxed), 0);
    assert_eq!(ticks.load(Ordering::Relaxed), 1);

    // Switch demand to NextFrame and wake via frame_waker: tick_ex returns NextFrame without re-triggering wake!
    *demand.lock().unwrap() = TickDemand::NextFrame;
    rt.frame_waker().wake_all();
    assert_eq!(wake_count.load(Ordering::Relaxed), 1);
    let o3 = rt.tick_ex(0.016, 516).expect("tick_ex 3");
    assert_eq!(o3.demand, TickDemand::NextFrame);
    assert!(!rt.wake_bridge().is_pending());
    assert_eq!(wake_count.load(Ordering::Relaxed), 1, "tick_ex must NOT spin-wake");

    // Legacy tick() MUST trigger wake for NextFrame...
    let _ = rt.tick(0.016).expect("legacy tick NextFrame");
    assert!(rt.wake_bridge().is_pending());
    assert_eq!(wake_count.load(Ordering::Relaxed), 2);

    // ...and MUST NOT trigger wake for AfterMs or Idle!
    *demand.lock().unwrap() = TickDemand::AfterMs(500);
    let _ = rt.tick(0.016).expect("legacy tick AfterMs");
    assert!(!rt.wake_bridge().is_pending());
    assert_eq!(wake_count.load(Ordering::Relaxed), 2);
}

#[test]
fn add_remove_tick_hook_slot_waker_survives_priority_and_drop() {
    let wake_count = Arc::new(AtomicU32::new(0));
    let wc = Arc::clone(&wake_count);
    let log = Arc::new(Mutex::new(Vec::new()));

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        })
        .build();
    rt.set_wake_callback(Arc::new(move || {
        wc.fetch_add(1, Ordering::Relaxed);
    }));

    let d_motion = Arc::new(Mutex::new(TickDemand::Idle));
    let t_motion = Arc::new(AtomicU32::new(0));
    let (id_motion, waker_motion) = rt
        .add_tick_hook_with_priority(
            TickPriority::MOTION,
            Box::new(DemandHook {
                demand: Arc::clone(&d_motion),
                ticks: Arc::clone(&t_motion),
                tag: "motion",
                log: Some(Arc::clone(&log)),
            }),
        )
        .expect("add motion");
    assert_eq!(wake_count.load(Ordering::Relaxed), 0, "Idle hook does not wake on add");

    let d_input = Arc::new(Mutex::new(TickDemand::NextFrame));
    let t_input = Arc::new(AtomicU32::new(0));
    let (id_input, _waker_input) = rt
        .add_tick_hook_with_priority(
            TickPriority::INPUT,
            Box::new(DemandHook {
                demand: Arc::clone(&d_input),
                ticks: Arc::clone(&t_input),
                tag: "input",
                log: Some(Arc::clone(&log)),
            }),
        )
        .expect("add input");
    assert_eq!(wake_count.load(Ordering::Relaxed), 1, "NextFrame hook wakes on add");

    // Adding an AfterMs hook on an idle wake bridge must also trigger wake so hosts arm timers.
    assert!(rt.wake_bridge().take_pending());
    let (id_after, _waker_after) = rt
        .add_tick_hook_with_priority(
            TickPriority::TIMER,
            Box::new(DemandHook {
                demand: Arc::new(Mutex::new(TickDemand::AfterMs(500))),
                ticks: Arc::new(AtomicU32::new(0)),
                tag: "after",
                log: None,
            }),
        )
        .expect("add after");
    assert_eq!(wake_count.load(Ordering::Relaxed), 2, "AfterMs hook wakes idle host on add");
    assert!(rt.remove_tick_hook(id_after).expect("remove after"));

    // Drain the coalesced pending flag, then wake motion off-tick via its SlotWaker;
    // input must still execute BEFORE motion.
    assert!(rt.wake_bridge().take_pending());
    waker_motion.wake();
    assert_eq!(wake_count.load(Ordering::Relaxed), 3);
    let out = rt.tick_ex(0.016, 100).expect("tick_ex");
    assert_eq!(out.demand, TickDemand::NextFrame);
    assert_eq!(*log.lock().unwrap(), vec!["input", "motion"]);

    // Remove input; motion settles to Idle.
    assert!(rt.remove_tick_hook(id_input).expect("remove input"));
    assert!(!rt.remove_tick_hook(id_input).expect("double remove"));
    let out2 = rt.tick_ex(0.016, 116).expect("tick_ex 2");
    assert_eq!(out2.demand, TickDemand::Idle);

    // Waking motion still works with its original SlotWaker.
    log.lock().unwrap().clear();
    waker_motion.wake();
    let out3 = rt.tick_ex(0.016, 132).expect("tick_ex 3");
    assert_eq!(out3.demand, TickDemand::Idle);
    assert_eq!(*log.lock().unwrap(), vec!["motion"]);
    assert!(rt.remove_tick_hook(id_motion).expect("remove motion"));

    // Surviving SlotWaker / FrameWaker after SurfaceRuntime::drop is a safe no-op!
    let fw = rt.frame_waker();
    drop(rt);
    let before = wake_count.load(Ordering::Relaxed);
    waker_motion.wake();
    fw.wake_all();
    assert_eq!(wake_count.load(Ordering::Relaxed), before, "dropped runtime must not fire host wake");
}

struct TwoStepScrollPhysics {
    target: NodeId,
    steps_left: u32,
    active: Arc<AtomicBool>,
}

impl ScrollPhysicsEngine for TwoStepScrollPhysics {
    fn on_scroll_delta(
        &mut self,
        ctx: &ScrollContainerCtx,
        dx: f32,
        dy: f32,
        kind: ScrollInputKind,
        out: &mut ScrollDeltaResult,
    ) {
        InstantScrollPhysics.on_scroll_delta(ctx, dx, dy, kind, out);
    }

    fn step(
        &mut self,
        _store: &NodeStore,
        _bounds: &dyn ScrollBoundsLookup,
        offsets: &mut ScrollOffsets,
        _dt_s: f32,
        out_visual_changed: &mut Vec<NodeId>,
        _out_clamped_changed: &mut Vec<NodeId>,
    ) -> bool {
        if self.steps_left == 0 {
            self.active.store(false, Ordering::Release);
            return false;
        }
        self.steps_left -= 1;
        let (x, y) = offsets.get(self.target);
        offsets.set_raw(self.target, x, y + 10.0);
        out_visual_changed.push(self.target);
        let still = self.steps_left > 0;
        self.active.store(still, Ordering::Release);
        still
    }

    fn has_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

#[test]
fn tick_ex_steps_active_scroll_physics_and_publishes_offsets() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<Scroll>(sc);
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(200.0))
            .height(Length::points(500.0));
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };
    let mut enc = WireEncoder::default();
    let mut bytes = Vec::new();
    enc.encode(&store, &changes, &mut bytes);

    let active = Arc::new(AtomicBool::new(true));
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport {
            width: 200.0,
            height: 100.0,
            scale_factor: 1.0,
        })
        .scroll_physics(Box::new(TwoStepScrollPhysics {
            target: scroller,
            steps_left: 2,
            active: Arc::clone(&active),
        }))
        .build();
    rt.submit_nv02(&bytes).expect("submit");

    // Step 1: moves offset to 10.0, publishes, demands NextFrame.
    let o1 = rt.tick_ex(0.016, 100).expect("step 1");
    assert_eq!(o1, TickOutcome { changed: true, demand: TickDemand::NextFrame });
    {
        let g = rt.acquire_scene().expect("scene 1");
        // SAFETY: `g` holds the scene reader lock; `scroll_offsets` is valid for `scroll_count`.
        let offsets = unsafe {
            std::slice::from_raw_parts(g.view().scroll_offsets, g.view().scroll_count as usize)
        };
        assert_eq!(offsets.len(), 1);
        assert_eq!(offsets[0].y, 10.0);
    }

    // Step 2: moves offset to 20.0, settles, demands Idle.
    let o2 = rt.tick_ex(0.016, 116).expect("step 2");
    assert_eq!(o2, TickOutcome { changed: true, demand: TickDemand::Idle });
    {
        let g = rt.acquire_scene().expect("scene 2");
        // SAFETY: `g` holds the scene reader lock; `scroll_offsets` is valid for `scroll_count`.
        let offsets = unsafe {
            std::slice::from_raw_parts(g.view().scroll_offsets, g.view().scroll_count as usize)
        };
        assert_eq!(offsets.len(), 1);
        assert_eq!(offsets[0].y, 20.0);
    }

    // Step 3: settled -> changed=false, demand=Idle.
    let o3 = rt.tick_ex(0.016, 132).expect("step 3");
    assert_eq!(o3, TickOutcome { changed: false, demand: TickDemand::Idle });
}

#[test]
fn c_abi_tick_ex_reports_outcome_accepts_null_and_enforces_owner_thread() {
    // SAFETY: `nv_runtime_get_interface` returns a valid static vtable for the current ABI version.
    let api = unsafe { &*nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION) };
    let cfg = NvRuntimeConfig {
        surface_id: 1,
        width: 320.0,
        height: 240.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: `cfg` points to a valid `NvRuntimeConfig`; returned handle is destroyed below.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());

    // Initial tick publishes frame 1 and settles to Idle.
    let mut out = NvTickOutcome {
        changed: 99,
        demand: 99,
        next_tick_ms: 99,
        flags: 99,
    };
    // SAFETY: Owner thread, live handle, valid `out` pointer.
    let st = unsafe { (api.tick_ex)(h, f32::NAN, 1000, &mut out) };
    assert_eq!(st, NvRuntimeStatus::Ok.as_i32());
    assert_eq!(out.changed, 1);
    assert_eq!(out.demand, NV_TICK_DEMAND_IDLE);
    assert_eq!(out.next_tick_ms, 0);
    assert_eq!(out.flags, 0);

    // Nullable out_outcome is allowed.
    // SAFETY: Owner thread, live handle, nullable out pointer per ABI.
    let st_null = unsafe { (api.tick_ex)(h, -1.0, 1016, std::ptr::null_mut()) };
    assert_eq!(st_null, NvRuntimeStatus::Ok.as_i32());

    // Subsequent clean tick reports changed=0, demand=IDLE.
    // SAFETY: Owner thread, live handle, valid `out` pointer.
    let st2 = unsafe { (api.tick_ex)(h, 0.016, 1032, &mut out) };
    assert_eq!(st2, NvRuntimeStatus::Ok.as_i32());
    assert_eq!(out.changed, 0);
    assert_eq!(out.demand, NV_TICK_DEMAND_IDLE);

    // Cross-thread call must fail with InvalidArg.
    let h_raw = h as usize;
    let cross_st = std::thread::spawn(move || {
        // SAFETY: Static runtime vtable; testing owner-thread rejection on live handle.
        let api = unsafe { &*nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION) };
        let mut o = NvTickOutcome::default();
        // SAFETY: `h_raw` stays live until join returns; C ABI checks thread affinity safely.
        unsafe { (api.tick_ex)(h_raw as *mut std::ffi::c_void, 0.016, 2000, &mut o) }
    })
    .join()
    .expect("thread join");
    assert_eq!(cross_st, NvRuntimeStatus::InvalidArg.as_i32());

    // Null handle fails with InvalidArg.
    // SAFETY: Null handle rejection is defined by the C ABI contract.
    let null_st = unsafe { (api.tick_ex)(std::ptr::null_mut(), 0.016, 2000, &mut out) };
    assert_eq!(null_st, NvRuntimeStatus::InvalidArg.as_i32());

    // Exercise TickDemand::AfterMs and NextFrame over C ABI via Boxed SurfaceRuntime handle.
    let rt = RuntimeBuilder::new()
        .tick_hook(Box::new(DemandHook {
            demand: Arc::new(Mutex::new(TickDemand::AfterMs(250))),
            ticks: Arc::new(AtomicU32::new(0)),
            tag: "cabi",
            log: None,
        }))
        .build();
    let rt_ptr = Box::into_raw(Box::new(rt)).cast::<std::ffi::c_void>();
    // SAFETY: `rt_ptr` is a valid boxed `SurfaceRuntime` owned by this thread and destroyed below.
    let st_after = unsafe { (api.tick_ex)(rt_ptr, 0.016, 100, &mut out) };
    assert_eq!(st_after, NvRuntimeStatus::Ok.as_i32());
    assert_eq!(out.demand, NV_TICK_DEMAND_AFTER_MS);
    assert_eq!(out.next_tick_ms, 150);

    let rt_nf = RuntimeBuilder::new()
        .tick_hook(Box::new(DemandHook {
            demand: Arc::new(Mutex::new(TickDemand::NextFrame)),
            ticks: Arc::new(AtomicU32::new(0)),
            tag: "nf",
            log: None,
        }))
        .build();
    let rt_nf_ptr = Box::into_raw(Box::new(rt_nf)).cast::<std::ffi::c_void>();
    // SAFETY: `rt_nf_ptr` is a valid boxed `SurfaceRuntime` owned by this thread and destroyed below.
    let st_nf = unsafe { (api.tick_ex)(rt_nf_ptr, 0.016, 100, &mut out) };
    assert_eq!(st_nf, NvRuntimeStatus::Ok.as_i32());
    assert_eq!(out.demand, NV_TICK_DEMAND_NEXT_FRAME);
    assert_eq!(out.next_tick_ms, 0);

    // SAFETY: All three handles were allocated on this owner thread and are destroyed exactly once.
    unsafe {
        (api.destroy)(rt_nf_ptr);
        (api.destroy)(rt_ptr);
        (api.destroy)(h);
    }
}

#[test]
fn reduced_motion_survives_layout_engine_swap_and_scroll_physics_replacement() {
    use nativeview_layout::{LaidOutScene, StoreLayoutEngine, TaffyStoreLayout};
    use nativeview_tables::media::MediaEnv;
    use std::sync::atomic::AtomicBool;

    // 1. LaidOutScene::swap_layout_engine and replace_layout_engine preserve MediaEnv::reduced_motion.
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    let env = MediaEnv { reduced_motion: true, ..MediaEnv::default() };
    assert!(scene.set_media_env(env));
    assert!(scene.media_env().reduced_motion);

    let mut swapped = scene.swap_layout_engine(TaffyStoreLayout::new());
    assert!(
        swapped.media_env().reduced_motion,
        "swap_layout_engine must preserve MediaEnv.reduced_motion"
    );
    swapped.replace_layout_engine(TaffyStoreLayout::new());
    assert!(
        swapped.media_env().reduced_motion,
        "replace_layout_engine must preserve MediaEnv.reduced_motion"
    );

    // 2. SurfaceRuntime::set_scroll_physics propagates active reduced_motion to the new engine.
    struct ReducedPhysicsSpy {
        saw_reduced: Arc<AtomicBool>,
    }
    impl ScrollPhysicsEngine for ReducedPhysicsSpy {
        fn set_reduced_motion(
            &mut self,
            reduced: bool,
            _offsets: &mut ScrollOffsets,
            _out_visual_changed: &mut Vec<NodeId>,
            _out_clamped_changed: &mut Vec<NodeId>,
        ) -> bool {
            self.saw_reduced.store(reduced, Ordering::SeqCst);
            false
        }
        fn on_scroll_delta(
            &mut self,
            ctx: &ScrollContainerCtx,
            dx: f32,
            dy: f32,
            kind: ScrollInputKind,
            out: &mut ScrollDeltaResult,
        ) {
            InstantScrollPhysics.on_scroll_delta(ctx, dx, dy, kind, out);
        }
        fn step(
            &mut self,
            _store: &NodeStore,
            _bounds: &dyn ScrollBoundsLookup,
            _offsets: &mut ScrollOffsets,
            _dt_s: f32,
            _out_visual_changed: &mut Vec<NodeId>,
            _out_clamped_changed: &mut Vec<NodeId>,
        ) -> bool {
            false
        }
        fn has_active(&self) -> bool {
            false
        }
    }

    let mut rt = RuntimeBuilder::new().build();
    rt.set_reduced_motion(true).expect("set_reduced_motion");
    let saw_reduced = Arc::new(AtomicBool::new(false));
    rt.set_scroll_physics(Box::new(ReducedPhysicsSpy {
        saw_reduced: Arc::clone(&saw_reduced),
    }))
    .expect("set_scroll_physics");
    assert!(
        saw_reduced.load(Ordering::SeqCst),
        "set_scroll_physics must propagate active reduced_motion to the newly installed engine"
    );
    let _ = <TaffyStoreLayout as StoreLayoutEngine>::media_env;
}

/// `@media (pointer: coarse)` matches on touch platforms without a host having to say so.
#[test]
fn the_media_environment_starts_with_the_platform_s_pointer() {
    use nativeview_interop::traits::{scoped_runtime_platform_os, PlatformOs};
    for (os, coarse) in [(PlatformOs::Ios, true), (PlatformOs::Android, true), (PlatformOs::MacOs, false)] {
        let _os = scoped_runtime_platform_os(os);
        let mut rt = RuntimeBuilder::new().build();
        assert_eq!(rt.media_env().expect("env").coarse_pointer, coarse, "{os:?}");
        let vp = nativeview_engine::Viewport { width: 390.0, height: 844.0, scale_factor: 3.0 };
        let _ = rt.set_viewport(vp).expect("viewport");
        assert_eq!(rt.media_env().expect("env").coarse_pointer, coarse, "{os:?} after a resize");
    }
}

#[test]
fn surface_runtime_seeds_late_tick_hooks_with_active_reduced_motion_and_caps() {
    struct LateEnvProbe {
        rm: Arc<AtomicBool>,
        caps: Arc<AtomicU32>,
    }
    impl FrameTickHook for LateEnvProbe {
        fn demand(&self) -> TickDemand { TickDemand::Idle }
        fn tick(&mut self, _tx: &mut nativeview_store::Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
            TickDemand::Idle
        }
        fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
            self.rm.store(reduced, Ordering::SeqCst);
            TickDemand::NextFrame
        }
        fn set_compositor_anim_caps(&mut self, caps: u32) -> TickDemand {
            self.caps.store(caps, Ordering::SeqCst);
            TickDemand::Idle
        }
    }

    let mut rt = RuntimeBuilder::new().build();
    rt.set_reduced_motion(true).expect("set_reduced_motion");
    rt.set_compositor_anim_caps(nativeview_abi::NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY)
        .expect("set_compositor_anim_caps");
    let rm = Arc::new(AtomicBool::new(false));
    let caps = Arc::new(AtomicU32::new(0));
    let _ = rt
        .add_tick_hook(Box::new(LateEnvProbe { rm: Arc::clone(&rm), caps: Arc::clone(&caps) }))
        .expect("add late hook");
    assert!(rm.load(Ordering::SeqCst), "late hook must inherit active reduced_motion");
    assert_eq!(caps.load(Ordering::SeqCst), nativeview_abi::NV_COMP_ANIM_CAP_KEYFRAMES_OPACITY);
}
