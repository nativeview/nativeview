//! Comprehensive tests for declarative press haptics (`nv.haptic`, `NodeHapticExt`,
//! `HapticPressInterceptor`, `ViewHapticInterceptor`), including gesture arena integration,
//! `CountingAlloc == 0` steady-state guards, and 10,000-node scaling.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, NvDirectHostEnv, NvModStatus,
    SurfaceId, SurfaceToken, TimestampUs, ValidatedEvents, NV_DIRECT_ABI_VERSION,
    NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{AppFrame, RuntimeApp, Viewport};
use nativeview_haptics::{
    box_haptics_host_ops, install_haptics_runtime, node_haptic_for, pack_haptic_trigger,
    unpack_haptic_trigger, use_haptics, Haptic, HapticStyle, HapticTrigger, HapticValue,
    HapticsBackend, HapticsService, ImpactStyle, InteractionHaptic, MemoryHaptics, NodeHapticExt,
    NotificationHaptic, PressHaptic, RecordedHaptic, NV_MOD_HAPTICS_SCHEMA_HASH,
    NV_MOD_HAPTICS_SERVICE_ID,
};
use nativeview_reactive::{provide_context, Signal};
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable};
use nativeview_tables::tables::{Interaction, Layout};
use nativeview_test_support::count_allocs;
use nativeview_view::{view, Node, ReactiveSurface};
use nv_runtime::RuntimeBuilder;

nativeview_test_support::install_counting_allocator!();

struct UnsupportedHaptics;
impl HapticsBackend for UnsupportedHaptics {
    fn impact(&self, _: ImpactStyle) -> Result<(), NvModStatus> { Err(NvModStatus::Unsupported) }
    fn notification(&self, _: NotificationHaptic) -> Result<(), NvModStatus> { Err(NvModStatus::Unsupported) }
    fn selection(&self) -> Result<(), NvModStatus> { Err(NvModStatus::Unsupported) }
    fn interaction(&self, _: InteractionHaptic) -> Result<(), NvModStatus> { Err(NvModStatus::Unsupported) }
    fn prepare(&self, _: HapticStyle) -> Result<(), NvModStatus> { Err(NvModStatus::Unsupported) }
}

