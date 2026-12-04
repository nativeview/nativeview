//! Cross-surface reactive `SharedAtom<T>` + `DioxusMultiSurfaceApp` integration tests
//! (`[INV:cross-surface-reactive-wake]`).

#![cfg(not(target_arch = "wasm32"))]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dioxus_core::Element;
use nativeview_abi::SurfaceId;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{
    create_multi_surface_runtime_app, use_shared_atom, DioxusMultiSurfaceApp,
    DioxusMultiSurfaceNvApp, DioxusRuntimeApp, DioxusSurface, SharedAtom, SurfaceMountCtx,
};
use nativeview_engine::{NvApp, Viewport};
use nv_runtime::{RuntimeBuilder, INITIAL_PROPS_PROP, SURFACE_KEY_PROP};

static SHARED_COUNTER: SharedAtom<u32> = SharedAtom::new(|| 10);
static UNMOUNT_ATOM: SharedAtom<u32> = SharedAtom::new(|| 0);

fn shared_counter_view() -> Element {
    let atom = use_shared_atom(&SHARED_COUNTER);
    let value = atom.get();
    rsx! {
        text { "{value}" }
    }
}

fn unmount_observer_view() -> Element {
    let atom = use_shared_atom(&UNMOUNT_ATOM);
    let value = atom.get();
    rsx! {
        text { "{value}" }
    }
}

fn read_text_slab(rt: &nv_runtime::SurfaceRuntime) -> String {
    let guard = rt.acquire_scene().expect("acquire scene");
    let view = guard.view();
    if view.text_slab.is_null() || view.text_slab_len == 0 {
        return String::new();
    }
    // SAFETY: `guard` holds the scene reader lock for `text_slab_len` bytes.
    let bytes =
        unsafe { std::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    std::str::from_utf8(bytes)
        .expect("UTF-8 text slab")
        .trim_end_matches('\0')
        .to_owned()
}

fn make_runtime(sid: SurfaceId) -> nv_runtime::SurfaceRuntime {
    RuntimeBuilder::new()
        .surface_id(sid)
        .viewport(Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        })
        .build()
}

#[test]
fn shared_atom_cross_surface_wake_and_rerender_without_polling() {
    SHARED_COUNTER.set(42);
    let wakes_a = Arc::new(AtomicUsize::new(0));
    let wakes_b = Arc::new(AtomicUsize::new(0));

    let sid_a = SurfaceId::new(101, 0);
    let mut rt_a = make_runtime(sid_a);
    {
        let wakes = wakes_a.clone();
        rt_a.wake_bridge().set_sink(Arc::new(move || {
            wakes.fetch_add(1, Ordering::AcqRel);
        }));
    }
    rt_a.attach_app(Box::new(DioxusRuntimeApp::new(DioxusSurface::new(
        sid_a,
        shared_counter_view,
    ))))
    .expect("attach surface A");

    let sid_b = SurfaceId::new(102, 0);
    let mut rt_b = make_runtime(sid_b);
    {
        let wakes = wakes_b.clone();
        rt_b.wake_bridge().set_sink(Arc::new(move || {
            wakes.fetch_add(1, Ordering::AcqRel);
        }));
    }
    rt_b.attach_app(Box::new(DioxusRuntimeApp::new(DioxusSurface::new(
        sid_b,
        shared_counter_view,
    ))))
    .expect("attach surface B");

    rt_a.tick(0.016).expect("initial tick A");
    rt_b.tick(0.016).expect("initial tick B");
    assert_eq!(read_text_slab(&rt_a), "42");
    assert_eq!(read_text_slab(&rt_b), "42");
    assert!(SHARED_COUNTER.subscriber_count() >= 2);

    let wakes_a_before = wakes_a.load(Ordering::Acquire);
    let wakes_b_before = wakes_b.load(Ordering::Acquire);

    // Mutate atom -> BOTH subscribed surfaces wake immediately via WakeBridge (0 polling timers).
    SHARED_COUNTER.set(99);
    assert!(
        wakes_a.load(Ordering::Acquire) > wakes_a_before,
        "Surface A WakeBridge must fire on SharedAtom mutation"
    );
    assert!(
        wakes_b.load(Ordering::Acquire) > wakes_b_before,
        "Surface B WakeBridge must fire immediately without polling"
    );

    rt_a.tick(0.016).expect("second tick A");
    rt_b.tick(0.016).expect("second tick B");
    assert_eq!(read_text_slab(&rt_a), "99");
    assert_eq!(read_text_slab(&rt_b), "99");
}

