use nativeview_map::*;
use std::time::Duration;

#[test]
fn replacing_a_move_uses_the_current_pose_and_shortest_arc() {
    let start = MapCamera {
        center_lon: 179.,
        bearing_deg: 350.,
        ..Default::default()
    };
    let end = MapCamera {
        center_lon: -179.,
        bearing_deg: 10.,
        ..start
    };
    let mut motion = CameraMotion::new(start).unwrap();
    let half = Duration::from_millis(500);
    motion.move_to(end, Duration::ZERO, half + half).unwrap();
    let mid = motion.sample(half);
    assert!((mid.center_lon.abs() - 180.).abs() < 1e-8);
    assert!(mid.bearing_deg.abs() < 1e-8);
    motion.move_to(start, half, half).unwrap();
    assert_eq!(motion.sample(half), mid);
    assert_eq!(motion.sample(half + half), start);
    motion.move_to(end, half + half, Duration::ZERO).unwrap();
    assert_eq!(motion.sample(half + half), end);
    assert!(
        motion
            .move_to(
                MapCamera {
                    zoom: f64::NAN,
                    ..start
                },
                half,
                half
            )
            .is_err()
    );
    assert_eq!(motion.sample(half + half), end);
}

#[test]
fn hand_movement_interrupts_a_camera_move() {
    let mut motion = CameraMotion::new(MapCamera::default()).unwrap();
    let target = MapCamera {
        zoom: 15.,
        ..Default::default()
    };
    motion
        .move_to(target, Duration::ZERO, Duration::from_secs(2))
        .unwrap();
    let current = motion.interrupt(Duration::from_secs(1));
    assert!((current.zoom - 8.5).abs() < 1e-10);
    assert_eq!(current, motion.sample(Duration::from_secs(10)));
}