#[derive(Default)]
struct CountingNoAllocHaptics {
    plays: AtomicUsize,
    prepares: AtomicUsize,
}
impl HapticsBackend for CountingNoAllocHaptics {
    fn impact(&self, _: ImpactStyle) -> Result<(), NvModStatus> {
        self.plays.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn notification(&self, _: NotificationHaptic) -> Result<(), NvModStatus> {
        self.plays.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn selection(&self) -> Result<(), NvModStatus> {
        self.plays.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn interaction(&self, _: InteractionHaptic) -> Result<(), NvModStatus> {
        self.plays.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn prepare(&self, _: HapticStyle) -> Result<(), NvModStatus> {
        self.prepares.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

type BuildFn = Box<dyn FnMut(&mut NodeStore, &mut ChangeSet)>;

struct TestApp {
    store: NodeStore,
    changes: ChangeSet,
    built: bool,
    on_build: BuildFn,
    press_count: Arc<AtomicUsize>,
    panic_on_press: bool,
}

impl TestApp {
    fn new(on_build: impl FnMut(&mut NodeStore, &mut ChangeSet) + 'static) -> (Self, Arc<AtomicUsize>) {
        let press_count = Arc::new(AtomicUsize::new(0));
        (
            Self {
                store: NodeStore::new(),
                changes: ChangeSet::default(),
                built: false,
                on_build: Box::new(on_build),
                press_count: Arc::clone(&press_count),
                panic_on_press: false,
            },
            press_count,
        )
    }
}

impl RuntimeApp for TestApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.built {
            self.built = true;
            (self.on_build)(&mut self.store, &mut self.changes);
            return AppFrame::Direct { changes: &self.changes };
        }
        AppFrame::Clean
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        for ev in events.iter() {
            if ev.interaction() == Some(InteractionEvent::Press) {
                self.press_count.fetch_add(1, Ordering::Relaxed);
                if self.panic_on_press {
                    std::panic::resume_unwind(Box::new("simulated app on_press panic"));
                }
            }
        }
        false
    }
}

#[test]
fn haptic_table_packs_all_four_triggers_and_twelve_styles_in_one_word() {
    assert_eq!(Haptic::DESC.words(), 1, "nv.haptic must be a single 4-byte word");

    let all_styles = [
        PressHaptic::Selection,
        PressHaptic::Impact(ImpactStyle::Light),
        PressHaptic::Impact(ImpactStyle::Medium),
        PressHaptic::Impact(ImpactStyle::Heavy),
        PressHaptic::Impact(ImpactStyle::Soft),
        PressHaptic::Impact(ImpactStyle::Rigid),
        PressHaptic::Notification(NotificationHaptic::Success),
        PressHaptic::Notification(NotificationHaptic::Warning),
        PressHaptic::Notification(NotificationHaptic::Error),
        PressHaptic::ToggleOn,
        PressHaptic::ToggleOff,
        PressHaptic::LongPress,
    ];
    for style in all_styles {
        let raw = style.to_u8();
        assert_eq!(PressHaptic::from_u8(raw), Some(style));
        assert_eq!(PressHaptic::from_style(style.to_style()), style);
    }
    assert_eq!(PressHaptic::from_u8(0), None);
    assert_eq!(PressHaptic::from_u8(13), None);

    let val = HapticValue::single(HapticTrigger::PressActivate, PressHaptic::Impact(ImpactStyle::Medium))
        .with_trigger(HapticTrigger::PressDown, Some(PressHaptic::Impact(ImpactStyle::Soft)))
        .with_trigger(HapticTrigger::LongPress, Some(PressHaptic::LongPress))
        .with_trigger(HapticTrigger::Snap, Some(PressHaptic::Selection));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    val.write(&mut tx, n);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    assert_eq!(node_haptic_for(&store, n, HapticTrigger::PressActivate), Some(PressHaptic::Impact(ImpactStyle::Medium)));
    assert_eq!(node_haptic_for(&store, n, HapticTrigger::PressDown), Some(PressHaptic::Impact(ImpactStyle::Soft)));
    assert_eq!(node_haptic_for(&store, n, HapticTrigger::LongPress), Some(PressHaptic::LongPress));
    assert_eq!(node_haptic_for(&store, n, HapticTrigger::Snap), Some(PressHaptic::Selection));
    assert_eq!(node_haptic_for(&store, NodeId::ROOT, HapticTrigger::PressActivate), None);

    // Clearing one trigger preserves the other three.
    let cleared = pack_haptic_trigger(val.packed, HapticTrigger::PressDown, None);
    assert_eq!(unpack_haptic_trigger(cleared, HapticTrigger::PressDown), None);
    assert_eq!(unpack_haptic_trigger(cleared, HapticTrigger::PressActivate), Some(PressHaptic::Impact(ImpactStyle::Medium)));
    assert_eq!(unpack_haptic_trigger(cleared, HapticTrigger::LongPress), Some(PressHaptic::LongPress));
    assert_eq!(unpack_haptic_trigger(cleared, HapticTrigger::Snap), Some(PressHaptic::Selection));
}

#[test]
fn runtime_interceptor_fires_for_all_input_modalities_phases_long_press_and_respects_disabled_and_nesting() {
    let mem = Arc::new(MemoryHaptics::new());
    let btn_slot = Arc::new(std::sync::Mutex::new([NodeId::NULL; 7]));
    let slots_build = Arc::clone(&btn_slot);

    let (app, presses) = TestApp::new(move |store, changes| {
        let mut tx = store.tx();
        let press_btn = tx.create();
        let down_btn = tx.create();
        let long_btn = tx.create();
        let disabled_parent = tx.create();
        let disabled_child = tx.create();
        let outer_btn = tx.create();
        let inner_plain_btn = tx.create();

        tx.edit::<Interaction>(press_btn).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(press_btn).packed(pack_haptic_trigger(0, HapticTrigger::PressActivate, Some(PressHaptic::Selection)));

        tx.edit::<Interaction>(down_btn).listeners(InteractionEvent::PointerDown.into());
        tx.edit::<Haptic>(down_btn).packed(pack_haptic_trigger(0, HapticTrigger::PressDown, Some(PressHaptic::Impact(ImpactStyle::Rigid))));

        tx.edit::<Interaction>(long_btn).listeners(InteractionEvent::ContextMenu.into());
        tx.edit::<Haptic>(long_btn).packed(pack_haptic_trigger(0, HapticTrigger::LongPress, Some(PressHaptic::LongPress)));

        tx.edit::<Interaction>(disabled_parent).disabled(true);
        tx.edit::<Interaction>(disabled_child).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(disabled_child).packed(pack_haptic_trigger(0, HapticTrigger::PressActivate, Some(PressHaptic::Impact(ImpactStyle::Heavy))));
        tx.set_children(disabled_parent, &[disabled_child]);

        // Nested pressable: outer has haptic, inner has its own Press listener with NO haptic.
        tx.edit::<Interaction>(outer_btn).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(outer_btn).packed(pack_haptic_trigger(0, HapticTrigger::PressDown, Some(PressHaptic::Impact(ImpactStyle::Light))));
        tx.edit::<Interaction>(inner_plain_btn).listeners(InteractionEvent::Press.into());
        tx.set_children(outer_btn, &[inner_plain_btn]);

        tx.set_children(NodeId::ROOT, &[press_btn, down_btn, long_btn, disabled_parent, outer_btn]);
        tx.commit_into(changes);
        *slots_build.lock().unwrap() = [press_btn, down_btn, long_btn, disabled_parent, disabled_child, outer_btn, inner_plain_btn];
    });

    let mut rt = RuntimeBuilder::new().viewport(Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 }).build();
    rt.attach_app(Box::new(app)).unwrap();
    let _ = rt.tick(0.016).unwrap();
    let _hook = install_haptics_runtime(&mut rt, Arc::clone(&mem)).unwrap();

    let [press_btn, down_btn, long_btn, _disabled_parent, disabled_child, _outer_btn, inner_plain_btn] = *btn_slot.lock().unwrap();

    // 1. All pointer types + keyboard/AT Press fire `Selection` (Decision 1: no pointer gating).
    for pt in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_MOUSE] {
        let mut batch = EventBatchBuf::with_capacity(2, 0);
        batch.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: pt, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, press_btn, TimestampUs(1), InteractionEvent::PointerDown, 10.0, 10.0) });
        batch.push_press(SurfaceId::ROOT, press_btn, TimestampUs(2), 10.0, 10.0);
        rt.dispatch_events(batch.as_validated()).unwrap();
    }
    // Keyboard / AT Press with no preceding PointerDown also fires.
    let mut kb = EventBatchBuf::with_capacity(1, 0);
    kb.push_press(SurfaceId::ROOT, press_btn, TimestampUs(3), 0.0, 0.0);
    rt.dispatch_events(kb.as_validated()).unwrap();

    assert_eq!(
        mem.log(),
        vec![
            RecordedHaptic::Prepare(HapticStyle::Selection),
            RecordedHaptic::Selection,
            RecordedHaptic::Prepare(HapticStyle::Selection),
            RecordedHaptic::Selection,
            RecordedHaptic::Prepare(HapticStyle::Selection),
            RecordedHaptic::Selection,
            RecordedHaptic::Selection,
        ]
    );
    assert_eq!(presses.load(Ordering::Relaxed), 4);
    mem.clear();

    // 2. Opt-in PressPhase::Down fires immediately on PointerDown, NOT on Press.
    let mut down_b = EventBatchBuf::with_capacity(2, 0);
    down_b.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, down_btn, TimestampUs(10), InteractionEvent::PointerDown, 10.0, 10.0) });
    down_b.push_press(SurfaceId::ROOT, down_btn, TimestampUs(11), 10.0, 10.0);
    rt.dispatch_events(down_b.as_validated()).unwrap();
    assert_eq!(mem.log(), vec![RecordedHaptic::Impact(ImpactStyle::Rigid)]);
    mem.clear();

    // 3. LongPress fires on ContextMenu, NEVER on Press.
    let mut lp = EventBatchBuf::with_capacity(2, 0);
    lp.push_press(SurfaceId::ROOT, long_btn, TimestampUs(20), 10.0, 10.0);
    lp.push_context_menu(SurfaceId::ROOT, long_btn, TimestampUs(21), 10.0, 10.0);
    rt.dispatch_events(lp.as_validated()).unwrap();
    assert_eq!(mem.log(), vec![RecordedHaptic::Interaction(InteractionHaptic::LongPress)]);
    mem.clear();

    // 4. Disabled ancestor subtree never fires on PointerDown or Press.
    let mut dis = EventBatchBuf::with_capacity(2, 0);
    dis.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, disabled_child, TimestampUs(30), InteractionEvent::PointerDown, 10.0, 10.0) });
    dis.push_press(SurfaceId::ROOT, disabled_child, TimestampUs(31), 10.0, 10.0);
    rt.dispatch_events(dis.as_validated()).unwrap();
    assert!(mem.log().is_empty(), "disabled subtree must stay silent: {:?}", mem.log());

    // 5. Nested inner pressable without haptic does NOT trigger outer container's PointerDown haptic.
    let mut nested = EventBatchBuf::with_capacity(2, 0);
    nested.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, inner_plain_btn, TimestampUs(40), InteractionEvent::PointerDown, 10.0, 10.0) });
    nested.push_press(SurfaceId::ROOT, inner_plain_btn, TimestampUs(41), 10.0, 10.0);
    rt.dispatch_events(nested.as_validated()).unwrap();
    assert!(mem.log().is_empty(), "inner pressable must not fire outer container haptic: {:?}", mem.log());
}

