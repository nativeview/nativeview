use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nve_abi::{HostServiceId, SurfaceId, SurfaceToken, NVE_DIRECT_EVENT_FLAG_RETAINED};

use super::{DirectDrainScratch, DirectEventHub, DirectSurfaceQueue, MAX_QUEUED_EVENTS};
use crate::app::{AppFrame, RuntimeApp};
use crate::wake::WakeBridge;

struct EventCollector(Vec<(u32, Vec<u8>)>);
impl RuntimeApp for EventCollector {
    fn render_frame(&mut self, _: nve_abi::FrameId) -> AppFrame<'_> {
        AppFrame::Clean
    }
    fn dispatch_events(&mut self, _: nve_abi::ValidatedEvents<'_>) -> bool {
        false
    }
    fn dispatch_direct_event(&mut self, _: HostServiceId, event_id: u32, _: u32, payload: &[u8]) -> bool {
        self.0.push((event_id, payload.to_vec()));
        true
    }
}

#[test]
fn surface_scoped_retained_events_do_not_leak_across_surfaces() {
    let hub = DirectEventHub::new();
    let svc = HostServiceId(0x10AA_0001);
    let tok_a = SurfaceToken::new(SurfaceId::new(2, 1), 10);
    let tok_b = SurfaceToken::new(SurfaceId::new(3, 1), 11);

    // Broadcast retained event + Surface-A-scoped retained event.
    hub.emit(SurfaceToken::NULL, svc, 1, NVE_DIRECT_EVENT_FLAG_RETAINED, b"global");
    hub.emit(tok_a, svc, 2, NVE_DIRECT_EVENT_FLAG_RETAINED, b"only-a");

    let qa = Arc::new(DirectSurfaceQueue::new(Arc::new(WakeBridge::new())));
    let qb = Arc::new(DirectSurfaceQueue::new(Arc::new(WakeBridge::new())));
    assert_eq!(hub.register_surface_and_seed_retained(tok_a, Arc::clone(&qa)), 2);
    assert_eq!(hub.register_surface_and_seed_retained(tok_b, Arc::clone(&qb)), 1);

    let mut scratch = DirectDrainScratch::default();
    let mut ca = EventCollector(Vec::new());
    let mut cb = EventCollector(Vec::new());
    let _ = qa.drain_into_app(&mut scratch, &mut ca);
    let _ = qb.drain_into_app(&mut scratch, &mut cb);
    assert_eq!(ca.0, vec![(1, b"global".to_vec()), (2, b"only-a".to_vec())]);
    assert_eq!(cb.0, vec![(1, b"global".to_vec())]);
}

#[test]
fn stale_retained_version_is_dropped_and_queue_stays_bounded() {
    let q = DirectSurfaceQueue::new(Arc::new(WakeBridge::new()));
    let svc = HostServiceId(0x10AA_0002);
    assert!(q.push_event_no_wake(super::DirectEvent {
        service_id: svc,
        event_id: 1,
        flags: NVE_DIRECT_EVENT_FLAG_RETAINED,
        retained_version: 5,
        payload: crate::direct::small_bytes::SmallBytes::from_slice(b"v5"),
    }));
    assert!(!q.push_event_no_wake(super::DirectEvent {
        service_id: svc,
        event_id: 1,
        flags: NVE_DIRECT_EVENT_FLAG_RETAINED,
        retained_version: 4,
        payload: crate::direct::small_bytes::SmallBytes::from_slice(b"v4-stale"),
    }));
    // Flood with non-retained events beyond MAX_QUEUED_EVENTS -> bounded & retained preserved.
    for i in 0..(MAX_QUEUED_EVENTS + 32) {
        q.push_event_no_wake(super::DirectEvent {
            service_id: svc,
            event_id: 9,
            flags: 0,
            retained_version: 0,
            payload: crate::direct::small_bytes::SmallBytes::from_slice(&(i as u32).to_le_bytes()),
        });
    }
    assert!(q.dropped_events() >= 32);
}

#[test]
fn observer_replays_retained_snapshots_and_receives_live_events_until_removed() {
    let hub = DirectEventHub::new();
    let svc = HostServiceId(0x10AA_0003);
    hub.emit(SurfaceToken::NULL, svc, 1, NVE_DIRECT_EVENT_FLAG_RETAINED, b"initial");

    let seen = Arc::new(AtomicUsize::new(0));
    let seen_cb = Arc::clone(&seen);
    let obs_id = hub.add_observer_and_replay_retained(Arc::new(move |_t, s, ev, _f, p| {
        assert_eq!(s, svc);
        assert!(ev == 1 || ev == 2);
        assert!(!p.is_empty());
        seen_cb.fetch_add(1, Ordering::Relaxed);
    }));
    assert_eq!(seen.load(Ordering::Relaxed), 1);

    hub.emit(SurfaceToken::NULL, svc, 2, 0, b"live");
    assert_eq!(seen.load(Ordering::Relaxed), 2);

    assert!(hub.remove_observer(obs_id));
    assert!(!hub.remove_observer(obs_id));
    hub.emit(SurfaceToken::NULL, svc, 2, 0, b"after-remove");
    assert_eq!(seen.load(Ordering::Relaxed), 2);
}
