//! Swipes: decided on release from velocity, travel, direction and duration; a vertical flick
//! inside the list stays a scroll.

use nativeview_gestures::{GestureEvent, SwipeConfig, SwipeDirection, SwipeEvent};

use super::fixture::{Down, Fx, P, Up};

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