#[test]
fn gesture_arena_tap_fires_scroll_or_drag_cancel_stays_silent_and_long_press_fires_context_menu() {
    let mem = Arc::new(MemoryHaptics::new());
    let btn_id = Arc::new(std::sync::Mutex::new(NodeId::NULL));
    let btn_build = Arc::clone(&btn_id);

    let (app, _) = TestApp::new(move |store, changes| {
        let mut tx = store.tx();
        let btn = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(300.0));
        tx.edit::<Layout>(btn).width(Length::points(200.0)).height(Length::points(200.0));
        let mask = nativeview_abi::EventSet::from_raw(
            (1u32 << InteractionEvent::Press as u32) | (1u32 << InteractionEvent::ContextMenu as u32),
        );
        tx.edit::<Interaction>(btn).listeners(mask);
        let packed = pack_haptic_trigger(
            pack_haptic_trigger(0, HapticTrigger::PressActivate, Some(PressHaptic::Impact(ImpactStyle::Medium))),
            HapticTrigger::LongPress,
            Some(PressHaptic::LongPress),
        );
        tx.edit::<Haptic>(btn).packed(packed);
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(changes);
        *btn_build.lock().unwrap() = btn;
    });

    let mut rt = RuntimeBuilder::new().viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 }).build();
    rt.attach_app(Box::new(app)).unwrap();
    let _ = rt.tick(0.016).unwrap();
    let _hook = install_haptics_runtime(&mut rt, Arc::clone(&mem)).unwrap();

    // Clean tap within slop: raw pointer down -> prepares; raw pointer up -> fires Press haptic.
    let mut tap = EventBatchBuf::with_capacity(2, 0);
    tap.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1_000), event: InteractionEvent::PointerDown, x: 50.0, y: 50.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    tap.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(50_000), event: InteractionEvent::PointerUp, x: 51.0, y: 51.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    rt.dispatch_events(tap.as_validated()).unwrap();
    assert_eq!(
        mem.log(),
        vec![
            RecordedHaptic::Prepare(HapticStyle::ImpactMedium),
            RecordedHaptic::Impact(ImpactStyle::Medium),
        ]
    );
    mem.clear();

    // Pointer cancel / drag past slop: prepares on down, NEVER fires Press haptic on cancel/up.
    let mut drag = EventBatchBuf::with_capacity(3, 0);
    drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(100_000), event: InteractionEvent::PointerDown, x: 50.0, y: 50.0, pointer_id: 2, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(120_000), event: InteractionEvent::PointerMove, x: 180.0, y: 180.0, pointer_id: 2, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(140_000), event: InteractionEvent::PointerUp, x: 180.0, y: 180.0, pointer_id: 2, buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    rt.dispatch_events(drag.as_validated()).unwrap();
    assert_eq!(
        mem.log(),
        vec![RecordedHaptic::Prepare(HapticStyle::ImpactMedium)],
        "drag exceeding tap slop must not fire Press haptic"
    );
}

