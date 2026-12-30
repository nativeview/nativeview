//! Coalescing on the host must not change the result of a flick.
use super::*;

const GROUPS: [usize; 4] = [1, 2, 4, 16];
const SPEEDS: [u32; 6] = [500, 1000, 1500, 2000, 3000, 4000];

/// 32 one-millisecond samples. Even the fastest flick is short of 35% of 400 dp.
fn samples(
    group: usize,
    speed: u32,
    rtl: bool,
    reverse: u32,
    same_time: bool,
    mut send: impl FnMut(InteractionEvent, f32, u64),
) {
    let x = |dx: f32| if rtl { 396. - dx } else { 4. + dx };
    send(PointerDown, x(0.), 0);
    for i in 1..=32 {
        let us = (i / group * group) as u64 * 1000;
        send(PointerMove, x((i as u32 * speed) as f32 / 1000.), us);
    }
    let end = x((32 * speed) as f32 / 1000. - reverse as f32);
    if reverse > 0 {
        send(PointerMove, end, if same_time { 32_000 } else { 40_000 });
    }
    send(PointerUp, end, 42_000);
}

fn release(group: usize, speed: u32, rtl: bool, reverse: u32, same_time: bool) -> EdgeSwipeOutcome {
    let mut swipe = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
    let mut last = EdgeSwipeOutcome::Ignored;
    samples(group, speed, rtl, reverse, same_time, |kind, x, us| {
        last = match kind {
            PointerDown => swipe.pointer_down(1, x, 200., 400., us, true),
            PointerMove => swipe.pointer_move(1, x, 200., us),
            _ => swipe.pointer_up(1, x, 200., us),
        };
    });
    last
}

#[test]
fn forward_distance_survives_coalescing() {
    for rtl in [false, true] {
        for group in GROUPS {
            for speed in SPEEDS {
                assert_eq!(
                    release(group, speed, rtl, 0, false), EdgeSwipeOutcome::Committed,
                    "rtl={rtl} group={group} speed={speed}"
                );
            }
        }
    }
}