#[test]
fn shared_atom_cleanly_unsubscribes_on_surface_drop() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let before = UNMOUNT_ATOM.subscriber_count();

    {
        let sid = SurfaceId::new(201, 0);
        let mut rt = make_runtime(sid);
        let wakes_c = wakes.clone();
        rt.wake_bridge().set_sink(Arc::new(move || {
            wakes_c.fetch_add(1, Ordering::AcqRel);
        }));
        rt.attach_app(Box::new(DioxusRuntimeApp::new(DioxusSurface::new(
            sid,
            unmount_observer_view,
        ))))
        .expect("attach surface");
        rt.tick(0.016).expect("initial tick");
        assert_eq!(UNMOUNT_ATOM.subscriber_count(), before + 1);
    }

    assert_eq!(
        UNMOUNT_ATOM.subscriber_count(),
        before,
        "dropping a surface must unsubscribe its SharedAtom bridge"
    );
    let wakes_after_drop = wakes.load(Ordering::Acquire);
    UNMOUNT_ATOM.set(777);
    assert_eq!(
        wakes.load(Ordering::Acquire),
        wakes_after_drop,
        "dropped surface must receive zero wakes after unmount"
    );
}

struct DemoMultiSurfaceApp;

impl DioxusMultiSurfaceApp for DemoMultiSurfaceApp {
    fn mount_surface(ctx: SurfaceMountCtx) -> Element {
        let key = ctx.surface_key().to_owned();
        let props_len = ctx.initial_props().len();
        rsx! {
            text { "{key}:{props_len}" }
        }
    }
}

#[test]
fn multi_surface_app_routes_surface_keys_and_initial_props() {
    let sid_ctrl = SurfaceId::new(1, 0);
    let mut rt_ctrl = make_runtime(sid_ctrl);
    rt_ctrl
        .attach_app(Box::new(create_multi_surface_runtime_app::<
            DemoMultiSurfaceApp,
        >(sid_ctrl, "controller", Vec::new())))
        .expect("attach controller");
    rt_ctrl.tick(0.016).expect("tick controller");
    assert_eq!(read_text_slab(&rt_ctrl), "controller:0");

    let sid_pop = SurfaceId::new(2, 0);
    let mut rt_pop = make_runtime(sid_pop);
    rt_pop
        .attach_app(Box::new(create_multi_surface_runtime_app::<
            DemoMultiSurfaceApp,
        >(sid_pop, "popover", vec![1, 2, 3])))
        .expect("attach popover");
    rt_pop.tick(0.016).expect("tick popover");
    assert_eq!(read_text_slab(&rt_pop), "popover:3");

    assert_eq!(SURFACE_KEY_PROP, "surface_key");
    assert_eq!(INITIAL_PROPS_PROP, "initial_props");
    let mut nv_app = DioxusMultiSurfaceNvApp::<DemoMultiSurfaceApp>::create(SurfaceId::new(3, 0));
    let props = [
        nativeview_abi::NvMapEntry::new(SURFACE_KEY_PROP, nativeview_abi::NvValue::from_str("settings")),
        nativeview_abi::NvMapEntry::new(INITIAL_PROPS_PROP, nativeview_abi::NvValue::from_bytes(&[9, 8])),
    ];
    // SAFETY: `props` outlives `props_ref`.
    let props_ref = unsafe { nativeview_abi::NvPropsRef::from_slice(&props) };
    assert!(nv_app.set_props(props_ref));
    let nv02_bytes = nv_app.render(nativeview_abi::FrameId(1));
    assert!(!nv02_bytes.is_empty());
    let mut rt_check = make_runtime(SurfaceId::new(3, 0));
    rt_check.submit_nv02(nv02_bytes).expect("submit nv02");
    rt_check.tick(0.016).expect("tick check");
    assert_eq!(read_text_slab(&rt_check), "settings:2");
}

