//! Lifecycle, pre-mount hydration, keyed-remount generation safety, non-subscribing `peek()`,
//! and pre-mount `restore_state` -> `snapshot_state` tests for [`SignalRegistryHandle`] and
//! [`use_register_signal`].

#![cfg(not(target_arch = "wasm32"))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dioxus_core::Element;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{
    DioxusAppSpec, DioxusRuntimeApp, DioxusSurface, DioxusSurfaceApp, SignalTableSnapshot,
    SignalValue,
};
use nativeview_engine::{RuntimeApp, Viewport};
use nv_runtime::{CAbiAppAdapter, RuntimeBuilder, SceneReadGuard};

fn read_text_slab(guard: &SceneReadGuard<'_>) -> String {
    let view = guard.view();
    assert!(!view.text_slab.is_null());
    // SAFETY: `guard` holds the scene reader lock for `text_slab_len` bytes.
    let bytes =
        unsafe { std::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    std::str::from_utf8(bytes).expect("UTF-8 text slab").to_owned()
}

fn new_runtime() -> nv_runtime::SurfaceRuntime {
    RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 2.0,
        })
        .build()
}

#[derive(Clone)]
struct SignalHydrationCtrl {
    show_child: Signal<bool>,
    show_late: Signal<bool>,
}

#[component]
fn PersistedChild() -> Element {
    let route = use_signal(|| "/home".to_owned());
    use_register_signal("Router", "route", route);
    let r = route.read().clone();
    rsx! { text { "route={r}" } }
}

#[component]
fn LateChild() -> Element {
    let stale_check = use_signal(|| "default-late".to_owned());
    use_register_signal("Legacy", "stale", stale_check);
    let val = stale_check.read().clone();
    rsx! { text { "late={val}" } }
}

struct CabiPersistedSpec;
impl DioxusAppSpec for CabiPersistedSpec {
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface {
        DioxusSurface::new(surface_id, || {
            rsx! {
                view {
                    nv_style: TypedStyle::col().width_px(320.0).height_px(80.0),
                    PersistedChild {}
                }
            }
        })
    }
}

type CabiPersistedApp = DioxusSurfaceApp<CabiPersistedSpec>;
nativeview_engine::export_nv_app!(
    CabiPersistedApp,
    symbol = nv_dioxus_test_persisted_cabi_get_interface
);

unsafe extern "C" {
    fn nv_dioxus_test_persisted_cabi_get_interface(
        interface_id: nativeview_abi::InterfaceId,
    ) -> *const c_void;
}

fn persisted_router_app() -> Element {
    let ctrl = consume_context::<SignalHydrationCtrl>();
    let show = *ctrl.show_child.read();
    let show_late = *ctrl.show_late.read();
    rsx! {
        view {
            nv_style: TypedStyle::col().width_px(320.0).height_px(100.0),
            if show {
                PersistedChild {}
            }
            if show_late {
                LateChild {}
            }
        }
    }
}

