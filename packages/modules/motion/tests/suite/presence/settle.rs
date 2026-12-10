//! When a presence exit settles and how the report reaches `Presence`: the exit pose's own
//! channels decide (an entry still running on other channels neither flashes the exited values
//! back nor delays the report), and a hook that reports through a Direct-FFI event sink (the
//! `libnv_motion` setup, where the hook's exit registry is not the app's) still settles
//! `Presence` once the event is dispatched to the surface's `DirectEventBus`.

use core::ffi::c_void;
use std::sync::Mutex;

use nativeview_abi::{HostServiceId, NodeId, NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_app::DirectEventBus;
use nativeview_engine::OVERRIDE_TRANSFORM;
use nativeview_motion::{
    encode_exit_settled, is_exit_pending, read_presence_motion, FadeOut, MotionPreference,
    NodeMotionExt, Presence, PresenceMode, SlideInUp, EXIT_SETTLED_EVENT, EXIT_SETTLED_SERVICE,
};
use nativeview_reactive::{provide_context, Signal};
use nativeview_view::Node;

use super::view::Harness;

type Slot<T> = std::rc::Rc<std::cell::Cell<Option<T>>>;

/// A `Presence::show` card that slides in over 500 ms and fades out over 100 ms.
fn slide_in_fade_out(provide_bus: bool) -> (Harness, Signal<bool>, DirectEventBus) {
    let cap: Slot<(Signal<bool>, DirectEventBus)> = Slot::default();
    let out = std::rc::Rc::clone(&cap);
    let h = Harness::new(MotionPreference::Full, move || {
        let bus = DirectEventBus::new();
        if provide_bus {
            provide_context(bus.clone());
        }
        let on = Signal::new(true);
        cap.set(Some((on, bus)));
        Node::new().child(Presence::show(PresenceMode::Sync, on, || {
            Node::new()
                .entering(SlideInUp::new().duration_ms(500))
                .exiting(FadeOut::new().duration_ms(100))
        }))
    });
    let (on, bus) = out.take().expect("signal");
    (h, on, bus)
}

fn has_transform_override(h: &Harness, node: NodeId) -> bool {
    h.published_entries().iter().any(|ov| ov.node == node && ov.mask & OVERRIDE_TRANSFORM != 0)
}

#[test]
fn exit_settles_on_its_own_channels_while_the_entry_still_slides() {
    let (mut h, on, _) = slide_in_fade_out(false);
    let card = h.items()[0];
    h.tick(1.0 / 60.0);
    h.set(on, false);
    let token = read_presence_motion(h.store(), card).and_then(|p| p.exiting).expect("exiting");
    let mut last = 1.0f32;
    let mut settled_at = None;
    for frame in 1..=20 {
        h.tick(1.0 / 60.0);
        let opacity = h.published_opacity(card).expect("opacity stays overridden while exiting");
        assert!(opacity <= last + 1e-6, "frame {frame}: opacity rose from {last} to {opacity}");
        last = opacity;
        if settled_at.is_none() && !is_exit_pending(token) {
            settled_at = Some(frame);
        }
    }
    assert_eq!(last, 0.0, "the exit pose is held");
    let settled_at = settled_at.expect("exit reported");
    assert!((6..=8).contains(&settled_at), "100 ms exit reported at frame {settled_at}");
    assert!(has_transform_override(&h, card), "the 500 ms entry slide is still running");
    h.reconcile();
    assert!(h.items().is_empty(), "removed while the unrelated entry channel still moves");
}

/// One event an exit sink received: target, service, event id, flags, payload.
type Emitted = (SurfaceToken, HostServiceId, u32, u32, Vec<u8>);

/// Records every event an exit sink receives.
static EMITTED: Mutex<Vec<Emitted>> = Mutex::new(Vec::new());

fn emitted() -> std::sync::MutexGuard<'static, Vec<Emitted>> {
    EMITTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

unsafe extern "C" fn record_emit(
    _ctx: *mut c_void,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    // SAFETY: `NvDirectEventSink::emit_bytes` passes a readable `(ptr, len)` payload.
    let payload = unsafe { core::slice::from_raw_parts(ptr, len) }.to_vec();
    emitted().push((target, service_id, event_id, flags, payload));
    NvModStatus::Ok.as_i32()
}

#[test]
fn exit_reported_through_an_event_sink_settles_presence_via_its_bus() {
    let (mut h, on, bus) = slide_in_fade_out(true);
    h.hook.report_exits_to(NvDirectEventSink { sink_ctx: core::ptr::null_mut(), emit_fn: Some(record_emit) });
    let card = h.items()[0];
    h.set(on, false);
    let token = read_presence_motion(h.store(), card).and_then(|p| p.exiting).expect("exiting");
    for _ in 0..10 {
        h.tick(1.0 / 60.0);
    }
    let payload = encode_exit_settled(token);
    let event = {
        emitted().iter().find(|e| e.4 == payload).cloned().expect("settled exit emitted")
    };
    assert_eq!((event.0, event.1, event.2, event.3), (SurfaceToken::NULL, EXIT_SETTLED_SERVICE, EXIT_SETTLED_EVENT, 0));
    assert!(is_exit_pending(token), "the hook never touched its own registry");
    h.reconcile();
    assert_eq!(h.items(), vec![card], "no report delivered yet");
    // The runtime delivers the hub event to the app surface's bus on its next tick.
    assert!(bus.dispatch(event.1, event.2, event.3, &event.4), "Presence subscribed to the event");
    assert!(!is_exit_pending(token));
    h.reconcile();
    assert!(h.items().is_empty(), "child removed once the event arrived");
}