static CABI_SHARED_VALUE: SharedAtom<u32> = SharedAtom::new(|| 1);

struct CAbiSharedMultiApp;

impl DioxusMultiSurfaceApp for CAbiSharedMultiApp {
    fn mount_surface(ctx: SurfaceMountCtx) -> Element {
        let key = ctx.surface_key().to_owned();
        let props_len = ctx.initial_props().len();
        let shared = use_shared_atom(&CABI_SHARED_VALUE);
        let val = shared.get();
        rsx! {
            text { "{key}:{props_len}|v={val}" }
        }
    }
}

type ExportedCAbiSharedMultiApp = DioxusMultiSurfaceNvApp<CAbiSharedMultiApp>;
nativeview_engine::export_nv_app!(
    ExportedCAbiSharedMultiApp,
    symbol = test_cabi_shared_multi_get_interface
);

unsafe extern "C" {
    fn test_cabi_shared_multi_get_interface(
        interface_id: nativeview_abi::InterfaceId,
    ) -> *const std::ffi::c_void;
}

#[test]
fn shared_atom_live_across_cabi_app_adapter_multi_surface_module() {
    CABI_SHARED_VALUE.set(1);
    let module = nv_runtime::RuntimeModule::from_get_interface(test_cabi_shared_multi_get_interface);

    let wakes_s2 = Arc::new(AtomicUsize::new(0));
    let mut rt1 = make_runtime(SurfaceId::new(301, 0));
    let mut rt2 = make_runtime(SurfaceId::new(302, 0));
    {
        let wakes = wakes_s2.clone();
        rt2.wake_bridge().set_sink(Arc::new(move || {
            wakes.fetch_add(1, Ordering::AcqRel);
        }));
    }

    module
        .attach_surface(&rt1, "popover", &[1])
        .expect("attach surface 1");
    module
        .attach_surface(&rt2, "settings", &[9, 8])
        .expect("attach surface 2");

    rt1.tick(0.016).expect("tick 1 initial");
    rt2.tick(0.016).expect("tick 2 initial");
    assert_eq!(read_text_slab(&rt1), "popover:1|v=1");
    assert_eq!(read_text_slab(&rt2), "settings:2|v=1");

    let wakes_before = wakes_s2.load(Ordering::Acquire);
    CABI_SHARED_VALUE.set(77);
    assert!(
        wakes_s2.load(Ordering::Acquire) > wakes_before,
        "CAbiAppAdapter surface must wake via NvHostCallbacks::METHOD_WINDOW_REQUEST_FRAME"
    );

    assert!(rt1.tick(0.016).expect("tick 1 updated"));
    assert!(rt2.tick(0.016).expect("tick 2 updated"));
    assert_eq!(read_text_slab(&rt1), "popover:1|v=77");
    assert_eq!(read_text_slab(&rt2), "settings:2|v=77");
}

static SIBLING_ATOM: SharedAtom<u32> = SharedAtom::new(|| 5);
static SIBLING_TRIGGER: SharedAtom<u32> = SharedAtom::new(|| 0);

#[component]
fn SiblingWriter(target_val: u32) -> Element {
    let atom = use_shared_atom(&SIBLING_ATOM);
    let current = atom.get();
    if target_val != 0 && current != target_val {
        atom.set(target_val);
    }
    let after = atom.get();
    rsx! { text { "A={after}" } }
}

#[component]
fn SiblingReader() -> Element {
    let atom = use_shared_atom(&SIBLING_ATOM);
    let current = atom.get();
    rsx! { text { "B={current}" } }
}

fn sibling_sync_root() -> Element {
    let trigger = use_shared_atom(&SIBLING_TRIGGER);
    let target = trigger.get();
    rsx! {
        SiblingWriter { target_val: target }
        SiblingReader {}
    }
}

