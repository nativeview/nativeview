//! `Tether`: hanging, throwing, pulling without a limit, slinging back, turning and sleeping.

use nativeview_physics::{Tether, TetherSpec};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

type Badge = Tether<7>;
const FRAME: f32 = 1.0 / 60.0;
const LENGTH: f32 = 60.0;

fn badge() -> Badge {
    Tether::new(TetherSpec::new(LENGTH, 164.0, 240.0))
}

fn reach(b: &Badge) -> f32 {
    b.pose().x.hypot(b.pose().y)
}

/// Runs `seconds` at 60 fps, checking after each frame that nothing came apart. Returns whether the
/// badge still moves.
fn run(b: &mut Badge, seconds: f32, mut each: impl FnMut(&mut Badge, f32)) -> bool {
    let mut moving = true;
    for i in 0..(seconds * 60.0) as u32 {
        each(b, i as f32 / 60.0);
        moving = b.step(FRAME);
        assert_whole(b);
    }
    moving
}

fn assert_whole(b: &Badge) {
    let p = b.pose();
    assert!([p.x, p.y, p.rotate_deg, p.rotate_x_deg, p.rotate_y_deg].iter().all(|v| v.is_finite()), "{p:?}");
    assert_eq!(b.strap().count(), 8);
    assert_eq!(b.strap().next(), Some((0.0, 0.0)), "the anchor does not move");
    assert_eq!(b.strap().last(), Some((p.x, p.y)), "the strap ends at the pivot");
    assert!(b.stretch() >= 1.0);
}

fn assert_hangs(b: &mut Badge) {
    assert!(!run(b, 15.0, |_, _| {}), "it comes to rest: {:?}", b.pose());
    let p = b.pose();
    assert!(p.rotate_deg.abs() < 1.0 && p.x.abs() < 1.0 && (p.y - LENGTH).abs() < 1.5, "{p:?}");
}

#[test]
fn hangs_where_it_was_made_and_sleeps() {
    let mut b = badge();
    assert_eq!((b.pose().x, b.pose().y, b.pose().rotate_deg), (0.0, LENGTH, 0.0));
    assert_hangs(&mut b);
}

#[test]
fn a_throw_swings_through_the_centre() {
    let mut b = badge();
    b.grab(0.0, 190.0);
    run(&mut b, 0.4, |b, t| b.drag(-t * 500.0, 190.0));
    b.release();
    let (mut low, mut high) = (0.0_f32, 0.0_f32);
    run(&mut b, 2.0, |b, _| {
        low = low.min(b.pose().rotate_deg);
        high = high.max(b.pose().rotate_deg);
    });
    assert!(low < -8.0 && high > 8.0, "{low} {high}");
    assert_hangs(&mut b);
}

#[test]
fn the_held_point_is_under_the_pointer_within_reach() {
    let mut b = badge();
    // On the centre line 77 px below the pivot, so the swing alone tells where that point is.
    b.grab(0.0, LENGTH + 77.0);
    run(&mut b, 1.5, |b, _| b.drag(-60.0, 107.0));
    let p = b.pose();
    let (sin, cos) = p.rotate_deg.to_radians().sin_cos();
    let at = (p.x - 77.0 * sin, p.y + 77.0 * cos);
    assert!((at.0 + 60.0).hypot(at.1 - 107.0) < 8.0, "{at:?}");
}

#[test]
fn pulls_without_a_limit_against_rising_resistance() {
    for (ux, uy) in [(0.0, 1.0), (-1.0, 0.0), (0.7, 0.7), (0.0, -1.0)] {
        let (mut before, mut rate) = (0.0, 1.0);
        for pull in [200.0_f32, 400.0, 800.0, 1_600.0, 3_200.0, 6_400.0] {
            let mut b = badge();
            b.grab(0.0, 187.0);
            run(&mut b, 1.5, |b, t| b.drag(ux * pull * (t * 2.0).min(1.0), uy * pull * (t * 2.0).min(1.0)));
            let r = reach(&b);
            if pull > 200.0 {
                assert!(r > before + 15.0, "({ux}, {uy}) pulled {pull}: {r} after {before}");
            }
            if pull > 400.0 {
                let step = (r - before) / (pull / 2.0);
                assert!(step < rate, "resistance rises: {step} {rate}");
                rate = step;
            }
            before = r;
        }
    }
}

#[test]
fn holds_still_under_tension() {
    let mut b = badge();
    b.grab(0.0, 187.0);
    run(&mut b, 1.5, |b, _| b.drag(-300.0, 887.0));
    let (mut low, mut high) = (f32::MAX, 0.0_f32);
    assert!(run(&mut b, 1.0, |b, _| (low, high) = (low.min(reach(b)), high.max(reach(b)))), "a held badge stays awake");
    assert!(high - low < 1.0, "{low} {high}");
}

