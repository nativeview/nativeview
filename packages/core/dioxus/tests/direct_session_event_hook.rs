//! Tests `use_direct_session_event` dynamic `session_id` switching and zero cross-talk across
//! sibling mounted components sharing the same `(service_id, event_id)`.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use dioxus_core::Element;
use nativeview_abi::{FrameId, HostServiceId, SurfaceId};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{use_direct_session_event, DioxusSurface};

const SVC_CAM: HostServiceId = HostServiceId(0x7300_0019);
const EV_STATE: u32 = 2;

#[derive(Clone)]
struct SessionProbe {
    a_seen: Arc<Mutex<Vec<(u32, u8)>>>,
    b_seen: Arc<Mutex<Vec<(u32, u8)>>>,
    a_sid_handle: Arc<Mutex<Option<OwnerSignal<Option<u32>>>>>,
}

struct OwnerSignal<T: 'static>(Signal<T>);
impl<T: 'static> Clone for OwnerSignal<T> {
    fn clone(&self) -> Self {
        Self(self.0)
    }
}
// SAFETY: Used strictly on the owner thread inside `DioxusSurface::in_root_scope`.
unsafe impl<T: 'static> Send for OwnerSignal<T> {}

fn encode_ev(sid: u32, tag: u8) -> [u8; 5] {
    let b = sid.to_le_bytes();
    [b[0], b[1], b[2], b[3], tag]
}

fn app_root() -> Element {
    let probe = consume_context::<SessionProbe>();
    let a_sid = use_signal(|| None::<u32>);
    {
        let mut slot = probe.a_sid_handle.lock().expect("lock a_sid_handle");
        if slot.is_none() {
            *slot = Some(OwnerSignal(a_sid));
        }
    }

    let cur_a = *a_sid.read();
    let log_a = Arc::clone(&probe.a_seen);
    use_direct_session_event(SVC_CAM, EV_STATE, cur_a, move |bytes| {
        let sid = u32::from_le_bytes(bytes[..4].try_into().expect("4-byte sid"));
        log_a.lock().expect("lock a_seen").push((sid, bytes[4]));
    });

    let log_b = Arc::clone(&probe.b_seen);
    use_direct_session_event(SVC_CAM, EV_STATE, Some(10), move |bytes| {
        let sid = u32::from_le_bytes(bytes[..4].try_into().expect("4-byte sid"));
        log_b.lock().expect("lock b_seen").push((sid, bytes[4]));
    });

    rsx! {
        view {
            text { "a={cur_a:?}" }
        }
    }
}

#[test]
fn use_direct_session_event_filters_dynamically_without_resubscribing_or_crosstalk() {
    let probe = SessionProbe {
        a_seen: Arc::new(Mutex::new(Vec::new())),
        b_seen: Arc::new(Mutex::new(Vec::new())),
        a_sid_handle: Arc::new(Mutex::new(None)),
    };
    let mut surface = DioxusSurface::new_with_context(SurfaceId::ROOT, app_root, probe.clone());
    surface.reconcile(FrameId(1));

    // Initially A is unbound (`None`) and B is bound to `Some(10)`.
    assert!(surface.dispatch_direct_event(SVC_CAM, EV_STATE, 0, &encode_ev(10, 1)));
    assert!(!surface.dispatch_direct_event(SVC_CAM, EV_STATE, 0, &encode_ev(20, 2)));
    assert_eq!(*probe.a_seen.lock().expect("lock a_seen"), Vec::<(u32, u8)>::new());
    assert_eq!(*probe.b_seen.lock().expect("lock b_seen"), vec![(10, 1)]);

    // Switch A dynamically to `Some(10)` and re-render: now both A and B receive session 10,
    // and neither receives session 20.
    let a_sig = probe
        .a_sid_handle
        .lock()
        .expect("lock a_sid_handle")
        .clone()
        .expect("a_sid_handle initialized");
    surface.in_root_scope(|| {
        let mut s = a_sig.0;
        s.set(Some(10));
    });
    surface.reconcile(FrameId(2));

    assert!(surface.dispatch_direct_event(SVC_CAM, EV_STATE, 0, &encode_ev(10, 3)));
    assert!(!surface.dispatch_direct_event(SVC_CAM, EV_STATE, 0, &encode_ev(20, 4)));
    assert_eq!(*probe.a_seen.lock().expect("lock a_seen"), vec![(10, 3)]);
    assert_eq!(*probe.b_seen.lock().expect("lock b_seen"), vec![(10, 1), (10, 3)]);

    // Switch A dynamically to `Some(20)`: zero cross-talk between A (20) and B (10).
    surface.in_root_scope(|| {
        let mut s = a_sig.0;
        s.set(Some(20));
    });
    surface.reconcile(FrameId(3));

    assert!(surface.dispatch_direct_event(SVC_CAM, EV_STATE, 0, &encode_ev(10, 5)));
    assert!(surface.dispatch_direct_event(SVC_CAM, EV_STATE, 0, &encode_ev(20, 6)));
    assert_eq!(*probe.a_seen.lock().expect("lock a_seen"), vec![(10, 3), (20, 6)]);
    assert_eq!(*probe.b_seen.lock().expect("lock b_seen"), vec![(10, 1), (10, 3), (10, 5)]);

    // Unbind A back to `None`: A receives nothing even for session 20.
    surface.in_root_scope(|| {
        let mut s = a_sig.0;
        s.set(None);
    });
    surface.reconcile(FrameId(4));
    assert!(!surface.dispatch_direct_event(SVC_CAM, EV_STATE, 0, &encode_ev(20, 7)));
    assert_eq!(*probe.a_seen.lock().expect("lock a_seen"), vec![(10, 3), (20, 6)]);
}
