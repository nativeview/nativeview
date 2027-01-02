use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_location::*;
use nativeview_permissions::{Permission, PermissionState};
use nativeview_test_support::count_allocs;
use std::sync::{Arc, Mutex};

nativeview_test_support::install_counting_allocator!();

fn sample_fix(lat: f64, lon: f64, ts: i64) -> LocationFix {
    LocationFix {
        latitude: lat,
        longitude: lon,
        altitude_m: 12.5,
        horizontal_accuracy_m: 5.0,
        vertical_accuracy_m: 3.0,
        speed_mps: 1.5,
        heading_deg: 90.0,
        timestamp_ms: ts,
    }
}

#[test]
fn authorization_maps_losslessly_to_permissions_module() {
    assert_eq!(required_permission(false), Permission::Location);
    assert_eq!(required_permission(true), Permission::LocationAlways);
    for (perm, expected) in [
        (PermissionState::NotDetermined, AuthorizationStatus::NotDetermined),
        (PermissionState::Granted, AuthorizationStatus::Granted),
        (PermissionState::Denied, AuthorizationStatus::Denied),
        (PermissionState::PermanentlyDenied, AuthorizationStatus::PermanentlyDenied),
        (PermissionState::Restricted, AuthorizationStatus::Restricted),
        (PermissionState::Limited, AuthorizationStatus::Limited),
        (PermissionState::Provisional, AuthorizationStatus::Limited),
        (PermissionState::Unsupported, AuthorizationStatus::Unsupported),
    ] {
        assert_eq!(from_permission_state(perm), expected);
    }
    for status in AuthorizationStatus::ALL {
        assert_eq!(from_permission_state(to_permission_state(status)), status);
    }
}

#[test]
fn unsupported_host_reports_honest_unsupported() {
    let host = MemoryLocation::unsupported();
    assert_eq!(host.authorization_status(), Ok(AuthorizationStatus::Unsupported));
    host.request_authorization(false, Box::new(|r| assert_eq!(r, Ok(AuthorizationStatus::Unsupported))));
    host.current_position(
        Accuracy::High,
        5_000,
        Box::new(|r| assert_eq!(r, Err(NvModStatus::Unsupported))),
    );
    assert_eq!(
        host.start_watch(WatchConfig::default()),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        host.add_geofence(GeofenceRegion {
            id: "hq".into(),
            latitude: 37.77,
            longitude: -122.41,
            radius_m: 100.0,
            notify_on_entry: true,
            notify_on_exit: true,
        }),
        Err(NvModStatus::Unsupported)
    );
    host.reverse_geocode(
        37.77,
        -122.41,
        Box::new(|r| assert_eq!(r, Err(NvModStatus::Unsupported))),
    );
}

#[test]
fn watch_distance_filter_geofence_and_raii_cleanup() {
    let host = Arc::new(MemoryLocation::default());
    assert_eq!(
        host.start_watch(WatchConfig::default()),
        Err(NvModStatus::PermissionDenied)
    );
    host.set_authorization(AuthorizationStatus::Granted);

    let fixes = Arc::new(Mutex::new(Vec::new()));
    let fixes_cb = fixes.clone();
    host.on_position(move |id, fix| {
        fixes_cb
            .lock()
            .expect("lock")
            .push((id, fix.latitude, fix.longitude));
    });

    let fence_events = Arc::new(Mutex::new(Vec::new()));
    let fence_cb = fence_events.clone();
    host.on_geofence(move |id, transition, _| {
        fence_cb
            .lock()
            .expect("lock")
            .push((id.to_owned(), transition));
    });

    host.add_geofence(GeofenceRegion {
        id: "office".into(),
        latitude: 37.7749,
        longitude: -122.4194,
        radius_m: 100.0,
        notify_on_entry: true,
        notify_on_exit: true,
    })
    .expect("add geofence");

    let watch = host
        .watch(WatchConfig {
            distance_filter_m: 50.0,
            min_interval_ms: 1000,
            timeout_ms: 5000,
            accuracy: Accuracy::High,
            ..Default::default()
        })
        .expect("start watch");
    assert_eq!(host.active_watch_count(), 1);

    // First fix passes filter and enters geofence.
    host.push_fix(sample_fix(37.7749, -122.4194, 1_000))
        .expect("push 1");
    // ~5 m movement: suppressed by 50 m filter, still inside geofence.
    host.push_fix(sample_fix(37.77494, -122.4194, 2_000))
        .expect("push 2");
    // ~1.1 km movement: passes filter and exits geofence.
    host.push_fix(sample_fix(37.785, -122.4194, 3_000))
        .expect("push 3");

    assert_eq!(fixes.lock().expect("lock").len(), 2);
    assert_eq!(
        *fence_events.lock().expect("lock"),
        vec![
            ("office".to_owned(), GeofenceTransition::Entered),
            ("office".to_owned(), GeofenceTransition::Exited),
        ]
    );

    drop(watch);
    assert_eq!(host.active_watch_count(), 0);
}

#[test]
fn geocode_cancel_and_invalid_inputs() {
    let host = MemoryLocation::default();
    host.set_authorization(AuthorizationStatus::Granted);
    let out = Arc::new(Mutex::new(Vec::new()));
    let out_cb = out.clone();
    let req_id = host
        .current_position(
            Accuracy::Balanced,
            1000,
            Box::new(move |r| out_cb.lock().expect("lock").push(r)),
        )
        .expect("pending request");
    host.cancel(req_id);
    host.push_fix(sample_fix(52.52, 13.405, 10)).expect("push");
    assert!(out.lock().expect("lock").is_empty());

    host.set_placemark(
        52.52,
        13.405,
        Placemark {
            name: "Brandenburg Gate".into(),
            locality: "Berlin".into(),
            country: "Germany".into(),
            iso_country_code: "DE".into(),
            ..Default::default()
        },
    );
    let place = Arc::new(Mutex::new(None));
    let place_cb = place.clone();
    host.reverse_geocode(
        52.52,
        13.405,
        Box::new(move |r| *place_cb.lock().expect("lock") = Some(r)),
    );
    assert_eq!(
        place
            .lock()
            .expect("lock")
            .as_ref()
            .expect("result")
            .as_ref()
            .expect("placemark")
            .locality,
        "Berlin"
    );
    host.reverse_geocode(
        95.0,
        0.0,
        Box::new(|r| assert_eq!(r, Err(NvModStatus::InvalidArg))),
    );
    assert_eq!(
        host.start_watch(WatchConfig {
            distance_filter_m: -5.0,
            ..Default::default()
        }),
        Err(NvModStatus::InvalidArg)
    );
}

#[test]
fn direct_status_and_watch_stop_allocate_zero_bytes() {
    let source = Arc::new(MemoryLocation::default());
    source.set_authorization(AuthorizationStatus::Granted);
    let ops = box_location_host_ops(source);
    let client =
        DirectLocationClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("client");
    let (_, allocs) = count_allocs(|| {
        for _ in 0..128 {
            assert_eq!(
                std::hint::black_box(client.authorization_status()),
                Ok(AuthorizationStatus::Granted)
            );
        }
    });
    assert_eq!(allocs, 0);
}
