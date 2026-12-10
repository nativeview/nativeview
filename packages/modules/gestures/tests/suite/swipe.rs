//! Swipes: decided on release from velocity, travel, direction and duration; a vertical flick
//! inside the list stays a scroll.

use nativeview_gestures::{GestureEvent, SwipeConfig, SwipeDirection, SwipeEvent};

use super::fixture::{Down, Fx, Move, P, Up};

fn swipes(f: &mut Fx) -> Vec<SwipeEvent> {
    f.take()
        .iter()
        .filter_map(|(_, _, e)| {
            if let GestureEvent::Swipe(s) = e {
                Some(*s)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn a_quick_flick_left_is_a_swipe_left() {
    let mut f = Fx::new();
    f.one(f.row, SwipeConfig::new(SwipeDirection::HORIZONTAL));
    f.touch(Down, 1, 0, 250.0, 50.0);
    let end = f.drag(1, 0, [250.0, 50.0], [130.0, 54.0], 6);
    f.touch(Up, 1, end + 4, 125.0, 54.0);
    let s = swipes(&mut f);
    assert_eq!(
        s.iter().map(|s| s.common.phase).collect::<Vec<_>>(),
        [P::Began, P::Active, P::End]
    );
    let end = s[2];
    assert_eq!(end.direction, SwipeDirection::LEFT);
    assert!(
        end.velocity_x < -500.0 && end.velocity_y.abs() < 50.0,
        "{end:?}"
    );
    assert_eq!(f.scroll_y(), 0.0);
}

#[test]
fn slow_short_wrong_way_or_long_swipes_fail() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        SwipeConfig::new(SwipeDirection::RIGHT)
            .max_duration_ms(300)
            .min_distance_dp(40.0),
    );
    let run = |f: &mut Fx, t: u64, to: [f32; 2], steps: u32| {
        f.touch(Down, 1, t, 500.0, 150.0);
        let end = f.drag(1, t, [500.0, 150.0], to, steps);
        f.touch(Up, 1, end + 4, to[0], to[1]);
        swipes(f).iter().map(|s| s.common.phase).collect::<Vec<_>>()
    };
    assert_eq!(
        run(&mut f, 0, [620.0, 150.0], 4),
        [P::Began, P::Active, P::End],
        "fast and far enough"
    );
    assert_eq!(
        run(&mut f, 1_000, [560.0, 150.0], 30),
        [P::Began, P::Failed],
        "too slow (and too long)"
    );
    assert_eq!(
        run(&mut f, 2_000, [530.0, 150.0], 1),
        [P::Began, P::Failed],
        "too short"
    );
    assert_eq!(
        run(&mut f, 3_000, [380.0, 150.0], 4),
        [P::Began, P::Failed],
        "left is not allowed"
    );
    assert_eq!(
        run(&mut f, 4_000, [500.0, 280.0], 4),
        [P::Began, P::Failed],
        "a vertical flick"
    );
}

#[test]
fn a_vertical_flick_in_the_list_scrolls_and_never_swipes() {
    let mut f = Fx::new();
    f.one(f.row, SwipeConfig::new(SwipeDirection::HORIZONTAL));
    f.touch(Down, 1, 0, 150.0, 90.0);
    let end = f.drag(1, 0, [150.0, 90.0], [150.0, 10.0], 4);
    f.touch(Up, 1, end + 4, 150.0, 10.0);
    f.tick(end + 20);
    assert!(f.scroll_y() > 0.0);
    let s = swipes(&mut f);
    assert!(!s.iter().any(|s| s.common.phase == P::End), "{s:?}");
}

#[test]
fn a_swipe_needs_its_minimum_contacts() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        SwipeConfig::new(SwipeDirection::HORIZONTAL).min_pointers(2),
    );
    f.touch(Down, 1, 0, 700.0, 150.0);
    let end = f.drag(1, 0, [700.0, 150.0], [560.0, 150.0], 6);
    f.touch(Up, 1, end + 4, 555.0, 150.0);
    let s = swipes(&mut f);
    assert_eq!(
        s.iter().map(|s| s.common.phase).collect::<Vec<_>>(),
        [P::Began, P::Failed],
        "one finger is not a two-finger swipe"
    );
    f.touch(Down, 1, 200, 700.0, 100.0);
    f.touch(Down, 2, 201, 700.0, 200.0);
    for i in 1..=6u64 {
        let x = 700.0 - i as f32 * 24.0;
        f.touch(Move, 1, 200 + i * 16, x, 100.0);
        f.touch(Move, 2, 201 + i * 16, x, 200.0);
    }
    f.touch(Up, 1, 300, 556.0, 100.0);
    f.touch(Up, 2, 301, 556.0, 200.0);
    let s = swipes(&mut f);
    assert_eq!(
        s.last().map(|s| (s.common.phase, s.direction)),
        Some((P::End, SwipeDirection::LEFT))
    );
}

#[test]
fn a_staggered_release_is_no_flick() {
    let mut f = Fx::new();
    f.one(f.canvas, SwipeConfig::new(SwipeDirection::HORIZONTAL));
    // Two resting fingers lift one after the other: the centroid jumps 100 dp, nobody moved.
    f.touch(Down, 1, 0, 450.0, 150.0);
    f.touch(Down, 2, 2, 650.0, 150.0);
    f.touch(Up, 1, 16, 450.0, 150.0);
    f.touch(Up, 2, 24, 650.0, 150.0);
    let s = swipes(&mut f);
    assert_eq!(
        s.iter().map(|s| s.common.phase).collect::<Vec<_>>(),
        [P::Began, P::Failed]
    );
}

#[test]
fn a_swipe_held_past_its_duration_fails_before_the_release() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        SwipeConfig::new(SwipeDirection::HORIZONTAL).max_duration_ms(200),
    );
    f.touch(Down, 1, 0, 700.0, 150.0);
    f.tick(0);
    f.tick(199);
    assert_eq!(f.phases(f.canvas), [(0, P::Began)]);
    f.tick(200);
    assert_eq!(f.phases(f.canvas), [(0, P::Failed)]);
    assert!(f.scene.gesture_demand(200).is_idle());
}