#[test]
fn slings_back_less_far_than_it_was_pulled() {
    for (x, y) in [(0.0, 687.0), (-1_300.0, 387.0), (0.0, 3_987.0), (500.0, -913.0)] {
        let mut b = badge();
        b.grab(20.0, 217.0);
        run(&mut b, 1.0, |b, _| b.drag(x, y));
        let from = reach(&b);
        b.release();
        let (mut near, mut far) = (f32::MAX, 0.0_f32);
        run(&mut b, 3.0, |b, t| {
            near = near.min(reach(b));
            if t > 0.4 {
                far = far.max(reach(b));
            }
        });
        assert!(near < LENGTH, "it recoils past its resting place: {near}");
        assert!(far < from, "{far} {from}");
        assert_hangs(&mut b);
    }
}

#[test]
fn never_falls_asleep_off_centre() {
    for i in 0..60 {
        let mut b = badge();
        b.grab(i as f32 - 30.0, 200.0);
        run(&mut b, 0.3 + i as f32 * 0.01, |b, t| b.drag(t * (i as f32 * 37.0 - 900.0), 200.0 + t * i as f32 * 29.0));
        b.release();
        let mut frames = 0;
        while b.step(FRAME) {
            frames += 1;
            assert!(frames < 60 * 30, "{i} never rests: {:?}", b.pose());
        }
        let p = b.pose();
        assert!(p.x.abs() < 0.3 && p.rotate_deg.abs() < 0.3 && (p.y - LENGTH).abs() < 0.5, "{i}: {p:?}");
    }
}

#[test]
fn turns_over_and_back() {
    let mut b = badge();
    for turned in [true, false, true] {
        b.turn(turned);
        assert_eq!(b.is_turned(), turned);
        assert!(!run(&mut b, 8.0, |_, _| {}));
        let shown = if turned { 180.0 } else { 0.0 };
        assert!((b.pose().rotate_y_deg - shown).abs() < 1.0, "{:?}", b.pose());
    }
    // Without animation, and through a new size, it keeps showing its back.
    let mut small = *b.spec();
    small.length = 40.0;
    b.resize(small);
    assert_eq!((b.pose().y, b.pose().rotate_y_deg, b.is_turned()), (40.0, 180.0, true));
    b.turn(false);
    b.settle();
    assert_eq!((b.pose().rotate_y_deg, b.pose().rotate_deg), (0.0, 0.0));
}

#[test]
fn survives_violent_shaking() {
    let mut b = badge();
    b.grab(80.0, 287.0);
    run(&mut b, 3.0, |b, t| b.drag(900.0 * (t * 40.0).sin(), 87.0 + 900.0 * (t * 31.0).cos()));
    b.release();
    assert_hangs(&mut b);
}

#[test]
fn frame_times_do_not_change_the_motion() {
    let settle_after = |dt: f32| {
        let mut b = badge();
        b.push(600.0, 0.0);
        (0..(1.0 / dt).round() as u32).for_each(|_| _ = b.step(dt));
        b.pose()
    };
    let (a, b) = (settle_after(1.0 / 120.0), settle_after(1.0 / 30.0));
    assert!((a.x - b.x).abs() < 0.5 && (a.rotate_deg - b.rotate_deg).abs() < 1.0, "{a:?} {b:?}");
    for dt in [1.0 / 144.0, 0.5, 5.0, 0.0, -1.0, f32::NAN, f32::INFINITY] {
        let mut b = badge();
        b.push(600.0, 0.0);
        for _ in 0..200 {
            b.step(dt);
            assert_whole(&b);
        }
        assert_hangs(&mut b);
    }
}

#[test]
fn only_a_held_badge_can_be_dragged() {
    let mut b = badge();
    b.drag(500.0, 500.0);
    b.release();
    assert!(!b.is_held());
    assert_hangs(&mut b);
    b.grab(0.0, 100.0);
    assert!(b.is_held());
    b.release();
    assert!(!b.is_held());
}

#[test]
fn a_strap_of_any_length_holds() {
    fn hangs<const N: usize>() {
        let mut t = Tether::<N>::new(TetherSpec::new(LENGTH, 100.0, 100.0));
        t.push(400.0, 0.0);
        while t.step(FRAME) {}
        assert!((t.pose().y - LENGTH).abs() < 1.5, "{N}: {:?}", t.pose());
    }
    hangs::<1>();
    hangs::<2>();
    hangs::<3>();
    hangs::<16>();
}

#[test]
fn a_frame_allocates_nothing() {
    let mut b = badge();
    b.grab(0.0, 190.0);
    b.drag(300.0, 500.0);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..120 {
            b.step(FRAME);
            std::hint::black_box((b.pose(), b.strap().last()));
        }
        b.release();
        while b.step(FRAME) {}
    });
    assert_eq!(allocs, 0);
}
