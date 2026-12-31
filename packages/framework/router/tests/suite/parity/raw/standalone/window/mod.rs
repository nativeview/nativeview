//! A clock tick, a digitizer sample and a delivered pointer event need not coincide.
mod cadence;
mod fidelity;
mod invariants;
mod monotonic;
mod pass11;
mod pass12;
mod pass13;
mod pass14;
mod pass15;
mod pass16;
mod pass17;
mod pass18;
mod pass19;
mod release;
mod robustness;

use super::*;

const SLOW: [u32; 6] = [60, 100, 150, 200, 300, 400];
const FAST: [u32; 6] = [700, 1000, 1500, 2000, 3000, 4000];

fn gesture(rtl: bool) -> InteractiveBackGesture {
    let mut g = InteractiveBackGesture::new(EdgeSwipeConfig::new().rtl(rtl));
    g.pointer_down(1, x(rtl, 0.), 100., 4096., 0, true);
    g
}

fn x(rtl: bool, travel: f32) -> f32 {
    if rtl { 4092. - travel } else { 4. + travel }
}

fn committed(g: &mut InteractiveBackGesture, end: f32, us: u64) -> bool {
    assert!(g.is_dragging());
    g.pointer_up(1, end, 100., us) == EdgeSwipeOutcome::Committed
}

#[derive(Default)]
struct Decisions {
    count: usize,
    errors: usize,
}

impl Decisions {
    fn check(&mut self, actual: bool, expected: bool) {
        self.count += 1;
        self.errors += usize::from(actual != expected);
    }

    fn verify(&self) {
        assert!(self.count > 0);
        assert_eq!(self.errors, 0, "wrong decisions out of {}", self.count);
    }
}

/// A host drains all samples for each frame, timestamping them on arrival.
fn bursts(frames: u64, per_frame: u64, gap_us: u64, travel: f32, duration_us: u64,
    mut deliver: impl FnMut(f32, u64),
) -> u64 {
    let mut last = 0;
    for frame in 1..=frames {
        for offset in 0..per_frame {
            let i = (frame - 1) * per_frame + offset + 1;
            last = duration_us * frame / frames + offset * gap_us;
            deliver(travel * i as f32 / (frames * per_frame) as f32, last);
        }
    }
    last
}

