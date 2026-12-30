//! The speed at which the finger leaves decides, not the average of its whole swipe.
use super::*;

const FRAMES: [f64; 3] = [60., 90., 120.];
/// Samples per frame and the microseconds between their arrival stamps.
const SINGLE: &[(u32, u64)] = &[(1, 0)];
const BURSTS: &[(u32, u64)] = &[(2, 30), (2, 400), (4, 30), (4, 400)];

/// Travel in dp over time in microseconds.
#[derive(Clone, Copy, Debug)]
enum Motion {
    Steady { speed: f64, end: f64 },
    /// One speed until `turn`, then another.
    Change { before: f64, turn: f64, after: f64, end: f64 },
    /// Decelerates to rest exactly at the end.
    Ease { travel: f64, power: i32, end: f64 },
}

impl Motion {
    fn end(self) -> f64 {
        match self {
            Self::Steady { end, .. } | Self::Change { end, .. } | Self::Ease { end, .. } => end,
        }
    }

    fn at(self, us: f64) -> f32 {
        let us = us.clamp(0., self.end());
        (match self {
            Self::Steady { speed, .. } => speed * us / 1e6,
            Self::Change { before, turn, after, .. } => {
                (before * us.min(turn) + after * (us - turn).max(0.)) / 1e6
            }
            Self::Ease { travel, power, end } => travel * (1. - (1. - us / end).powi(power)),
        }) as f32
    }
}

/// A digitizer that the host drains once per frame, stamping samples on arrival.
/// The lift first flushes whatever the last frame did not deliver.
#[derive(Clone, Copy, Debug)]
struct Host {
    frame: f64,
    sample: f64,
    /// How far each clock had advanced at the press.
    phase: (f64, f64),
    gap: u64,
}

impl Host {
    fn locked(hz: f64, (per_frame, gap): (u32, u64)) -> Self {
        let frame = 1e6 / hz;
        Self { frame, sample: frame / f64::from(per_frame), phase: (0., 0.), gap }
    }

    /// The last travel and its stamp.
    fn play(self, motion: Motion, mut deliver: impl FnMut(f32, u64)) -> (f32, u64) {
        let mut last = (0., 0);
        let mut samples = (1..)
            .map(|i| self.sample * f64::from(i) - self.phase.1)
            .take_while(|us| *us <= motion.end() + 0.5)
            .peekable();
        for i in 1.. {
            let frame = (self.frame * f64::from(i) - self.phase.0).min(motion.end());
            let mut stamp = frame as u64;
            while let Some(us) = samples.next_if(|us| *us <= frame + 0.5) {
                last = (motion.at(us), stamp.max(last.1));
                deliver(last.0, last.1);
                stamp += self.gap;
            }
            if frame >= motion.end() {
                break;
            }
        }
        last
    }
}

/// Both consumers of the estimate, too wide for any of these travels to commit by distance.
enum Swipe {
    Back(InteractiveBackGesture),
    Page(PageSwipe),
}

impl Swipe {
    fn both(rtl: bool) -> [Self; 2] {
        let mut pages = PageSwipe::new(3, 1, EdgeSwipeConfig::new().rtl(rtl));
        assert!(pages.begin(1, x(rtl, 0.), 100., 4096., 0));
        [Self::Back(gesture(rtl)), Self::Page(pages)]
    }

    fn drag(&mut self, rtl: bool, travel: f32, us: u64) {
        match self {
            Self::Back(g) => drop(g.pointer_move(1, x(rtl, travel), 100., us)),
            // In either layout this one turns back to the previous page.
            Self::Page(p) => drop(p.drag(1, x(rtl, travel), 100., us)),
        }
    }

    fn commits(&mut self, rtl: bool, travel: f32, us: u64) -> bool {
        match self {
            Self::Back(g) => committed(g, x(rtl, travel), us),
            Self::Page(p) => {
                assert!(p.dragging());
                p.release(1, x(rtl, travel), 100., us) == Some(0)
            }
        }
    }
}

fn check(decisions: &mut Decisions, host: Host, motion: Motion, expected: bool) {
    for rtl in [false, true] {
        for mut swipe in Swipe::both(rtl) {
            let (end, us) = host.play(motion, |travel, us| swipe.drag(rtl, travel, us));
            decisions.check(swipe.commits(rtl, end, us + 1000), expected);
        }
    }
}

fn check_locked(groups: &[(u32, u64)], motions: &[Motion], expected: bool) {
    let mut decisions = Decisions::default();
    for hz in FRAMES {
        for &group in groups {
            for &motion in motions {
                check(&mut decisions, Host::locked(hz, group), motion, expected);
            }
        }
    }
    decisions.verify();
}

