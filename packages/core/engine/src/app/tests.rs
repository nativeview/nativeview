use std::cell::Cell;
use std::ffi::c_void;

use nativeview_abi::{
    with_bytes_sink, EventBatchBuf, FrameId, InterfaceId, NodeId, NvBufferSlice, NvComponentApi,
    NvDevApi, NvEventBatch, NvFrameApi, NvGestureDisposition, NvHostApi, NvHostCallbacks,
    NvInspectApi, NvIntrinsicSize, NvLayoutApi, NvMapEntry, NvPropsRef, NvSizeConstraints,
    NvSurfaceApi, NvValue, SurfaceId, TimestampUs, ValidatedEvents, NV_IFACE_COMPONENT,
    NV_IFACE_DEV, NV_IFACE_FRAME, NV_IFACE_HOST, NV_IFACE_INSPECT, NV_IFACE_LAYOUT, NV_IFACE_SURFACE, NV_TICK_DEMAND_AFTER_MS, NV_TICK_DEMAND_IDLE,
};

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanicTarget {
    None,
    Create,
    Render,
    DispatchEvents,
    Measure,
    HitTest,
    SetProps,
    DrainEmittedEvents,
    ApplyHotPatch,
    SnapshotState,
    RestoreState,
    Inspect,
    BindHost,
    DispatchHostEvents,
    Tick,
    TickDemand,
    Destroy,
    NonStringPayload,
}

thread_local! {
    static PANIC_TARGET: Cell<PanicTarget> = const { Cell::new(PanicTarget::None) };
}

fn set_panic_target(target: PanicTarget) {
    PANIC_TARGET.with(|cell| cell.set(target));
}

fn current_panic_target() -> PanicTarget {
    PANIC_TARGET.with(Cell::get)
}

struct PanickingTestApp {
    surface_id: SurfaceId,
    frame_buf: Vec<u8>,
    emitted_buf: EventBatchBuf,
    state_buf: Vec<u8>,
}

impl Drop for PanickingTestApp {
    fn drop(&mut self) {
        if current_panic_target() == PanicTarget::Destroy {
            panic!("boom in destroy for {}", self.surface_id);
        }
    }
}