fn check_bursts(speeds: &[u32], expected: bool) {
    let mut decisions = Decisions::default();
    for rtl in [false, true] {
        for per_frame in [2, 4] {
            for frames in [3, 6, 12] {
                let duration = frames * 1_000_000 / 60;
                for gap in [30, 60, 100, 200, 400] {
                    for &speed in speeds {
                        let travel = duration as f32 * speed as f32 / 1e6;
                        if travel < 10. { continue }
                        for lift in [30, 1000, 8000] {
                            let mut g = gesture(rtl);
                            let last = bursts(frames, per_frame, gap, travel, duration, |p, us| {
                                g.pointer_move(1, x(rtl, p), 100., us);
                            });
                            decisions.check(committed(&mut g, x(rtl, travel), last + lift), expected);
                        }
                    }
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn microsecond_gaps_in_slow_touch_bursts_do_not_cause_a_flick() {
    check_bursts(&SLOW, false);
}

#[test]
fn a_fast_flick_survives_touch_bursts() {
    check_bursts(&FAST, true);
}

#[test]
fn real_touch_bursts_at_twenty_percent_only_commit_on_a_flick() {
    let mut decisions = Decisions::default();
    for rtl in [false, true] {
        let screen = Screen::default();
        let out = screen.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            out.wrap(Signal::new(true), page("detail"))
                .config(EdgeSwipeConfig::new().rtl(rtl).reduced_motion(true))
        });
        let mut rt = runtime(surface);
        let mut start = 100_000;
        for per_frame in [2, 4] {
            for gap in [30, 100, 400, 1000] {
                for speed in [100, 200, 300, 400, 700, 1000, 2000, 4000] {
                    let before = screen.backs.get();
                    let duration = 80_000_000 / speed;
                    let frames = (duration * 60 / 1_000_000).max(1);
                    let mut sample = |event, p: f32, us| {
                        let x = if rtl { 394. - p } else { 6. + p };
                        deliver(&mut rt, (NV_POINTER_TYPE_TOUCH, 1), 0, event, (x, 200.), start + us);
                    };
                    sample(PointerDown, 0., 0);
                    let last = bursts(frames, per_frame, gap, 80., duration, |p, us| {
                        sample(PointerMove, p, us);
                    });
                    sample(PointerUp, 80., last + 100);
                    rt.tick(0.).expect("present gesture");
                    decisions.check(screen.backs.get() == before + 1, speed >= 500);
                    start += 2_000_000;
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn three_moves_at_the_first_stamp_use_the_whole_swipe_duration() {
    let mut decisions = Decisions::default();
    for rtl in [false, true] {
        for speed in [400, 500, 700, 1000, 2000, 4000] {
            for tick in [8000, 10000, 16000] {
                for count in [3, 4, 5] {
                    let mut g = gesture(rtl);
                    let mut end = 0.;
                    for i in 1..=count {
                        end = x(rtl, (speed * tick * i) as f32 / 1e6);
                        g.pointer_move(1, end, 100., tick);
                    }
                    decisions.check(committed(&mut g, end, tick * count), speed >= 500);
                }
            }
        }
    }
    decisions.verify();
}

/// GetMessageTime can quantize several positions to one tick, then report
/// the lift on the following tick. Vary phase relative to the device.
fn coarse_clock(speeds: &[u32], expected: bool, later_tick: bool) {
    let mut decisions = Decisions::default();
    for rtl in [false, true] {
        for phase in 0..8 {
            let tick = 15_625;
            let stamp = |t| (t + phase * tick / 8) / tick * tick;
            for step in [1000, 2000, 4000, 8000, 8333, 16667] {
                for duration in [16000, 24000, 32000, 48000, 64000, 100000, 160000, 240000] {
                    let count = duration / step;
                    for &speed in speeds {
                        let position = |us: u64| x(rtl, (us * u64::from(speed)) as f32 / 1e6);
                        let last = count * step;
                        if last * u64::from(speed) <= 9_000_000 { continue }
                        let mut trace = gesture(rtl);
                        for i in 1..=count {
                            trace.pointer_move(1, position(i * step), 100., stamp(i * step));
                        }
                        for delay in [0, 200, 1000, 2000, 4000, 8000] {
                            let lift = stamp(last + delay);
                            if (lift > stamp(last)) != later_tick || (expected && lift == 0) {
                                continue;
                            }
                            for end in [last, last + delay] {
                                let mut g = trace;
                                decisions.check(committed(&mut g, position(end), lift), expected);
                            }
                        }
                    }
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn coarse_ticks_preserve_the_tail_of_a_flick() {
    coarse_clock(&[2000], true, true);
    coarse_clock(&[2000], true, false);
}

#[test]
fn coarse_ticks_do_not_turn_slow_drags_into_flicks() {
    coarse_clock(&SLOW, false, true);
    coarse_clock(&SLOW, false, false);
}

#[test]
fn reversing_after_a_burst_resets_the_window_immediately() {
    let mut decisions = Decisions::default();
    for rtl in [false, true] {
        for gap in [0, 30, 100, 400] {
            for speed in [2000, 3000, 4000] {
                for reverse in [0.1, 0.25, 0.5, 1., 2., 4., 8.] {
                    for delay in [0, 10, 200, 2000, 16000] {
                        let mut g = gesture(rtl);
                        let travel = speed as f32 * 0.1;
                        let last = bursts(6, 4, gap, travel, 100_000, |p, us| {
                            g.pointer_move(1, x(rtl, p), 100., us);
                        });
                        let end = x(rtl, travel - reverse);
                        g.pointer_move(1, end, 100., last + delay);
                        assert!(g.velocity_dp_s() <= 0.);
                        decisions.check(committed(&mut g, end, last + delay + 1000), false);
                    }
                }
            }
        }
    }
    decisions.verify();
}

#[test]
fn a_long_swipe_discards_expired_samples_and_follows_the_recent_direction() {
    for rtl in [true, false] {
        let mut g = gesture(rtl);
        let mut p = 0.;
        let mut start = 0;
        for (rate, expected) in [(200., false), (2000., true), (200., false)] {
            let from = p;
            // Each section is longer than the tracking window.
            for i in 1..=64 {
                p = from + rate * (i as f32 * 0.008);
                g.pointer_move(1, x(rtl, p), 100., start + i * 8000);
            }
            start += 64 * 8000;
            assert_eq!(g.velocity_dp_s() > 500., expected);
        }
    }
}

#[test]
fn a_pause_or_reversal_invalidates_old_samples_but_invalid_coordinates_do_not() {
    for rtl in [false, true] {
        let mut g = gesture(rtl);
        for i in 1..=10 {
            g.pointer_move(1, x(rtl, i as f32 * 10.), 100., i * 10_000);
        }
        let speed = g.velocity_dp_s();
        assert_eq!(speed, 1000.);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            g.pointer_move(1, bad, 100., 110_000);
            g.pointer_move(1, x(rtl, 5.), bad, 110_000);
            assert_eq!(g.velocity_dp_s(), speed);
        }
        g.pointer_move(1, x(rtl, 5.), 100., 10_000);
        assert_eq!(g.velocity_dp_s(), speed);
        g.pointer_move(1, x(rtl, 100.), 100., 200_001);
        assert_eq!(g.velocity_dp_s(), 0.);
        g.pointer_move(1, x(rtl, 120.), 100., 210_001);
        assert!(g.velocity_dp_s() >= 500.);
        g.pointer_move(1, x(rtl, 119.9), 100., 210_001);
        assert!(g.velocity_dp_s() <= 0.);
        assert!(!committed(&mut g, x(rtl, 119.9), 211_000));
    }
}