#[test]
fn unsupported_is_swallowed_and_pre_dispatch_runs_even_when_app_panics() {
    let btn_id = Arc::new(std::sync::Mutex::new(NodeId::NULL));
    let btn_build = Arc::clone(&btn_id);
    let (app, presses) = TestApp::new(move |store, changes| {
        let mut tx = store.tx();
        let btn = tx.create();
        tx.edit::<Interaction>(btn).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(btn).packed(pack_haptic_trigger(0, HapticTrigger::PressActivate, Some(PressHaptic::Selection)));
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(changes);
        *btn_build.lock().unwrap() = btn;
    });

    // 1. Unsupported backend is swallowed cleanly and app still receives Press.
    let mut rt = RuntimeBuilder::new().headless(true).build();
    rt.attach_app(Box::new(app)).unwrap();
    let _ = rt.tick(0.016).unwrap();
    let _hook = install_haptics_runtime(&mut rt, Arc::new(UnsupportedHaptics)).unwrap();
    let btn = *btn_id.lock().unwrap();
    let mut b = EventBatchBuf::with_capacity(1, 0);
    b.push_press(SurfaceId::ROOT, btn, TimestampUs(1), 0.0, 0.0);
    rt.dispatch_events(b.as_validated()).unwrap();
    assert_eq!(presses.load(Ordering::Relaxed), 1);

    // 2. App panic inside on_press still fires haptic pre-dispatch.
    let mem = Arc::new(MemoryHaptics::new());
    let btn2_id = Arc::new(std::sync::Mutex::new(NodeId::NULL));
    let btn2_build = Arc::clone(&btn2_id);
    let (mut app2, _) = TestApp::new(move |store, changes| {
        let mut tx = store.tx();
        let btn = tx.create();
        tx.edit::<Interaction>(btn).listeners(InteractionEvent::Press.into());
        tx.edit::<Haptic>(btn).packed(pack_haptic_trigger(0, HapticTrigger::PressActivate, Some(PressHaptic::ToggleOn)));
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(changes);
        *btn2_build.lock().unwrap() = btn;
    });
    app2.panic_on_press = true;
    let mut rt2 = RuntimeBuilder::new().headless(true).build();
    rt2.attach_app(Box::new(app2)).unwrap();
    let _ = rt2.tick(0.016).unwrap();
    let _hook2 = install_haptics_runtime(&mut rt2, Arc::clone(&mem)).unwrap();
    let btn2 = *btn2_id.lock().unwrap();
    let mut b2 = EventBatchBuf::with_capacity(1, 0);
    b2.push_press(SurfaceId::ROOT, btn2, TimestampUs(2), 0.0, 0.0);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = rt2.dispatch_events(b2.as_validated());
    }));
    assert_eq!(mem.log(), vec![RecordedHaptic::Interaction(InteractionHaptic::ToggleOn)]);
}

