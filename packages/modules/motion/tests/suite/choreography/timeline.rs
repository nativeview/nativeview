//! `Timeline`: `to` / `with` / `at` / `wait` / `stagger_to` offsets, same-value steps folded into
//! one sequence (and chained past `MAX_ANIMATION_NODES`), `stop`, spring durations, reduced
//! motion, saturation, inherited velocities, and stale continuations after `stop` / `play` /
//! `set` (ticked and clocked) — checked against `MotionValues::tick` frame by frame.

use std::cell::Cell;
use std::sync::Arc;

use nativeview_abi::DurationMs;
use nativeview_motion::value::{with_repeat, with_spring, with_timing, MotionAnimation, MotionValue, Repeat};
use nativeview_motion::{EasingCurve, MotionPreference, MotionValues, SpringSpec, StaggerFrom, Timeline};

const MS: f32 = 0.001;

fn linear(target: f32, ms: u32) -> MotionAnimation {
    with_timing(target, ms, EasingCurve::Linear)
}

/// Advances `values` to `ms` milliseconds after `*now` in 1 ms frames.
fn advance(values: MotionValues, now: &mut u32, to_ms: u32) {
    while *now < to_ms {
        values.tick(MS);
        *now += 1;
    }
}

#[track_caller]
fn at(v: MotionValue<f32>, want: f32) {
    assert!((v.get() - want).abs() < 0.05, "{} != {want}", v.get());
}

#[track_caller]
fn at_all(expected: &[(MotionValue<f32>, f32)]) {
    for &(v, want) in expected {
        at(v, want);
    }
}

#[test]
fn to_with_at_and_wait_schedule_and_play_on_time() {
    let values = MotionValues::new();
    let [a, b, c] = [0.0; 3].map(|v| values.create(v));
    let tl = Timeline::new()
        .to(a, linear(100.0, 200))
        .with(b, linear(50.0, 100))
        .wait(50)
        .to(c, linear(10.0, 100))
        .at(400, a, linear(0.0, 100))
        .with(b, linear(0.0, 100));
    let spans: Vec<(u32, u32)> =
        tl.segments().iter().map(|s| (s.start_ms.raw(), s.duration_ms.raw())).collect();
    assert_eq!(spans, [(0, 200), (0, 100), (250, 100), (400, 100), (400, 100)]);
    assert_eq!(tl.total_duration_ms(), 500);

    tl.play();
    let mut now = 0;
    advance(values, &mut now, 100);
    at_all(&[(a, 50.0), (b, 50.0), (c, 0.0)]);
    advance(values, &mut now, 300);
    at_all(&[(a, 100.0), (b, 50.0), (c, 5.0)]);
    advance(values, &mut now, 450);
    at_all(&[(a, 50.0), (b, 25.0), (c, 10.0)]);
    advance(values, &mut now, 501);
    at_all(&[(a, 0.0), (b, 0.0), (c, 10.0)]);
    assert!(!values.tick(MS), "everything settled");
}

#[test]
fn steps_of_one_value_fold_into_one_sequence() {
    let values = MotionValues::new();
    let a = values.create(0.0);
    let tl = Timeline::new().to(a, linear(100.0, 100)).wait(50).to(a, linear(0.0, 100));
    assert_eq!((tl.segments()[1].start_ms.raw(), tl.total_duration_ms()), (150, 250));
    tl.play();
    let duration = values.with_arena_ref(|ar| ar.animation(a.id()).map(|an| an.duration_s()));
    assert!((duration.expect("one animation") - 0.25).abs() < 1e-6, "the later step did not overwrite the earlier");
    let mut now = 0;
    for (t, want) in [(50, 50.0), (120, 100.0), (149, 100.0), (200, 50.0), (251, 0.0)] {
        advance(values, &mut now, t);
        at(a, want);
    }

    // A step scheduled while the value's previous step still runs waits for it.
    let tl = Timeline::new().to(a, linear(100.0, 100)).at(20, a, linear(0.0, 100)).with(values.create(0.0), linear(1.0, 10));
    assert_eq!(tl.segments().iter().map(|s| s.start_ms.raw()).collect::<Vec<_>>(), [0, 100, 100]);
}