#[test]
fn root_signal_registry_hydrates_pre_mount_slots_clears_after_mount_and_unregisters_on_drop() {
    let mut snap_table = SignalTableSnapshot::new(1);
    snap_table.set_named("Router", "route", SignalValue::Str("/orders/42".to_owned()));
    snap_table.set_named(
        "Legacy",
        "stale",
        SignalValue::Str("should-not-hydrate-later".to_owned()),
    );
    let snap_bytes = snap_table.encode().expect("encode snapshot");

    let mut surface = DioxusSurface::new(SurfaceId::ROOT, persisted_router_app);
    let ctrl = surface.in_root_scope(|| {
        let c = SignalHydrationCtrl {
            show_child: Signal::new_in_scope(true, dioxus_core::ScopeId::ROOT),
            show_late: Signal::new_in_scope(false, dioxus_core::ScopeId::ROOT),
        };
        dioxus_core::provide_context(c.clone());
        c
    });

    // Hydrate BEFORE tick-0 mount (`restore_state` timing on native shells):
    let mut app = DioxusRuntimeApp::new(surface);
    app.restore_state(&snap_bytes)
        .expect("pre-mount restore_state");
    assert!(
        app.surface().signal_registry().has_pending_hydration(),
        "unmounted slots must stay cached in pending_hydration until mount"
    );

    let mut rt = new_runtime();
    rt.attach_app(Box::new(app)).expect("attach persisted app");
    assert!(rt.tick(1.0 / 60.0).expect("tick 0 mount"));
    {
        let g = rt.acquire_scene().expect("acquire hydrated tick 0");
        let text = read_text_slab(&g);
        assert!(
            text.contains("route=/orders/42"),
            "component mounted on tick 0 must hydrate immediately from pre-mount snapshot: `{text}`"
        );
    }

    let roundtrip = rt.snapshot_state().expect("snapshot_state");
    let decoded = SignalTableSnapshot::decode(roundtrip).expect("decode roundtrip");
    assert_eq!(
        decoded.get_named("Router", "route"),
        Some(&SignalValue::Str("/orders/42".to_owned()))
    );

    // Mounting `LateChild` AFTER initial mount must NOT hydrate from stale cleared pending_hydration,
    // and unmounting `PersistedChild` must unregister cleanly so `snapshot_state` never touches a dead Signal.
    let mut surface2 = DioxusSurface::new(SurfaceId::ROOT, persisted_router_app);
    let mut ctrl2 = surface2.in_root_scope(|| {
        let c = SignalHydrationCtrl {
            show_child: Signal::new_in_scope(true, dioxus_core::ScopeId::ROOT),
            show_late: Signal::new_in_scope(false, dioxus_core::ScopeId::ROOT),
        };
        dioxus_core::provide_context(c.clone());
        c
    });
    surface2
        .hydrate_signals(&snap_bytes)
        .expect("pre-mount hydrate");
    surface2.reconcile(FrameId(1));
    assert!(
        !surface2.signal_registry().has_pending_hydration(),
        "pending_hydration must clear after initial reconcile completes"
    );
    assert_eq!(surface2.signal_registry().len(), 1);

    surface2.in_root_scope(|| {
        ctrl2.show_child.set(false);
        ctrl2.show_late.set(true);
    });
    surface2.reconcile(FrameId(2));
    assert_eq!(surface2.signal_registry().len(), 1);
    let snap2 = surface2
        .snapshot_signals()
        .expect("snapshot after unmount/mount");
    let dec2 = SignalTableSnapshot::decode(&snap2).expect("decode snap2");
    assert!(
        dec2.get_named("Router", "route").is_none(),
        "unmounted PersistedChild must have unregistered on use_drop"
    );
    assert_eq!(
        dec2.get_named("Legacy", "stale"),
        Some(&SignalValue::Str("default-late".to_owned())),
        "LateChild mounted after tick 0 must keep its fresh default"
    );

    // Also verify `CAbiAppAdapter` (`DioxusSurfaceApp`) pre-mount `restore_state` + `snapshot_state`!
    let mut rt_cabi = new_runtime();
    // SAFETY: Exported by `export_nv_app!`.
    let cabi = unsafe {
        CAbiAppAdapter::from_get_interface(
            nv_dioxus_test_persisted_cabi_get_interface,
            SurfaceId::ROOT,
        )
    }
    .expect("cabi persisted adapter");
    rt_cabi
        .attach_app(Box::new(cabi))
        .expect("attach cabi persisted");
    rt_cabi
        .restore_state(&snap_bytes)
        .expect("cabi pre-mount restore_state");
    assert!(rt_cabi.tick(1.0 / 60.0).expect("cabi persisted tick 0"));
    {
        let g = rt_cabi.acquire_scene().expect("cabi persisted acquire");
        let text = read_text_slab(&g);
        assert!(
            text.contains("route=/orders/42"),
            "CAbiAppAdapter must hydrate pre-mount signal slot on tick 0: `{text}`"
        );
    }
    let cabi_snap = rt_cabi.snapshot_state().expect("cabi snapshot_state");
    let cabi_dec = SignalTableSnapshot::decode(cabi_snap).expect("decode cabi snap");
    assert_eq!(
        cabi_dec.get_named("Router", "route"),
        Some(&SignalValue::Str("/orders/42".to_owned()))
    );
    let _ = ctrl;
}