#[test]
fn shared_atom_deduplicates_signal_and_keeps_siblings_in_sync() {
    SIBLING_ATOM.set(5);
    SIBLING_TRIGGER.set(0);
    let sid = SurfaceId::new(401, 0);
    let mut rt = make_runtime(sid);
    let surface = DioxusSurface::new(sid, sibling_sync_root);
    let bridge = surface.shared_atoms().clone();
    rt.attach_app(Box::new(DioxusRuntimeApp::new(surface)))
        .expect("attach sibling surface");

    rt.tick(0.016).expect("initial tick");
    assert_eq!(read_text_slab(&rt).replace('\0', ""), "A=5B=5");
    // Two sibling components on the same surface share ONE deduplicated BridgeSlot for SIBLING_ATOM.
    assert_eq!(bridge.active_slot_count(), 2); // SIBLING_TRIGGER + SIBLING_ATOM (deduplicated)
    assert_eq!(SIBLING_ATOM.subscriber_count(), 1);

    // Trigger SiblingWriter to call `handle.set(88)` -> SiblingReader on the same surface MUST sync!
    SIBLING_TRIGGER.set(88);
    rt.tick(0.016).expect("update tick");
    rt.tick(0.016).expect("settle tick");
    assert_eq!(read_text_slab(&rt).replace('\0', ""), "A=88B=88");
}

static LEAK_CHECK_ATOM: SharedAtom<u32> = SharedAtom::new(|| 1);
static SHOW_CHILD: SharedAtom<bool> = SharedAtom::new(|| true);

#[component]
fn EphemeralSubscriber() -> Element {
    let atom = use_shared_atom(&LEAK_CHECK_ATOM);
    let v = atom.get();
    rsx! { text { "{v}" } }
}

fn mount_unmount_root() -> Element {
    let show = use_shared_atom(&SHOW_CHILD).get();
    if show {
        rsx! { EphemeralSubscriber {} }
    } else {
        rsx! { text { "off" } }
    }
}

#[test]
fn repeated_mount_unmount_frees_root_scope_signal_slots_without_leak() {
    LEAK_CHECK_ATOM.set(1);
    SHOW_CHILD.set(false);
    let sid = SurfaceId::new(402, 0);
    let mut rt = make_runtime(sid);
    let surface = DioxusSurface::new(sid, mount_unmount_root);
    let bridge = surface.shared_atoms().clone();
    rt.attach_app(Box::new(DioxusRuntimeApp::new(surface)))
        .expect("attach mount/unmount surface");

    rt.tick(0.016).expect("tick 0");
    assert_eq!(read_text_slab(&rt), "off");
    assert_eq!(LEAK_CHECK_ATOM.subscriber_count(), 0);
    assert_eq!(bridge.active_slot_count(), 1); // Only SHOW_CHILD

    for i in 1..=200u32 {
        LEAK_CHECK_ATOM.set(i);
        SHOW_CHILD.set(true);
        rt.tick(0.016).expect("mount tick");
        assert_eq!(LEAK_CHECK_ATOM.subscriber_count(), 1);
        assert_eq!(bridge.active_slot_count(), 2);

        SHOW_CHILD.set(false);
        rt.tick(0.016).expect("unmount tick");
        assert_eq!(LEAK_CHECK_ATOM.subscriber_count(), 0);
        assert_eq!(bridge.active_slot_count(), 1);
    }
    assert_eq!(read_text_slab(&rt), "off");
}

struct ReentrantDropGuard(u32);

static REENTRANT_DROP_ATOM: SharedAtom<ReentrantDropGuard> =
    SharedAtom::new(|| ReentrantDropGuard(0));

impl Drop for ReentrantDropGuard {
    fn drop(&mut self) {
        if self.0 == 1 {
            // Re-entering `read()` inside `T::drop` would deadlock if `set()` held the write guard!
            assert_eq!(REENTRANT_DROP_ATOM.read().0, 2);
        }
    }
}

#[test]
fn shared_atom_set_drops_old_value_outside_write_lock() {
    REENTRANT_DROP_ATOM.set(ReentrantDropGuard(1));
    REENTRANT_DROP_ATOM.set(ReentrantDropGuard(2));
    assert_eq!(REENTRANT_DROP_ATOM.read().0, 2);
}