#[test]
fn stagger_to_offsets_each_value_from_the_cursor() {
    let values = MotionValues::new();
    let items: Vec<_> = (0..4).map(|_| values.create(0.0)).collect();
    let marker = values.create(0.0);
    let tl = Timeline::new()
        .wait(10)
        .stagger_to(&items, 30, StaggerFrom::Last, |i| linear(10.0 * (i + 1) as f32, 60))
        .with(marker, linear(1.0, 10));
    let starts: Vec<u32> = tl.segments().iter().map(|s| s.start_ms.raw()).collect();
    assert_eq!(starts, [100, 70, 40, 10, 10], "last item first; `with` joins the group's start");
    assert_eq!(tl.total_duration_ms(), 160);
    tl.play();
    let mut now = 0;
    advance(values, &mut now, 55);
    at_all(&[(items[3], 30.0), (items[2], 7.5), (items[0], 0.0), (marker, 1.0)]);
    advance(values, &mut now, 161);
    for (i, v) in items.iter().enumerate() {
        at(*v, 10.0 * (i + 1) as f32);
    }
}

#[test]
fn spring_steps_last_as_long_as_they_take_to_settle() {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let spring = with_spring(100.0, SpringSpec::snappy());
    // The linear step ends at 50 moving at 500 units/s; the spring continues from both.
    let from_50 = (spring.start(50.0, 500.0, MotionPreference::Full).duration_s() * 1000.0).round() as u32;
    let tl = Timeline::new().to(x, linear(50.0, 100)).to(x, spring).to(y, linear(1.0, 10));
    assert_eq!(tl.segments()[1].duration_ms.raw(), from_50, "resolved from the state the previous step leaves");
    assert_eq!(tl.segments()[2].start_ms.raw(), 100 + from_50);
    tl.play();
    let mut now = 0;
    advance(values, &mut now, 100 + from_50);
    at(x, 100.0);
    assert_eq!(y.get(), 0.0, "y waits for the spring to settle");
    advance(values, &mut now, 111 + from_50);
    at(y, 1.0);
}

#[test]
fn long_schedules_continue_past_one_animation_without_drifting() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let mut tl = Timeline::new();
    for i in 0..12 {
        tl = tl.wait(10).to(x, linear(if i % 2 == 0 { 100.0 } else { 0.0 }, 20));
    }
    assert_eq!(tl.total_duration_ms(), 360);
    tl.play();
    let mut now = 0;
    let mut peaks = 0;
    let mut prev = 0.0;
    while values.tick(MS) {
        now += 1;
        if x.get() == 100.0 && prev < 100.0 {
            peaks += 1;
        }
        prev = x.get();
        assert!(now < 400, "chained parts keep the schedule (within a frame per part)");
    }
    assert_eq!((peaks, x.get()), (6, 0.0));
    assert!(now >= 355, "{now}");
}

#[test]
fn stop_cancels_every_value_where_it_is() {
    let values = MotionValues::new();
    let (a, b) = (values.create(0.0), values.create(0.0));
    let tl = Timeline::new().to(a, linear(100.0, 100)).to(b, linear(100.0, 100)).to(a, linear(0.0, 100));
    tl.play();
    let mut now = 0;
    advance(values, &mut now, 50);
    tl.stop();
    assert!(!a.is_animating() && !b.is_animating());
    assert!(!values.tick(MS));
    at_all(&[(a, 50.0), (b, 0.0)]);
}

#[test]
fn reduced_motion_lands_every_value_at_once() {
    let values = MotionValues::new();
    values.set_preference(MotionPreference::Reduce);
    let (a, b) = (values.create(0.0), values.create(0.0));
    Timeline::new().to(a, linear(100.0, 100)).wait(500).to(b, linear(7.0, 100)).play();
    assert_eq!((a.get(), b.get()), (100.0, 7.0));
}

#[test]
fn infinite_and_empty_timelines_saturate_without_panicking() {
    let values = MotionValues::new();
    let (spin, after) = (values.create(0.0), values.create(0.0));
    let tl = Timeline::new()
        .to(spin, with_repeat(linear(360.0, 1000), Repeat::Infinite, false))
        .wait(u32::MAX)
        .to(after, linear(1.0, 10))
        .at(u32::MAX, spin, linear(0.0, 10));
    assert_eq!(tl.segments()[0].duration_ms.raw(), u32::MAX);
    assert_eq!(tl.total_duration_ms(), u32::MAX);
    assert!(tl.segments().iter().all(|s| s.end_ms() == u32::MAX));
    tl.play();
    assert!(spin.is_animating());
    tl.stop();

    let empty = Timeline::new();
    assert_eq!(empty.total_duration_ms(), 0);
    empty.play();
    empty.stop();
    assert!(!values.tick(MS));
}