impl NvApp for PanickingTestApp {
    fn create(surface_id: SurfaceId) -> Self {
        match current_panic_target() {
            PanicTarget::Create => panic!("boom in create"),
            PanicTarget::NonStringPayload => std::panic::panic_any(404u32),
            _ => {
                let mut emitted_buf = EventBatchBuf::new();
                emitted_buf.push_press(surface_id, NodeId::ROOT, TimestampUs(10), 1.0, 2.0);
                Self {
                    surface_id,
                    frame_buf: vec![0xAA, 0xBB],
                    emitted_buf,
                    state_buf: vec![1, 2, 3],
                }
            }
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        if current_panic_target() == PanicTarget::Render {
            panic!("boom in render frame {frame_id}");
        }
        &self.frame_buf
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        if current_panic_target() == PanicTarget::DispatchEvents {
            panic!("boom in dispatch_events");
        }
        true
    }

    fn measure(&mut self, _constraints: NvSizeConstraints) -> NvIntrinsicSize {
        if current_panic_target() == PanicTarget::Measure {
            panic!("boom in measure");
        }
        NvIntrinsicSize {
            width: 123.0,
            height: 45.0,
        }
    }

    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NvGestureDisposition {
        if current_panic_target() == PanicTarget::HitTest {
            panic!("boom in hit_test");
        }
        NvGestureDisposition::Claim
    }

    fn set_props(&mut self, _props: NvPropsRef<'_>) -> bool {
        if current_panic_target() == PanicTarget::SetProps {
            panic!("boom in set_props");
        }
        true
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        if current_panic_target() == PanicTarget::DrainEmittedEvents {
            panic!("boom in drain_emitted_events");
        }
        self.emitted_buf.as_validated()
    }

    fn inspect(&self, query: &[u8]) -> Vec<u8> {
        if current_panic_target() == PanicTarget::Inspect {
            panic!("boom in inspect");
        }
        query.iter().rev().copied().collect()
    }

    fn apply_hot_patch(&mut self, _patch: &crate::HotPatchMsg) -> bool {
        if current_panic_target() == PanicTarget::ApplyHotPatch {
            panic!("boom in apply_hot_patch");
        }
        true
    }

    fn snapshot_state(&mut self) -> &[u8] {
        if current_panic_target() == PanicTarget::SnapshotState {
            panic!("boom in snapshot_state");
        }
        &self.state_buf
    }

    fn restore_state(&mut self, state: &[u8]) {
        if current_panic_target() == PanicTarget::RestoreState {
            panic!("boom in restore_state");
        }
        self.state_buf = state.to_vec();
    }

    fn bind_host(&mut self, _callbacks: Option<NvHostCallbacks>) {
        if current_panic_target() == PanicTarget::BindHost {
            panic!("boom in bind_host");
        }
    }

    fn dispatch_host_events(&mut self, _batch: &[u8]) -> bool {
        if current_panic_target() == PanicTarget::DispatchHostEvents {
            panic!("boom in dispatch_host_events");
        }
        true
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        if current_panic_target() == PanicTarget::Tick {
            panic!("boom in tick at {now_ms}");
        }
        true
    }

    fn tick_demand(&self, now_ms: u64) -> crate::TickDemand {
        if current_panic_target() == PanicTarget::TickDemand {
            panic!("boom in tick_demand at {now_ms}");
        }
        crate::TickDemand::AfterMs(250)
    }
}

crate::export_nv_app!(PanickingTestApp, symbol = test_panicking_app_get_interface);

unsafe extern "C" {
    fn test_panicking_app_get_interface(interface_id: InterfaceId) -> *const c_void;
}

#[test]
fn export_nv_app_catches_panics_across_all_15_shims_and_null_handles() {
    clear_last_ffi_panic();
    set_panic_target(PanicTarget::None);

    // SAFETY: Tests the locally exported `export_nv_app!` C ABI tables, panic catch-unwind
    // boundaries, null-handle guards, and balanced create/destroy lifecycle.
    unsafe {
        let surface =
            &*(test_panicking_app_get_interface(NV_IFACE_SURFACE) as *const NvSurfaceApi);
        let layout =
            &*(test_panicking_app_get_interface(NV_IFACE_LAYOUT) as *const NvLayoutApi);
        let component =
            &*(test_panicking_app_get_interface(NV_IFACE_COMPONENT) as *const NvComponentApi);
        let dev = &*(test_panicking_app_get_interface(NV_IFACE_DEV) as *const NvDevApi);
        let host = &*(test_panicking_app_get_interface(NV_IFACE_HOST) as *const NvHostApi);
        let frame = &*(test_panicking_app_get_interface(NV_IFACE_FRAME) as *const NvFrameApi);
        let inspect =
            &*(test_panicking_app_get_interface(NV_IFACE_INSPECT) as *const NvInspectApi);
        let ask = |handle, query: &[u8]| {
            let mut replies = Vec::new();
            with_bytes_sink(
                |bytes| replies.push(bytes.to_vec()),
                |sink, ctx| (inspect.inspect)(handle, NvBufferSlice::from_slice(query), sink, ctx),
            )
            .unwrap();
            replies
        };

        // 0. Null handle guards across all 15 handle-taking shims (no dereference, no panic).
        let null_h = std::ptr::null_mut();
        assert_eq!((surface.render)(null_h, FrameId(1)).len, 0);
        assert_eq!((surface.dispatch_events)(null_h, NvEventBatch::EMPTY), 0);
        assert_eq!(
            (layout.measure)(null_h, NvSizeConstraints::loose(100.0, 100.0)),
            NvIntrinsicSize {
                width: 0.0,
                height: 0.0
            }
        );
        assert_eq!(
            (layout.hit_test)(null_h, 0.0, 0.0, 0),
            NvGestureDisposition::PassThrough as u8
        );
        assert_eq!((component.set_props)(null_h, std::ptr::null(), 0), 0);
        assert_eq!((component.drain_emitted_events)(null_h).event_count, 0);
        assert_eq!((dev.apply_hot_patch)(null_h, NvBufferSlice::EMPTY), 0);
        assert_eq!((dev.snapshot_state)(null_h).len, 0);
        (dev.restore_state)(null_h, NvBufferSlice::EMPTY);
        (host.bind_host)(null_h, std::ptr::null());
        assert_eq!((host.dispatch_host_events)(null_h, NvBufferSlice::EMPTY), 0);
        assert_eq!((frame.tick)(null_h, 1), 0);
        let mut next_ms = 7u32;
        assert_eq!((frame.demand)(null_h, 1, &mut next_ms), NV_TICK_DEMAND_IDLE);
        assert_eq!(next_ms, 7, "a null handle writes nothing");
        assert!(ask(null_h, &[1, 2]).is_empty(), "a null handle does not reply");
        (surface.destroy)(null_h);
        assert_eq!(last_ffi_panic(), None);

        // 1. Panicking `create` returns null and records message; non-string payloads also work.
        set_panic_target(PanicTarget::Create);
        let h_fail = (surface.create)(SurfaceId::new(7, 0));
        assert!(h_fail.is_null());
        let peeked = last_ffi_panic().expect("create panic recorded");
        assert!(peeked.contains("NvSurfaceApi::create"));
        assert!(peeked.contains("boom in create"));
        assert_eq!(take_last_ffi_panic(), Some(peeked));
        assert_eq!(last_ffi_panic(), None);

        set_panic_target(PanicTarget::NonStringPayload);
        let h_non_str = (surface.create)(SurfaceId::new(8, 0));
        assert!(h_non_str.is_null());
        let non_str_msg = take_last_ffi_panic().expect("non-string panic recorded");
        assert!(non_str_msg.contains("non-string panic payload"));

        // 2. Normal create + verify happy path does not record any panic, AND verify non-canonical
        // index-0 SurfaceId from C PODs is canonicalized to `SurfaceId::NULL` at FFI ingress.
        set_panic_target(PanicTarget::None);
        // SAFETY: `SurfaceId` is `#[repr(transparent)]` over `u32`; simulating raw C POD bits.
        let non_canonical_sid = core::mem::transmute::<u32, SurfaceId>(0x0500_0000);
        let h_canon = (surface.create)(non_canonical_sid);
        assert!(!h_canon.is_null());
        assert_eq!((*(h_canon as *const PanickingTestApp)).surface_id, SurfaceId::NULL);
        (surface.destroy)(h_canon);

        let handle = (surface.create)(SurfaceId::new(42, 0));
        assert!(!handle.is_null());
        assert_eq!((surface.render)(handle, FrameId(1)).as_slice(), &[0xAA, 0xBB]);
        assert_eq!(
            (layout.measure)(handle, NvSizeConstraints::loose(300.0, 200.0)),
            NvIntrinsicSize {
                width: 123.0,
                height: 45.0
            }
        );
        assert_eq!(
            (layout.hit_test)(handle, 1.0, 2.0, 0),
            NvGestureDisposition::Claim as u8
        );
        assert_eq!(last_ffi_panic(), None);

        // 3. Verify every remaining shim survives panics and returns its exact sentinel.
        set_panic_target(PanicTarget::Render);
        let r = (surface.render)(handle, FrameId(99));
        assert!(r.ptr.is_null() && r.len == 0);
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvSurfaceApi::render") && msg.contains("boom in render frame 99"));

        set_panic_target(PanicTarget::DispatchEvents);
        let mut ev_buf = EventBatchBuf::new();
        ev_buf.push_press(SurfaceId::new(42, 0), NodeId::new(2, 0), TimestampUs(100), 1.0, 2.0);
        assert_eq!((surface.dispatch_events)(handle, ev_buf.as_raw_batch()), 0);
        let msg = take_last_ffi_panic().unwrap();
        assert!(
            msg.contains("NvSurfaceApi::dispatch_events")
                && msg.contains("boom in dispatch_events")
        );

        set_panic_target(PanicTarget::Measure);
        assert_eq!(
            (layout.measure)(handle, NvSizeConstraints::loose(100.0, 100.0)),
            NvIntrinsicSize {
                width: 0.0,
                height: 0.0
            }
        );
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvLayoutApi::measure") && msg.contains("boom in measure"));

        set_panic_target(PanicTarget::HitTest);
        assert_eq!(
            (layout.hit_test)(handle, 5.0, 6.0, 1),
            NvGestureDisposition::PassThrough as u8
        );
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvLayoutApi::hit_test") && msg.contains("boom in hit_test"));

        set_panic_target(PanicTarget::SetProps);
        let entries = [NvMapEntry::new("k", NvValue::i64(1))];
        assert_eq!(
            (component.set_props)(handle, entries.as_ptr(), entries.len() as u32),
            0
        );
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvComponentApi::set_props") && msg.contains("boom in set_props"));

        set_panic_target(PanicTarget::DrainEmittedEvents);
        let drained = (component.drain_emitted_events)(handle);
        assert!(drained.events.is_null() && drained.event_count == 0);
        let msg = take_last_ffi_panic().unwrap();
        assert!(
            msg.contains("NvComponentApi::drain_emitted_events")
                && msg.contains("boom in drain_emitted_events")
        );

        set_panic_target(PanicTarget::ApplyHotPatch);
        let patch = crate::HotPatchMsg::DevStatus {
            message: "x".into(),
            latency_ms: 0,
        }
        .to_bytes()
        .unwrap();
        assert_eq!(
            (dev.apply_hot_patch)(handle, NvBufferSlice::from_slice(&patch)),
            0
        );
        let msg = take_last_ffi_panic().unwrap();
        assert!(
            msg.contains("NvDevApi::apply_hot_patch") && msg.contains("boom in apply_hot_patch")
        );

        set_panic_target(PanicTarget::SnapshotState);
        let snap = (dev.snapshot_state)(handle);
        assert!(snap.ptr.is_null() && snap.len == 0);
        let msg = take_last_ffi_panic().unwrap();
        assert!(
            msg.contains("NvDevApi::snapshot_state") && msg.contains("boom in snapshot_state")
        );

        set_panic_target(PanicTarget::RestoreState);
        (dev.restore_state)(handle, NvBufferSlice::from_slice(&[9, 8, 7]));
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvDevApi::restore_state") && msg.contains("boom in restore_state"));

        set_panic_target(PanicTarget::Inspect);
        assert_eq!(ask(handle, &[1, 2]), vec![Vec::<u8>::new()], "a panic gives an empty reply");
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvInspectApi::inspect") && msg.contains("boom in inspect"));
        set_panic_target(PanicTarget::None);
        assert_eq!(ask(handle, &[1, 2]), vec![vec![2, 1]]);

        set_panic_target(PanicTarget::BindHost);
        let empty_cb = NvHostCallbacks::EMPTY;
        (host.bind_host)(handle, &empty_cb);
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvHostApi::bind_host") && msg.contains("boom in bind_host"));

        set_panic_target(PanicTarget::DispatchHostEvents);
        assert_eq!(
            (host.dispatch_host_events)(handle, NvBufferSlice::from_slice(b"host")),
            0
        );
        let msg = take_last_ffi_panic().unwrap();
        assert!(
            msg.contains("NvHostApi::dispatch_host_events")
                && msg.contains("boom in dispatch_host_events")
        );

        // `NvFrameApi`: the app's tick and demand, then their panics (idle / clean sentinels).
        set_panic_target(PanicTarget::None);
        assert_eq!((frame.tick)(handle, 10), 1);
        assert_eq!((frame.demand)(handle, 10, &mut next_ms), NV_TICK_DEMAND_AFTER_MS);
        assert_eq!(next_ms, 250);
        assert_eq!((frame.demand)(handle, 10, std::ptr::null_mut()), NV_TICK_DEMAND_AFTER_MS);
        assert_eq!(super::frame::read_tick_demand(*frame, handle, 10), crate::TickDemand::AfterMs(250));
        set_panic_target(PanicTarget::Tick);
        assert_eq!((frame.tick)(handle, 11), 0);
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvFrameApi::tick") && msg.contains("boom in tick at 11"));
        set_panic_target(PanicTarget::TickDemand);
        assert_eq!((frame.demand)(handle, 12, &mut next_ms), NV_TICK_DEMAND_IDLE);
        let msg = take_last_ffi_panic().unwrap();
        assert!(msg.contains("NvFrameApi::demand") && msg.contains("boom in tick_demand at 12"));
        assert_eq!(super::frame::read_tick_demand(*frame, handle, 12), crate::TickDemand::Idle);
        let _ = take_last_ffi_panic();

        // 4. Panicking `destroy` (Drop) survives without aborting and records the message.
        set_panic_target(PanicTarget::Destroy);
        (surface.destroy)(handle);
        let msg = take_last_ffi_panic().unwrap();
        assert!(
            msg.contains("NvSurfaceApi::destroy")
                && msg.contains("boom in destroy for surface(42,0)")
        );
        set_panic_target(PanicTarget::None);
        assert_eq!(last_ffi_panic(), None);
    }
}

#[derive(Default)]
struct DirectOnlyPropsApp {
    count: i64,
    route: String,
    nested_flag: bool,
    tag_count: usize,
}

impl NvApp for DirectOnlyPropsApp {
    fn create(_surface_id: SurfaceId) -> Self {
        Self::default()
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &[]
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let mut changed = false;
        if let Some(c) = props.get("count").and_then(|v| v.as_i64()) {
            self.count = c;
            changed = true;
        }
        if let Some(r) = props.get("route").and_then(|v| v.as_str()) {
            self.route = r.to_owned();
            changed = true;
        }
        if let Some(flag) = props
            .get("meta")
            .and_then(|m| m.get("active"))
            .and_then(|v| v.as_bool())
        {
            self.nested_flag = flag;
            changed = true;
        }
        if let Some(tags) = props.get("tags").and_then(|v| v.as_array()) {
            self.tag_count = tags.len();
            changed = true;
        }
        changed
    }
}

#[test]
fn direct_set_props_reads_nested_maps_and_arrays_zero_copy() {
    let mut app = DirectOnlyPropsApp::create(SurfaceId::ROOT);
    let nested_entries = [NvMapEntry::new("active", NvValue::bool(true))];
    let tag_elems = [NvValue::from_str("a"), NvValue::from_str("b")];
    let entries = [
        NvMapEntry::new("count", NvValue::i64(77)),
        NvMapEntry::new("route", NvValue::from_str("/docs/abi")),
        NvMapEntry::new("meta", NvValue::map(&nested_entries)),
        NvMapEntry::new("tags", NvValue::array(&tag_elems)),
    ];

    // SAFETY: `entries` and its nested backing slices outlive the synchronous `set_props` call.
    assert!(app.set_props(unsafe { NvPropsRef::from_slice(&entries) }));
    assert_eq!(app.count, 77);
    assert_eq!(app.route, "/docs/abi");
    assert!(app.nested_flag);
    assert_eq!(app.tag_count, 2);
    assert!(!app.set_props(NvPropsRef::EMPTY));
}

#[deny(unsafe_code)]
mod deny_unsafe_export_smoke {
    use nativeview_abi::{FrameId, SurfaceId, ValidatedEvents};

