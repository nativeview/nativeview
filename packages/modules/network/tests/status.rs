use nativeview_abi::SurfaceToken;
use nativeview_network::*;
use nativeview_test_support::count_allocs;
use std::sync::{Arc, Mutex};
nativeview_test_support::install_counting_allocator!();

#[test]
fn retained_flaps_only_emit_transitions_and_detach_on_drop() {
    let source = MemoryNetwork::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let sub = source.subscribe(move |s| sink.lock().expect("valid test result").push(*s));
    let wifi = NetworkStatus {
        online: true,
        link: InterfaceType::Wifi,
        ..Default::default()
    };
    let offline = NetworkStatus::default();
    for state in [wifi, wifi, offline, wifi] {
        source.update(state);
    }
    drop(sub);
    source.update(offline);
    assert_eq!(
        *seen.lock().expect("valid test result"),
        [offline, wifi, offline, wifi]
    );
}

#[test]
fn retained_observer_can_publish_reentrantly() {
    let source = Arc::new(MemoryNetwork::default());
    let weak = Arc::downgrade(&source);
    let _sub = source.subscribe(move |s| {
        if s.online {
            weak.upgrade()
                .expect("valid test result")
                .update(NetworkStatus::default());
        }
    });
    source.update(NetworkStatus {
        online: true,
        link: InterfaceType::Ethernet,
        ..Default::default()
    });
    assert!(!source.status().expect("valid test result").online);
}

#[test]
fn every_interface_and_flag_round_trips_without_allocating() {
    let source = Arc::new(MemoryNetwork::default());
    let ops = box_network_host_ops(source.clone());
    let client =
        DirectNetworkClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("valid test result");
    use InterfaceType::*;
    for link in [None, Wifi, Cellular, Ethernet, Loopback, Other] {
        for mask in 0..16 {
            let state = NetworkStatus {
                link,
                online: mask & 1 != 0,
                metered: mask & 2 != 0,
                constrained: mask & 4 != 0,
                expensive: mask & 8 != 0,
            };
            source.update(state);
            let (_, count) = count_allocs(|| {
                for _ in 0..128 {
                    assert_eq!(std::hint::black_box(client.status()), Ok(state));
                }
            });
            assert_eq!(count, 0);
        }
    }
}

#[test]
fn transition_delivery_is_allocation_free_after_registration() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let monitor = MemoryNetwork::default();
    let changes = Arc::new(AtomicUsize::new(0));
    let observed = changes.clone();
    let _guard = monitor.subscribe(move |_| {
        observed.fetch_add(1, Ordering::Relaxed);
    });
    let (_, allocations) = count_allocs(|| {
        for online in [true, false, true, false] {
            monitor.update(NetworkStatus {
                online,
                ..Default::default()
            });
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(changes.load(Ordering::Relaxed), 5);
}