struct MockDirectEnv {
    ops: nativeview_abi::OwnedHostOps<nativeview_haptics::NvModHapticsHostOps>,
}

impl MockDirectEnv {
    fn new(backend: Arc<dyn HapticsBackend>) -> Box<Self> {
        Box::new(Self { ops: box_haptics_host_ops(backend) })
    }

    unsafe extern "C" fn get_ops(
        ctx: *mut core::ffi::c_void,
        service_id: nativeview_abi::InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const core::ffi::c_void {
        if ctx.is_null()
            || service_id.0 != NV_MOD_HAPTICS_SERVICE_ID.0
            || schema_hash != NV_MOD_HAPTICS_SCHEMA_HASH
            || expected_size != core::mem::size_of::<nativeview_haptics::NvModHapticsHostOps>()
        {
            return core::ptr::null();
        }
        // SAFETY: `ctx` is a pinned `Box<MockDirectEnv>` alive for the test's scope.
        let this = unsafe { &*(ctx as *const Self) };
        this.ops.as_ptr().cast()
    }

    fn env(&self, reload_gen: u32) -> NvDirectHostEnv {
        NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
            surface: SurfaceToken::new(SurfaceId::ROOT, reload_gen),
            env_ctx: (self as *const Self).cast_mut().cast(),
            get_host_ops: Some(Self::get_ops),
            alloc_async_slot: None,
            cancel_async_slot: None,
            async_done: None,
            wake: None,
        }
    }
}