    use crate::NvApp;

    struct SafeOnlyApp;

    impl NvApp for SafeOnlyApp {
        fn create(_surface_id: SurfaceId) -> Self {
            Self
        }

        fn render(&mut self, _frame_id: FrameId) -> &[u8] {
            &[]
        }

        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            false
        }
    }

    crate::export_nv_app!(SafeOnlyApp, symbol = test_safe_only_app_get_interface);
}

#[cfg(panic = "unwind")]
#[test]
fn ffi_catch_unwind_and_slot_survive_bomb_and_recursive_bomb_payloads() {
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct Bomb(Arc<AtomicBool>);
    impl Drop for Bomb {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
            panic!("bomb payload destructor");
        }
    }
    struct RecursiveBomb(Arc<AtomicUsize>);
    impl Drop for RecursiveBomb {
        fn drop(&mut self) {
            if self.0.fetch_add(1, Ordering::AcqRel) < 32 {
                std::panic::panic_any(RecursiveBomb(Arc::clone(&self.0)));
            }
        }
    }
    thread_local! {
        static TEST_SLOT: RefCell<String> = const { RefCell::new(String::new()) };
    }

    clear_last_ffi_panic();
    let dropped = Arc::new(AtomicBool::new(false));
    let d1 = Arc::clone(&dropped);
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ffi_catch_unwind("test::bomb", -1i32, || {
            std::panic::panic_any(Bomb(d1));
        })
    }));
    assert_eq!(out.ok(), Some(-1), "ffi_catch_unwind must contain bomb payload Drop");
    assert!(dropped.load(Ordering::Acquire));
    assert!(
        take_last_ffi_panic()
            .as_deref()
            .is_some_and(|m| m.contains("test::bomb") && m.contains("non-string panic payload"))
    );

    let rec_drops = Arc::new(AtomicUsize::new(0));
    let r1 = Arc::clone(&rec_drops);
    let slot_out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        catch_unwind_into_slot(&TEST_SLOT, "test::slot_rec", -2i32, || {
            std::panic::panic_any(RecursiveBomb(r1));
        })
    }));
    assert_eq!(slot_out.ok(), Some(-2), "catch_unwind_into_slot must contain recursive bomb");
    let attempts = rec_drops.load(Ordering::Acquire);
    assert!((1..=8).contains(&attempts), "recursive bomb must stop in bounded attempts, got {attempts}");
    TEST_SLOT.with(|s| {
        let msg = s.borrow();
        assert!(msg.contains("test::slot_rec") && msg.contains("non-string panic payload"), "{msg}");
    });
}