/// Two to four frames of a 60 Hz display.
const TAILS: [f64; 3] = [2e6 / 60., 3e6 / 60., 4e6 / 60.];

fn slow_downs() -> Vec<Motion> {
    let mut motions = Vec::new();
    for before in [1000., 1500., 2000., 3000., 4000.] {
        for turn in [4e6 / 60., 6e6 / 60., 8e6 / 60.] {
            for after in [30., 60., 100.] {
                motions.extend(TAILS.map(|t| Motion::Change { before, turn, after, end: turn + t }));
            }
        }
    }
    motions
}

fn eases() -> Vec<Motion> {
    let mut motions = Vec::new();
    for travel in [60., 80., 100., 130.] {
        for end in [120e3, 150e3, 180e3, 240e3] {
            motions.extend([2, 3, 4].map(|power| Motion::Ease { travel, power, end }));
        }
    }
    motions
}

fn end_flicks() -> Vec<Motion> {
    let mut motions = Vec::new();
    for before in [60., 100., 150., 200.] {
        for turn in [100e3, 200e3, 300e3] {
            for after in [700., 1000., 1500., 2000., 3000.] {
                motions.extend(TAILS.map(|t| Motion::Change { before, turn, after, end: turn + t }));
            }
        }
    }
    motions
}

#[test]
fn slowing_down_before_the_lift_is_not_a_flick() {
    check_locked(SINGLE, &slow_downs(), false);
}

#[test]
fn slowing_down_before_the_lift_is_not_a_flick_in_bursts() {
    check_locked(BURSTS, &slow_downs(), false);
}

#[test]
fn easing_to_rest_before_the_lift_is_not_a_flick() {
    check_locked(SINGLE, &eases(), false);
}

#[test]
fn easing_to_rest_before_the_lift_is_not_a_flick_in_bursts() {
    check_locked(BURSTS, &eases(), false);
}

#[test]
fn a_flick_at_the_end_of_a_slow_drag_commits() {
    check_locked(SINGLE, &end_flicks(), true);
}

#[test]
fn a_flick_at_the_end_of_a_slow_drag_commits_in_bursts() {
    check_locked(BURSTS, &end_flicks(), true);
}