#[test]
fn every_reversal_retires_the_forward_velocity() {
    for rtl in [false, true] {
        for group in GROUPS {
            for speed in [2000, 3000, 4000] {
                for reverse in 1..=8 {
                    for same_time in [false, true] {
                        assert_eq!(
                            release(group, speed, rtl, reverse, same_time), EdgeSwipeOutcome::Cancelled,
                            "rtl={rtl} group={group} speed={speed} reverse={reverse} same_time={same_time}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn reversal_after_a_coalesced_move_uses_the_most_recent_position() {
    for rtl in [false, true] {
        for reverse in 1..=8 {
            for elapsed in [0, 8000] {
                let x = |dx: f32| if rtl { 396. - dx } else { 4. + dx };
                let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
                g.pointer_down(1, x(0.), 0., 400., 0, true);
                g.pointer_move(1, x(40.), 0., 10_000);
                g.pointer_move(1, x(60.), 0., 10_000);
                let end = x(60. - reverse as f32);
                g.pointer_move(1, end, 0., 10_000 + elapsed);
                assert_eq!(g.pointer_up(1, end, 0., 20_000), EdgeSwipeOutcome::Cancelled);
            }
        }
    }
}

#[test]
fn raw_mouse_coalesced_flicks_and_reversals_make_the_same_decision_as_the_finger() {
    for rtl in [false, true] {
        let screen = Screen::default();
        let out = screen.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            out.wrap(Signal::new(true), page("detail"))
                .config(EdgeSwipeConfig::new().rtl(rtl).reduced_motion(true))
        });
        let mut rt = runtime(surface);
        let mut start = 100_000;
        for group in GROUPS {
            for speed in SPEEDS {
                for (reverse, same_time) in [(0, false), (1, true), (8, false)] {
                    let before = screen.backs.get();
                    samples(group, speed, rtl, reverse, same_time, |kind, x, us| {
                        deliver(&mut rt, (NV_POINTER_TYPE_MOUSE, 1), 0, kind, (x, 200.), start + us);
                    });
                    rt.tick(0.).expect("frame");
                    assert_eq!(
                        screen.backs.get(), before + usize::from(reverse == 0),
                        "rtl={rtl} group={group} speed={speed} reverse={reverse}"
                    );
                    start += 100_000;
                }
            }
        }
    }
}

/// Some hosts stamp a group at its end. At the first event the elapsed
/// time is then a whole interval even though it carries only one sample.
#[test]
fn the_partial_first_sample_of_a_group_does_not_dilute_the_next_full_interval() {
    for rtl in [false, true] {
        let x = |dx: f32| if rtl { 396. - dx } else { 4. + dx };
        for group in GROUPS {
            for speed in [499, 500, 1000, 4000] {
                let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
                g.pointer_down(1, x(0.), 0., 400., 0, true);
                for i in 1usize..=32 {
                    let us = (i.div_ceil(group) * group) as u64 * 1000;
                    g.pointer_move(1, x(i as f32 * speed as f32 / 1000.), 0., us);
                }
                let end = x(32. * speed as f32 / 1000.);
                let result = g.pointer_up(1, end, 0., 34_000);
                assert_eq!(
                    result == EdgeSwipeOutcome::Committed, speed >= 500,
                    "rtl={rtl} group={group} speed={speed} release={result:?}"
                );
            }
        }
    }
}

#[test]
fn the_lift_can_be_the_only_later_timestamp_for_an_entire_flick() {
    for rtl in [true, false] {
        let x = |dx: f32| if rtl { 396. - dx } else { 4. + dx };
        for reversed in [false, true] {
            let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
            g.pointer_down(1, x(0.), 0., 400., 0, true);
            for i in 1..=16 {
                g.pointer_move(1, x(i as f32), 0., 0);
            }
            if reversed { g.pointer_move(1, x(15.), 0., 0); }
            let end = if reversed { 15. } else { 16. };
            let outcome = g.pointer_up(1, x(end), 0., 32_000);
            assert_eq!(outcome == EdgeSwipeOutcome::Committed, !reversed);
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Stamp {
    Start,
    End,
}

/// Vary the last lift independently of the position on the final move.
/// A large viewport keeps every trace below the distance threshold, and the
/// slowest trace still crosses the horizontal lock.
fn grouped_lift(
    rtl: bool, stamp: Stamp, group: usize, speed: u32, lift_us: u64, step: f32,
) -> EdgeSwipeOutcome {
    let x = |dx: f32| if rtl { 2044. - dx } else { 4. + dx };
    let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
    g.pointer_down(1, x(0.), 0., 2048., 0, true);
    for i in 1usize..=160 {
        let bucket = match stamp {
            Stamp::Start => i / group,
            Stamp::End => i.div_ceil(group),
        };
        let us = (bucket * group) as u64 * 1000;
        g.pointer_move(1, x((i as u32 * speed) as f32 / 1000.), 0., us);
    }
    assert!(g.is_dragging());
    g.pointer_up(1, x((160 * speed) as f32 / 1000. + step), 0., 160_000 + lift_us)
}

fn check_lifts(speeds: &[u32], steps: &[f32], expected: EdgeSwipeOutcome) {
    let mut errors = 0;
    let mut total = 0;
    let mut first = None;
    for rtl in [false, true] {
        for stamp in [Stamp::Start, Stamp::End] {
            for group in [1, 2, 4, 8, 16] {
                for &speed in speeds {
                    for us in [0, 1, 125, 500, 1000, 2000, 4000, 7999, 8000, 16000] {
                        for &step in steps {
                            total += 1;
                            if grouped_lift(rtl, stamp, group, speed, us, step) != expected {
                                errors += 1;
                                first.get_or_insert((rtl, stamp, group, speed, us, step));
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(errors, 0, "of {total} lifts, first {first:?}");
}

#[test]
fn tiny_lift_adjustments_do_not_turn_slow_drags_into_flicks() {
    check_lifts(&[60, 100, 150, 200, 300, 400], &[0., 0.01, 0.10, 0.25, 0.5], EdgeSwipeOutcome::Cancelled);
}

#[test]
fn tiny_lift_adjustments_preserve_measured_forward_flicks() {
    check_lifts(&[500, 700, 1000, 1500, 2000, 3000, 4000], &[0., 0.01, 0.10, 0.25, 0.5], EdgeSwipeOutcome::Committed);
}

#[test]
fn a_reversing_lift_cancels_even_the_fastest_flick() {
    check_lifts(&[500, 700, 1000, 1500, 2000, 3000, 4000], &[-0.1, -1., -4., -8.], EdgeSwipeOutcome::Cancelled);
}

#[test]
fn without_any_elapsed_time_only_distance_can_commit() {
    for travel in [20., 100., 160.] {
        let mut g = InteractiveBackGesture::default();
        g.pointer_down(1, 4., 0., 400., 0, true);
        g.pointer_move(1, 4. + travel, 0., 0);
        let release = g.pointer_up(1, 4. + travel, 0., 0);
        assert_eq!(release == EdgeSwipeOutcome::Committed, travel >= 140.);
    }
}

#[test]
fn one_end_stamped_group_can_be_the_whole_swipe() {
    for rtl in [false, true] {
        let x = |dx: f32| if rtl { 396. - dx } else { 4. + dx };
        for speed in [300, 400, 500, 700, 1000, 2000, 4000] {
            for reverse in [false, true] {
                let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
                g.pointer_down(1, x(0.), 0., 400., 0, true);
                for i in 1..=16 {
                    g.pointer_move(1, x((i * 2 * speed) as f32 / 1000.), 0., 32_000);
                }
                let end = x((32 * speed) as f32 / 1000. + if reverse { -1. } else { 0.01 });
                let release = g.pointer_up(1, end, 0., 32_001);
                assert_eq!(
                    release == EdgeSwipeOutcome::Committed, speed >= 500 && !reverse,
                    "rtl={rtl} speed={speed} reverse={reverse}"
                );
            }
        }
    }
}