#[test]
fn view_macro_resolves_node_haptic_ext_and_reactive_surface_fires_via_direct_host_including_rebind() {
    let mem1 = Arc::new(MemoryHaptics::new());
    let mem2 = Arc::new(MemoryHaptics::new());
    let env1 = MockDirectEnv::new(Arc::clone(&mem1) as Arc<dyn HapticsBackend>);
    let env2 = MockDirectEnv::new(Arc::clone(&mem2) as Arc<dyn HapticsBackend>);

    let clicked = Rc::new(Cell::new(0u32));
    let clicked_cb = Rc::clone(&clicked);
    let sig_out = Rc::new(Cell::new(None::<Signal<bool>>));
    let sig_capture = Rc::clone(&sig_out);

    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let on = Signal::new(false);
        sig_capture.set(Some(on));
        let style = move || if on.get() { PressHaptic::ToggleOff } else { PressHaptic::ToggleOn };
        let c = Rc::clone(&clicked_cb);
        view! {
            Node(
                on_press: move |_| { c.set(c.get() + 1); },
                haptic: style,
                haptic_down: PressHaptic::Impact(ImpactStyle::Soft),
                haptic_long_press: PressHaptic::LongPress,
            ) {
                "Toggle"
            }
        }
    });
    let mut app = ReactiveRuntimeApp::new(surface);
    app.bind_direct_host(Some(env1.env(1)));
    let _ = app.render_frame(FrameId(1));
    let node_id = app.surface().store().children(NodeId::ROOT)[0];

    // PointerDown -> Soft impact; Press -> ToggleOn; ContextMenu -> LongPress.
    let mut batch = EventBatchBuf::with_capacity(3, 0);
    batch.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, node_id, TimestampUs(1), InteractionEvent::PointerDown, 5.0, 5.0) });
    batch.push_press(SurfaceId::ROOT, node_id, TimestampUs(2), 5.0, 5.0);
    batch.push_context_menu(SurfaceId::ROOT, node_id, TimestampUs(3), 5.0, 5.0);
    app.dispatch_events(batch.as_validated());

    assert_eq!(clicked.get(), 1);
    assert_eq!(
        mem1.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Soft),
            RecordedHaptic::Interaction(InteractionHaptic::ToggleOn),
            RecordedHaptic::Interaction(InteractionHaptic::LongPress),
        ]
    );

    // Flip reactive signal to `on = true` -> next Press fires ToggleOff, and rebind DirectHost to mem2!
    app.in_root_scope(|| {
        sig_out.get().unwrap().set(true);
    });
    let _ = app.render_frame(FrameId(2));
    app.bind_direct_host(Some(env2.env(2)));

    let mut b2 = EventBatchBuf::with_capacity(1, 0);
    b2.push_press(SurfaceId::ROOT, node_id, TimestampUs(4), 5.0, 5.0);
    app.dispatch_events(b2.as_validated());
    assert_eq!(mem2.log(), vec![RecordedHaptic::Interaction(InteractionHaptic::ToggleOff)]);
    app.bind_direct_host(None);
}

