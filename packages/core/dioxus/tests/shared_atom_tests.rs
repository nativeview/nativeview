//! Cross-surface reactive `SharedAtom<T>` + `DioxusMultiSurfaceApp` integration tests
//! (`[INV:cross-surface-reactive-wake]`).

#![cfg(not(target_arch = "wasm32"))]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dioxus_core::Element;
use nve_abi::SurfaceId;
use nve_dioxus::prelude::*;
use nve_dioxus::{
    create_multi_surface_runtime_app, use_shared_atom, DioxusMultiSurfaceApp,
    DioxusMultiSurfaceNveApp, DioxusRuntimeApp, DioxusSurface, SharedAtom, SurfaceMountCtx,
};
use nve_engine::{NveApp, Viewport};
use nve_runtime::{RuntimeBuilder, INITIAL_PROPS_PROP, SURFACE_KEY_PROP};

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

fn read_text_slab(rt: &nve_runtime::SurfaceRuntime) -> String {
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

fn make_runtime(sid: SurfaceId) -> nve_runtime::SurfaceRuntime {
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
    let mut nve_app = DioxusMultiSurfaceNveApp::<DemoMultiSurfaceApp>::create(SurfaceId::new(3, 0));
    let props = [
        nve_abi::NveMapEntry::new(SURFACE_KEY_PROP, nve_abi::NveValue::from_str("settings")),
        nve_abi::NveMapEntry::new(INITIAL_PROPS_PROP, nve_abi::NveValue::from_bytes(&[9, 8])),
    ];
    // SAFETY: `props` outlives `props_ref`.
    let props_ref = unsafe { nve_abi::NvePropsRef::from_slice(&props) };
    assert!(nve_app.set_props(props_ref));
    assert!(!nve_app.render(nve_abi::FrameId(1)).is_empty());
}