/// Twelve steps of rising durations: several parts, each with its own duration.
fn chained(x: MotionValue<f32>) -> Timeline {
    let mut tl = Timeline::new();
    for i in 0..12 {
        tl = tl.wait(10).to(x, linear(if i % 2 == 0 { 100.0 } else { 0.0 }, 20 + i));
    }
    tl
}

fn running_duration_s(x: MotionValue<f32>) -> Option<f32> {
    x.values().with_arena_ref(|a| a.animation(x.id()).map(|an| an.duration_s()))
}

thread_local! {
    static NOW_S: Cell<f64> = const { Cell::new(0.0) };
}

fn test_clock() -> f64 {
    NOW_S.with(Cell::get)
}

fn set_now(s: f64) {
    NOW_S.with(|c| c.set(s));
}

/// A clocked arena (the Web mode: nothing ticks, every access advances to the clock).
fn clocked() -> MotionValues {
    set_now(0.0);
    let values = MotionValues::new();
    values.with_arena(|a| a.set_clock(test_clock, true));
    values
}

/// In clocked mode a finished part's continuation runs on the next access, which may be the
/// `stop` / `play` / `set` itself: none of them may be undone by the stale continuation.
#[test]
fn clocked_continuations_never_resurrect_a_stopped_restarted_or_set_value() {
    let start = |values: MotionValues| {
        let x = values.create(0.0);
        let tl = chained(x);
        tl.play();
        let part0 = running_duration_s(x).expect("first part");
        assert!(part0 < tl.total_duration_ms() as f32 / 1000.0, "the schedule spans several parts");
        set_now(f64::from(part0) + 0.001);
        (x, tl, part0)
    };

    // `stop` after the first part ended but before anything read the value.
    let (x, tl, _) = start(clocked());
    tl.stop();
    assert!(!x.is_animating(), "stop wins over the first part's continuation");
    set_now(10.0);
    assert!(!x.is_animating());

    // `set` in the same window.
    let (x, _tl, _) = start(clocked());
    x.set(7.0);
    set_now(10.0);
    assert_eq!((x.get(), x.is_animating()), (7.0, false), "set wins over the continuation");

    // `cancel` of the value alone in the same window.
    let (x, _tl, _) = start(clocked());
    x.cancel();
    set_now(10.0);
    assert!(!x.is_animating(), "cancel wins over the continuation");

    // `play` in the same window restarts from the first part, not the old run's second.
    let (x, tl, part0) = start(clocked());
    tl.play();
    assert_eq!(running_duration_s(x), Some(part0), "the new run's first part plays");
}

/// Ticked mode: another value's completion callback stops or restarts the timeline on the very
/// tick its first part ends (that part's continuation is already queued behind it).
#[test]
fn same_tick_callbacks_that_stop_or_restart_the_timeline_win() {
    for restart in [false, true] {
        let values = MotionValues::new();
        // Created first, so its callback runs before `x`'s continuation on the shared tick.
        let trigger = values.create(0.0);
        let x = values.create(0.0);
        let tl = Arc::new(chained(x));
        tl.play();
        let part0 = running_duration_s(x).expect("first part");
        let control = Arc::clone(&tl);
        trigger.animate_with_on_complete(linear(1.0, 1), move |_| {
            if restart {
                control.play();
            } else {
                control.stop();
            }
        });
        values.tick(part0 + 0.0005);
        if restart {
            assert_eq!(running_duration_s(x), Some(part0), "restarted at the first part");
        } else {
            assert!(!x.is_animating(), "stopped for good");
        }
    }
}

/// A step right after a step that ends moving inherits its end velocity, so the spring's settle
/// time (and every step after it) is scheduled for that velocity.
#[test]
fn contiguous_steps_schedule_with_the_inherited_velocity() {
    let values = MotionValues::new();
    let (x, y) = (values.create(0.0), values.create(0.0));
    let tl = Timeline::new()
        .to(x, linear(100.0, 50))
        .to(x, with_spring(100.0, SpringSpec::bouncy()))
        .to(y, linear(1.0, 10));
    let s = tl.segments().to_vec();
    assert_eq!(s[1].start_ms, DurationMs(50));
    assert!(
        s[1].duration_ms > DurationMs(250),
        "launched at 2000 units/s, the spring rings: {}",
        s[1].duration_ms.0
    );
    assert_eq!(
        s[2].start_ms,
        DurationMs(s[1].end_ms()),
        "y waits for the spring to settle"
    );

    tl.play();
    let mut now = 0;
    advance(values, &mut now, s[2].start_ms.0 - 2);
    assert_eq!(y.get(), 0.0, "y has not started while x still rings");
    assert!(x.is_animating());
    advance(values, &mut now, s[2].start_ms.0 + 2);
    assert!(!x.is_animating(), "x settled when y starts");
    advance(values, &mut now, s[2].end_ms() + 2);
    at_all(&[(x, 100.0), (y, 1.0)]);
}