#[test]
fn warm_declarative_press_and_prepare_are_zero_alloc_and_scale_to_10k_nodes() {
    let backend = Arc::new(CountingNoAllocHaptics::default());
    let first_id = Arc::new(std::sync::Mutex::new(NodeId::NULL));
    let last_id = Arc::new(std::sync::Mutex::new(NodeId::NULL));
    let f_b = Arc::clone(&first_id);
    let l_b = Arc::clone(&last_id);

    const N: usize = 10_000;
    let (app, _) = TestApp::new(move |store, changes| {
        let mut tx = store.tx();
        let mut ids = Vec::with_capacity(N);
        for i in 0..N {
            let n = tx.create();
            tx.edit::<Interaction>(n).listeners(InteractionEvent::Press.into());
            let style = if i % 2 == 0 { PressHaptic::Selection } else { PressHaptic::Impact(ImpactStyle::Light) };
            tx.edit::<Haptic>(n).packed(pack_haptic_trigger(0, HapticTrigger::PressActivate, Some(style)));
            ids.push(n);
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(changes);
        *f_b.lock().unwrap() = ids[0];
        *l_b.lock().unwrap() = ids[N - 1];
    });

    let mut rt = RuntimeBuilder::new().headless(true).build();
    rt.attach_app(Box::new(app)).unwrap();
    let _ = rt.tick(0.016).unwrap();
    let _hook = install_haptics_runtime(&mut rt, Arc::clone(&backend)).unwrap();

    let first = *first_id.lock().unwrap();
    let last = *last_id.lock().unwrap();
    let mut batch = EventBatchBuf::with_capacity(4, 0);
    batch.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, first, TimestampUs(1), InteractionEvent::PointerDown, 1.0, 1.0) });
    batch.push_press(SurfaceId::ROOT, first, TimestampUs(2), 1.0, 1.0);
    batch.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, last, TimestampUs(3), InteractionEvent::PointerDown, 1.0, 1.0) });
    batch.push_press(SurfaceId::ROOT, last, TimestampUs(4), 1.0, 1.0);

    // Warmup scratch buffers once.
    rt.dispatch_events(batch.as_validated()).unwrap();

    let (_, allocs) = count_allocs(|| {
        for _ in 0..100 {
            rt.dispatch_events(batch.as_validated()).unwrap();
        }
    });
    assert_eq!(allocs, 0, "steady-state declarative press + prepare across 10k nodes must allocate 0 bytes");
    assert_eq!(backend.prepares.load(Ordering::Relaxed), 202);
    assert_eq!(backend.plays.load(Ordering::Relaxed), 202);

    // Also verify ReactiveSurface ViewHapticInterceptor is 0-alloc steady state!
    let env = MockDirectEnv::new(Arc::clone(&backend) as Arc<dyn HapticsBackend>);
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new().on_press(|_| {}).haptic(PressHaptic::Selection)
    });
    let mut rapp = ReactiveRuntimeApp::new(surface);
    rapp.bind_direct_host(Some(env.env(1)));
    let _ = rapp.render_frame(FrameId(1));
    let rnode = rapp.surface().store().children(NodeId::ROOT)[0];
    let mut rb = EventBatchBuf::with_capacity(2, 0);
    rb.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, rnode, TimestampUs(1), InteractionEvent::PointerDown, 1.0, 1.0) });
    rb.push_press(SurfaceId::ROOT, rnode, TimestampUs(2), 1.0, 1.0);
    rapp.dispatch_events(rb.as_validated());

    let (_, view_allocs) = count_allocs(|| {
        for _ in 0..100 {
            rapp.dispatch_events(rb.as_validated());
        }
    });
    assert_eq!(view_allocs, 0, "steady-state ViewHapticInterceptor press + prepare must allocate 0 bytes");
    rapp.bind_direct_host(None);
}