/// P1-3 regression: during keyed remount AND conditional branch swap, Dioxus 0.7 mounts the
/// replacement component BEFORE running `use_drop` on the old component. Generation-checked
/// `SignalRegistration` MUST leave the replacement component's slot intact while still
/// unregistering cleanly when the final component unmounts.
#[test]
fn keyed_remount_and_branch_swap_preserve_replacement_signal_registration() {
    #[derive(Clone)]
    struct SwapCtrl {
        mode: Signal<u8>,
        key_id: Signal<u32>,
    }

    #[component]
    fn KeyedRoute(initial: String) -> Element {
        let route = use_signal(move || initial);
        use_register_signal("Router", "route", route);
        let current = route.read().clone();
        rsx! { text { "keyed={current}" } }
    }

    #[component]
    fn AltBranchRoute() -> Element {
        let route = use_signal(|| "/branch-b".to_owned());
        use_register_signal("Router", "route", route);
        let current = route.read().clone();
        rsx! { text { "alt={current}" } }
    }

    fn swap_app() -> Element {
        let ctrl = consume_context::<SwapCtrl>();
        let mode = *ctrl.mode.read();
        let k = *ctrl.key_id.read();
        let initial = format!("/key-{k}");
        rsx! {
            view {
                if mode == 1 {
                    KeyedRoute { key: "{k}", initial }
                } else if mode == 2 {
                    AltBranchRoute {}
                }
            }
        }
    }

    let mut surface = DioxusSurface::new(SurfaceId::ROOT, swap_app);
    let mut ctrl = surface.in_root_scope(|| {
        let c = SwapCtrl {
            mode: Signal::new_in_scope(1u8, dioxus_core::ScopeId::ROOT),
            key_id: Signal::new_in_scope(1u32, dioxus_core::ScopeId::ROOT),
        };
        dioxus_core::provide_context(c.clone());
        c
    });

    // 1. Mount key=1 -> slot holds "/key-1".
    surface.reconcile(FrameId(1));
    let dec1 = SignalTableSnapshot::decode(&surface.snapshot_signals().expect("snap1"))
        .expect("decode1");
    assert_eq!(
        dec1.get_named("Router", "route"),
        Some(&SignalValue::Str("/key-1".to_owned()))
    );

    // 2. Keyed remount (key=1 -> key=2): replacement mounts BEFORE old `use_drop`!
    surface.in_root_scope(|| ctrl.key_id.set(2));
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.signal_registry().len(),
        1,
        "old keyed component drop must NOT erase the new keyed component's slot"
    );
    let dec2 = SignalTableSnapshot::decode(&surface.snapshot_signals().expect("snap2"))
        .expect("decode2");
    assert_eq!(
        dec2.get_named("Router", "route"),
        Some(&SignalValue::Str("/key-2".to_owned()))
    );

    // 3. Branch swap (KeyedRoute -> AltBranchRoute): replacement mounts BEFORE old `use_drop`!
    surface.in_root_scope(|| ctrl.mode.set(2));
    surface.reconcile(FrameId(3));
    assert_eq!(surface.signal_registry().len(), 1);
    let dec3 = SignalTableSnapshot::decode(&surface.snapshot_signals().expect("snap3"))
        .expect("decode3");
    assert_eq!(
        dec3.get_named("Router", "route"),
        Some(&SignalValue::Str("/branch-b".to_owned()))
    );

    // 4. Full unmount -> active registration matches and unregisters cleanly!
    surface.in_root_scope(|| ctrl.mode.set(0));
    surface.reconcile(FrameId(4));
    assert!(surface.signal_registry().is_empty());
}

/// P2-1 regression: `use_register_signal` / `register_signal` reads via `signal.peek().clone()`,
/// so hydrating during mount does NOT subscribe a provider component that never reads the signal.
#[test]
fn use_register_signal_peeks_without_subscribing_hydrating_provider() {
    #[derive(Clone)]
    struct PeekProbe {
        provider_renders: Arc<AtomicUsize>,
        child_renders: Arc<AtomicUsize>,
        captured_sig: Signal<Option<Signal<String>>>,
    }

    #[component]
    fn LeafReader(val: Signal<String>) -> Element {
        let probe = consume_context::<PeekProbe>();
        probe.child_renders.fetch_add(1, Ordering::AcqRel);
        let text = val.read().clone();
        rsx! { text { "leaf={text}" } }
    }

    fn provider_app() -> Element {
        let mut probe = consume_context::<PeekProbe>();
        probe.provider_renders.fetch_add(1, Ordering::AcqRel);
        let state = use_signal(|| "default".to_owned());
        use_register_signal("Provider", "state", state);
        use_hook(move || {
            probe.captured_sig.set(Some(state));
        });
        rsx! {
            view {
                LeafReader { val: state }
            }
        }
    }

    let mut snap = SignalTableSnapshot::new(1);
    snap.set_named("Provider", "state", SignalValue::Str("hydrated".to_owned()));
    let bytes = snap.encode().expect("encode");

    let provider_renders = Arc::new(AtomicUsize::new(0));
    let child_renders = Arc::new(AtomicUsize::new(0));
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, provider_app);
    let probe = surface.in_root_scope(|| {
        let p = PeekProbe {
            provider_renders: Arc::clone(&provider_renders),
            child_renders: Arc::clone(&child_renders),
            captured_sig: Signal::new_in_scope(None, dioxus_core::ScopeId::ROOT),
        };
        dioxus_core::provide_context(p.clone());
        p
    });

    surface.hydrate_signals(&bytes).expect("pre-mount hydrate");
    surface.reconcile(FrameId(1));
    assert_eq!(provider_renders.load(Ordering::Acquire), 1);
    assert_eq!(child_renders.load(Ordering::Acquire), 1);

    // Mutate `state`: child MUST re-render, provider MUST NOT re-render!
    surface.in_root_scope(|| {
        let mut sig = probe.captured_sig.peek().expect("captured signal");
        sig.set("updated".to_owned());
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        child_renders.load(Ordering::Acquire),
        2,
        "child subscribed to state must re-render"
    );
    assert_eq!(
        provider_renders.load(Ordering::Acquire),
        1,
        "hydrating provider must NOT be subscribed via register_signal's baseline capture"
    );
}