/// Frames then carry one sample more or less than the average.
fn check_unlocked(speeds: &[u32], expected: bool) {
    let mut decisions = Decisions::default();
    for hz in FRAMES {
        for digitizer in [60., 90., 100., 120., 125., 240.] {
            for phase in 0..16 {
                let (frame, sample) = (1e6 / hz, 1e6 / digitizer);
                let phase = (frame * f64::from(phase / 4) / 4., sample * f64::from(phase % 4) / 4.);
                let host = Host { frame, sample, phase, gap: 30 };
                for &speed in speeds {
                    for end in [200e3, 233e3, 300e3] {
                        let motion = Motion::Steady { speed: speed.into(), end };
                        check(&mut decisions, host, motion, expected);
                    }
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn an_extra_sample_in_a_frame_does_not_turn_a_slow_drag_into_a_flick() {
    check_unlocked(&SLOW, false);
}

#[test]
fn a_missing_sample_in_a_frame_does_not_lose_a_flick() {
    check_unlocked(&FAST, true);
}

#[test]
fn a_coarse_clock_does_not_turn_a_steady_slow_drag_into_a_flick() {
    let mut decisions = Decisions::default();
    for tick in [1000, 8000, 10_000, 15_625] {
        for phase in 0..8 {
            let stamp = |us| (us + phase * tick / 8) / tick * tick;
            for step in [1000, 2000, 4000, 8000, 8333, 10_000, 11_111, 16_667] {
                for speed in SLOW {
                    let travel = |us: u64| (us * u64::from(speed)) as f32 / 1e6;
                    for count in [200_000 / step, 240_000 / step] {
                        for delay in [0, 200, 1000, 4000, 8000] {
                            for rtl in [false, true] {
                                for mut swipe in Swipe::both(rtl) {
                                    for i in 1..=count {
                                        swipe.drag(rtl, travel(i * step), stamp(i * step));
                                    }
                                    let up = count * step + delay;
                                    decisions.check(swipe.commits(rtl, travel(up), stamp(up)), false);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    decisions.verify();
}

/// Lift after a steady drag, `travel` further and `us` later than its last move.
fn check_lift(speeds: &[u32], lifts: impl Fn(f64, f64) -> Vec<(f64, u64)>, expected: bool) {
    let mut decisions = Decisions::default();
    for hz in [60., 90., 120., 125., 1000.] {
        for group in [SINGLE, BURSTS].concat() {
            let host = Host::locked(hz, group);
            for &speed in speeds {
                let motion = Motion::Steady { speed: speed.into(), end: 200e3 };
                for (travel, us) in lifts(speed.into(), host.sample) {
                    for rtl in [false, true] {
                        for mut swipe in Swipe::both(rtl) {
                            let last = host.play(motion, |p, us| swipe.drag(rtl, p, us));
                            let end = last.0 + travel as f32;
                            decisions.check(swipe.commits(rtl, end, last.1 + us), expected);
                        }
                    }
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn a_flick_that_arrives_with_the_lift_commits() {
    let flicks = [
        (10., 0), (10., 1), (10., 1000), (10., 4000), (10., 7999), (10., 8000), (10., 16_000),
        (30., 0), (30., 8000), (30., 16_000), (30., 33_333), (50., 50_000),
    ];
    check_lift(&[60, 100, 150, 200], |_, _| flicks.to_vec(), true);
}

#[test]
fn the_last_sample_of_a_slow_drag_may_arrive_with_the_lift() {
    let ride = |speed: f64, sample: f64| {
        [0, 30, 1000, 4000, 8000, sample as u64].map(|us| (speed * sample / 1e6, us)).to_vec()
    };
    check_lift(&SLOW, ride, false);
}

#[test]
fn a_lift_that_barely_moves_keeps_the_speed_of_the_flick() {
    let nudges = [(0., 0), (0., 8000), (0., 50_000), (0.01, 8000), (0.5, 0), (0.5, 16_000)];
    check_lift(&FAST, |_, _| nudges.to_vec(), true);
}

#[test]
fn a_lift_that_turns_back_cancels() {
    let turns = [(-0.1, 0), (-0.1, 8000), (-8., 0), (-8., 8000), (-30., 16_000)];
    check_lift(&[100, 400, 2000], |_, _| turns.to_vec(), false);
}

/// Travels short enough that only the speed can commit on a phone.
fn phone() -> [(Motion, bool); 6] {
    let change = |before, turn, after, end| Motion::Change { before, turn, after, end };
    [
        (change(1500., 66_667., 60., 116_667.), false),
        (change(1000., 100e3, 60., 133_334.), false),
        (Motion::Ease { travel: 100., power: 2, end: 180e3 }, false),
        (change(100., 200e3, 1000., 233_334.), true),
        (change(100., 200e3, 1500., 250e3), true),
        (Motion::Steady { speed: 400., end: 200e3 }, false),
    ]
}

/// A 400 dp page also commits by projected travel, so the same ease and 400 dp/s
/// drag that stay put on an edge swipe can still change page.
fn phone_pager() -> [(Motion, bool); 6] {
    let change = |before, turn, after, end| Motion::Change { before, turn, after, end };
    [
        (change(1500., 66_667., 60., 116_667.), false),
        (change(1000., 100e3, 60., 133_334.), false),
        (Motion::Ease { travel: 60., power: 2, end: 180e3 }, false),
        (change(100., 200e3, 1000., 233_334.), true),
        (change(100., 200e3, 1500., 250e3), true),
        (Motion::Steady { speed: 150., end: 200e3 }, false),
    ]
}

/// Every phone motion at every frame rate, then a slow drag that lifts with a flick.
fn on_a_phone(
    motions: [(Motion, bool); 6],
    mut swipe: impl FnMut(&dyn Fn(&mut dyn FnMut(InteractionEvent, f32, u64))) -> bool,
) {
    let mut decisions = Decisions::default();
    for hz in FRAMES {
        for group in [SINGLE, BURSTS].concat() {
            let host = Host::locked(hz, group);
            let mut run = |motion, travel: f32, us| {
                swipe(&|send| {
                    send(PointerDown, 0., 0);
                    let last = host.play(motion, |p, us| send(PointerMove, p, us));
                    send(PointerUp, last.0 + travel, last.1 + us);
                })
            };
            for (motion, expected) in motions {
                decisions.check(run(motion, 0., 1000), expected);
            }
            for (travel, us) in [(10., 8000), (30., 16_000)] {
                let drag = Motion::Steady { speed: 100., end: 200e3 };
                decisions.check(run(drag, travel, us), true);
            }
        }
    }
    decisions.verify();
}

#[test]
fn a_real_edge_swipe_follows_the_release_speed() {
    for rtl in [false, true] {
        let screen = Screen::default();
        let out = screen.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            out.wrap(Signal::new(true), page("detail"))
                .config(EdgeSwipeConfig::new().rtl(rtl).reduced_motion(true))
        });
        let mut rt = runtime(surface);
        let mut start = 100_000;
        on_a_phone(phone(), |play| {
            let before = screen.backs.get();
            play(&mut |event, travel, us| {
                let x = if rtl { 394. - travel } else { 6. + travel };
                deliver(&mut rt, (NV_POINTER_TYPE_TOUCH, 1), 0, event, (x, 200.), start + us);
            });
            rt.tick(0.).expect("present gesture");
            start += 2_000_000;
            screen.backs.get() == before + 1
        });
    }
}

#[test]
fn a_real_pager_follows_the_release_speed() {
    on_a_phone(phone_pager(), |play| {
        let (mut rt, log) = setup(Child::Static);
        play(&mut |event, travel, us| {
            deliver(&mut rt, (NV_POINTER_TYPE_TOUCH, 1), 0, event, (350. - travel, 200.), 100_000 + us);
        });
        rt.tick(0.).expect("present page");
        log.selection.get() == 1
    });
}

/// A 60 Hz host that drains two samples a frame, ending 33.000 ms after the turn.
fn flick_at_33ms(before: f64, after: f64, gap: u64) -> (Host, Motion) {
    (
        Host::locked(60., (2, gap)),
        Motion::Change { before, turn: 100e3, after, end: 133_000. },
    )
}

#[test]
fn a_33ms_end_flick_commits_when_the_last_frame_has_one_sample() {
    let mut decisions = Decisions::default();
    for (before, after) in [(100., 1000.), (100., 800.), (50., 1200.), (100., 700.)] {
        for gap in [30, 400] {
            let (host, motion) = flick_at_33ms(before, after, gap);
            check(&mut decisions, host, motion, true);
        }
    }
    decisions.verify();
}

/// Digitizer and display run at different rates, including 90–240 Hz sensors.
fn check_unlocked_change(kind: bool) {
    let mut decisions = Decisions::default();
    for hz in FRAMES {
        for digitizer in [90., 100., 120., 125., 240.] {
            for phase in 0..16 {
                let (frame, sample) = (1e6 / hz, 1e6 / digitizer);
                let phase = (frame * f64::from(phase / 4) / 4., sample * f64::from(phase % 4) / 4.);
                let host = Host { frame, sample, phase, gap: 30 };
                let motions: Vec<Motion> = if kind {
                    [100., 200.]
                        .into_iter()
                        .flat_map(|before| {
                            [800., 1000.].into_iter().flat_map(move |after| {
                                [33e3, 2e6 / 60.].map(|tail| Motion::Change {
                                    before,
                                    turn: 100e3,
                                    after,
                                    end: 100e3 + tail,
                                })
                            })
                        })
                        .collect()
                } else {
                    [1500., 2000.]
                        .into_iter()
                        .flat_map(|before| {
                            [30., 60.].into_iter().flat_map(move |after| {
                                [33e3, 2e6 / 60.].map(|tail| Motion::Change {
                                    before,
                                    turn: 100e3,
                                    after,
                                    end: 100e3 + tail,
                                })
                            })
                        })
                        .collect()
                };
                for motion in motions {
                    check(&mut decisions, host, motion, kind);
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn an_uneven_digitizer_does_not_lose_an_end_flick() {
    check_unlocked_change(true);
}

#[test]
fn an_uneven_digitizer_does_not_turn_a_slow_down_into_a_flick() {
    check_unlocked_change(false);
}

#[test]
fn a_speed_change_near_the_flick_threshold_is_followed() {
    let mut decisions = Decisions::default();
    for hz in FRAMES {
        for group in [(1, 0), (2, 30)] {
            let host = Host::locked(hz, group);
            for (before, after, tail, expected) in [
                (400., 550., 33e3, true),
                (400., 550., 50e3, true),
                (700., 450., 33e3, false),
                (700., 450., 50e3, false),
            ] {
                check(
                    &mut decisions,
                    host,
                    Motion::Change { before, turn: 100e3, after, end: 100e3 + tail },
                    expected,
                );
            }
        }
    }
    decisions.verify();
}

#[test]
fn a_short_forward_lift_of_seven_dp_commits() {
    check_lift(&[60, 100, 150, 200], |_, _| vec![(7., 8000)], true);
}

#[test]
fn a_slow_forward_lift_of_ten_dp_over_forty_ms_cancels() {
    check_lift(&SLOW, |_, _| vec![(10., 40_000)], false);
}

#[test]
fn measuring_a_long_drag_allocates_nothing() {
    let mut g = gesture(false);
    let (outcome, allocations) = nativeview_test_support::count_allocs(|| {
        for i in 1..=2000 {
            std::hint::black_box(g.pointer_move(1, x(false, i as f32 * 0.1), 100., i * 1000));
        }
        g.pointer_up(1, x(false, 230.), 100., 2_008_000)
    });
    assert_eq!((outcome, allocations), (EdgeSwipeOutcome::Committed, 0));
}