#[test]
fn clones_compare_by_schedule_and_run_independently() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let tl = chained(x);
    let copy = tl.clone();
    assert_eq!(tl, copy);
    assert_ne!(tl, copy.clone().wait(1));
    copy.play();
    tl.stop();
    assert!(!x.is_animating(), "stopping either one stops the shared values");
}

#[test]
fn one_frame_crosses_multiple_parts_before_downstream_sampling() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let twice = values.derived(x, nativeview_motion::value::ScalarMapping::Affine { scale: 2.0, offset: 0.0 });
    let mut tl = Timeline::new();
    for i in 1..=42 {
        tl = tl.to(x, linear(i as f32, 10));
    }
    tl.play();
    values.tick(0.195);
    assert!((x.get() - 19.5).abs() < 0.001);
    assert_eq!(twice.get(), x.get() * 2.0);
    values.tick(0.23);
    assert_eq!(x.get(), 42.0);
    assert!(!x.is_animating());
    tl.play();
    values.set_preference(MotionPreference::Reduce);
    assert_eq!(x.get(), 42.0);
    assert!(!x.is_animating());
}

#[test]
fn direct_colors_share_the_clock_and_restart_from_the_interrupted_tint() {
    use nativeview_abi::ColorRgba;
    let values = MotionValues::new();
    let color = values.create_color(ColorRgba::BLACK);
    let red = ColorRgba::rgb(255, 0, 0);
    let tl = Timeline::new()
        .to_color(color, ColorRgba::WHITE, 100, EasingCurve::Linear)
        .wait(100)
        .to_color(color, red, 100, EasingCurve::Linear);
    tl.play();
    values.tick(0.15);
    assert_eq!(color.get(), ColorRgba::WHITE);
    values.tick(0.1);
    let mid = color.get();
    assert_ne!(mid, ColorRgba::WHITE);
    assert_ne!(mid, red);
    tl.play();
    assert_eq!(color.get(), mid);
    values.tick(0.31);
    assert_eq!(color.get(), red);
    values.set_preference(MotionPreference::Reduce);
    tl.play();
    assert_eq!(color.get(), red);
}

#[test]
fn multi_part_timeline_carries_overshoot_with_zero_stitch_latency() {
    // 24 contiguous 25ms linear steps (= 600ms) exceed MAX_ANIMATION_NODES and span 3 parts;
    // stepping across every part boundary must carry leftover dt within the same tick with
    // zero 1-frame stitch stall (`ceil(0.6 / dt)` exact frames, including non-dividing seams
    // and ticks that cross multiple parts at once).
    for (dt, expected_frames) in [
        (0.025_f32, 24usize),
        (0.016_f32, 38),
        (0.037_f32, 17),
        (0.125_f32, 5),
        (0.350_f32, 2),
    ] {
        let values = MotionValues::new();
        let x = values.create(0.0);
        let mut tl = Timeline::new();
        for i in 1..=24 {
            tl = tl.to(x, linear(i as f32 * 10.0, 25));
        }
        assert_eq!(tl.total_duration_ms(), 600);
        tl.play();
        let mut frames = 0usize;
        let mut elapsed = 0.0_f64;
        while x.is_animating() && frames < expected_frames + 5 {
            values.tick(dt);
            frames += 1;
            elapsed += f64::from(dt);
            let want = ((elapsed / 0.600).min(1.0) * 240.0) as f32;
            assert!(
                (x.get() - want).abs() < 0.05,
                "dt={dt} frame={frames} elapsed={elapsed:.6} got={} want={want}",
                x.get()
            );
        }
        assert!((x.get() - 240.0).abs() < 1e-3);
        assert_eq!(
            frames, expected_frames,
            "dt={dt} must settle in exactly {expected_frames} frames with zero stitch latency"
        );
    }
}