#[test]
fn use_haptics_dispatches_via_direct_host_context_fallback_and_zero_alloc() {
    // 1. No host or service context -> safe no-op.
    let noop = use_haptics();
    noop.impact(ImpactStyle::Light);
    noop.selection();
    noop.notification(NotificationHaptic::Success);
    noop.interaction(InteractionHaptic::ToggleOn);

    // 2. DirectHostHandle takes precedence; unbinding falls back to scoped HapticsService context.
    let host_mem = Arc::new(MemoryHaptics::new());
    let ctx_mem = Arc::new(MemoryHaptics::new());
    let env = MockDirectEnv::new(Arc::clone(&host_mem) as Arc<dyn HapticsBackend>);
    let ctx_svc = Arc::new(HapticsService::new(Arc::clone(&ctx_mem)));
    let handle_slot = Rc::new(std::cell::RefCell::new(None));
    let handle_out = Rc::clone(&handle_slot);

    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(Arc::clone(&ctx_svc));
        *handle_slot.borrow_mut() = Some(use_haptics());
        Node::new()
    });
    let mut app = ReactiveRuntimeApp::new(surface);
    app.bind_direct_host(Some(env.env(1)));
    let _ = app.render_frame(FrameId(1));

    let h = handle_out.borrow().clone().expect("use_haptics captured in view");
    h.impact(ImpactStyle::Medium);
    h.selection();
    h.notification(NotificationHaptic::Warning);
    h.interaction(InteractionHaptic::ToggleOn);
    assert_eq!(
        host_mem.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Medium),
            RecordedHaptic::Selection,
            RecordedHaptic::Notification(NotificationHaptic::Warning),
            RecordedHaptic::Interaction(InteractionHaptic::ToggleOn),
        ]
    );
    assert!(ctx_mem.log().is_empty());

    // Unbind direct host -> same handle transparently falls back to scoped HapticsService context.
    app.bind_direct_host(None);
    h.impact(ImpactStyle::Soft);
    h.interaction(InteractionHaptic::ToggleOff);
    assert_eq!(
        ctx_mem.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Soft),
            RecordedHaptic::Interaction(InteractionHaptic::ToggleOff),
        ]
    );

    // 3. Steady-state direct-host dispatch allocates zero heap bytes.
    let no_alloc = Arc::new(CountingNoAllocHaptics::default());
    let env_na = MockDirectEnv::new(Arc::clone(&no_alloc) as Arc<dyn HapticsBackend>);
    app.bind_direct_host(Some(env_na.env(2)));
    h.impact(ImpactStyle::Light);
    let (_, allocs) = count_allocs(|| {
        for _ in 0..100 {
            h.impact(ImpactStyle::Light);
        }
    });
    assert_eq!(allocs, 0, "steady-state ViewHaptics::impact must allocate 0 bytes");
    assert_eq!(no_alloc.plays.load(Ordering::Relaxed), 101);
    app.bind_direct_host(None);
}