/// P2-5 regression: calling `restore_state` followed by `snapshot_state` BEFORE tick-0 mount
/// preserves unconsumed pending hydration entries across both `DioxusRuntimeApp` and
/// `CAbiAppAdapter` (`DioxusSurfaceApp`).
#[test]
fn pre_mount_restore_then_snapshot_before_tick0_preserves_restored_state() {
    let mut snap = SignalTableSnapshot::new(3);
    snap.set_named("Router", "route", SignalValue::Str("/checkout/99".to_owned()));
    let snap_bytes = snap.encode().expect("encode");

    // 1) DioxusRuntimeApp: restore -> snapshot BEFORE tick 0 -> restore onto fresh runtime -> tick 0
    let mut rt1 = new_runtime();
    let surface1 = DioxusSurface::new(SurfaceId::ROOT, || {
        rsx! {
            view {
                nv_style: TypedStyle::col().width_px(320.0).height_px(80.0),
                PersistedChild {}
            }
        }
    });
    rt1.attach_app(Box::new(DioxusRuntimeApp::new(surface1)))
        .expect("attach rt1");
    rt1.restore_state(&snap_bytes)
        .expect("rt1 pre-mount restore");
    let preserved = rt1
        .snapshot_state()
        .expect("rt1 pre-mount snapshot")
        .to_vec();
    assert!(
        !preserved.is_empty(),
        "pre-mount snapshot_state must preserve unconsumed pending hydration"
    );
    let dec = SignalTableSnapshot::decode(&preserved).expect("decode preserved");
    assert_eq!(dec.schema_version(), 3);
    assert_eq!(
        dec.get_named("Router", "route"),
        Some(&SignalValue::Str("/checkout/99".to_owned()))
    );

    // 2) CAbiAppAdapter (`DioxusSurfaceApp`): restore -> snapshot BEFORE tick 0 -> fresh CAbiAppAdapter
    let mut rt_cabi1 = new_runtime();
    // SAFETY: Exported by `export_nv_app!`.
    let cabi1 = unsafe {
        CAbiAppAdapter::from_get_interface(
            nv_dioxus_test_persisted_cabi_get_interface,
            SurfaceId::ROOT,
        )
    }
    .expect("cabi1");
    rt_cabi1.attach_app(Box::new(cabi1)).expect("attach cabi1");
    rt_cabi1
        .restore_state(&snap_bytes)
        .expect("cabi1 pre-mount restore");
    let cabi_preserved = rt_cabi1
        .snapshot_state()
        .expect("cabi1 pre-mount snapshot")
        .to_vec();
    assert!(!cabi_preserved.is_empty());

    // Restore `cabi_preserved` onto a brand-new runtime and mount tick 0!
    let mut rt_cabi2 = new_runtime();
    // SAFETY: Exported by `export_nv_app!`.
    let cabi2 = unsafe {
        CAbiAppAdapter::from_get_interface(
            nv_dioxus_test_persisted_cabi_get_interface,
            SurfaceId::ROOT,
        )
    }
    .expect("cabi2");
    rt_cabi2.attach_app(Box::new(cabi2)).expect("attach cabi2");
    rt_cabi2
        .restore_state(&cabi_preserved)
        .expect("cabi2 restore");
    assert!(rt_cabi2.tick(1.0 / 60.0).expect("cabi2 tick 0"));
    let g = rt_cabi2.acquire_scene().expect("cabi2 acquire");
    let text = read_text_slab(&g);
    assert!(
        text.contains("route=/checkout/99"),
        "pre-mount preserved snapshot must hydrate a fresh CAbiAppAdapter on tick 0: `{text}`"
    );
}
