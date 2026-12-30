//! Directional velocity in logical pixels per second. Hardware samples can
//! arrive in bursts and several positions can share one host timestamp.
use nativeview_physics::VelocityTrackerConfig;

const DRAG: VelocityTrackerConfig = VelocityTrackerConfig::DRAG;
const MIN_US: u64 = DRAG.min_dt_ms.as_u64() * 1_000;
const WINDOW_US: u64 = DRAG.pause_reset_ms.as_u64() * 1_000;
/// The finger leaves at the speed of about its last display frame.
const RECENT_US: u64 = 2 * MIN_US;
/// Long enough to average out frames that carry one sample more or less.
const STEADY_US: u64 = 60_000;
/// Two samples in a frame that averages one and a half deviate by a third.
const SAMPLING_NOISE: f32 = 0.375;
// One mark per resolvable interval, including the ends of the window.
const CAPACITY: usize = (WINDOW_US.div_ceil(MIN_US) as usize + 1).next_power_of_two();

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Mark {
    pos: f32,
    us: u64,
}

impl Mark {
    fn speed_from(self, from: Self) -> f32 {
        let span = self.us - from.us;
        if span == 0 {
            return 0.;
        }
        let distance = f64::from(self.pos) - f64::from(from.pos);
        let speed = (distance * 1_000_000. / span.max(MIN_US) as f64) as f32;
        speed.clamp(-DRAG.max_velocity, DRAG.max_velocity)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct DragVelocity {
    // The press or turning point is exact. Subsequent marks are the first
    // coordinates delivered in distinct time intervals, independent of how
    // many samples the host drains together.
    origin: Mark,
    // Last coordinate sharing the press stamp, for comparing the ends of
    // two coalesced groups without charging the first group's travel twice.
    origin_tail: f32,
    marks: [Mark; CAPACITY],
    // Last coordinate of each marked interval. An extra sample in a frame
    // belongs here, not in the next first-to-first slope.
    tails: [f32; CAPACITY],
    head: usize,
    len: usize,
    last_us: u64,
    pub(super) latest: f32,
    pub(super) speed: f32,
}

impl DragVelocity {
    pub(super) const fn new(position: f32, us: u64) -> Self {
        Self {
            origin: Mark { pos: position, us },
            origin_tail: position,
            marks: [Mark { pos: 0., us: 0 }; CAPACITY],
            tails: [0.; CAPACITY],
            head: 0,
            len: 0,
            last_us: us,
            latest: position,
            speed: 0.,
        }
    }

    fn newest(&self) -> Mark {
        if self.len == 0 {
            self.origin
        } else {
            self.marks[(self.head + self.len - 1) % CAPACITY]
        }
    }

    fn endpoint(&self, i: usize, tail: bool) -> Mark {
        let mark = self.marks[(self.head + i) % CAPACITY];
        if tail {
            Mark { pos: self.tails[(self.head + i) % CAPACITY], us: mark.us }
        } else {
            mark
        }
    }

    /// Speed over the shortest measured interval of at least `span_us`, or
    /// over all marks if they cover less. `tail` uses the last sample of each
    /// interval; otherwise the first.
    fn speed_over(&self, span_us: u64, tail: bool) -> f32 {
        if self.len == 0 {
            return 0.;
        }
        let newest = self.endpoint(self.len - 1, tail);
        let mut from = self.endpoint(0, tail);
        let mut i = self.len;
        while i > 0 {
            i -= 1;
            let mark = self.endpoint(i, tail);
            if newest.us.saturating_sub(mark.us) >= span_us {
                from = mark;
                break;
            }
        }
        newest.speed_from(from)
    }

    /// A finger that slows down or flicks at the end leaves at its recent
    /// speed. One frame is too coarse to tell smaller changes from the uneven
    /// arrival of samples, so those keep the steadier average. First-to-first
    /// and last-to-last slopes disagree when a frame carries one sample more
    /// or less than its neighbours; keep the pair whose recent window still
    /// matches its own 60 ms average.
    fn release_speed(&self) -> f32 {
        let recent_first = self.speed_over(RECENT_US, false);
        let steady_first = self.speed_over(STEADY_US, false);
        let recent_tail = self.speed_over(RECENT_US, true);
        let steady_tail = self.speed_over(STEADY_US, true);
        let (recent, steady) =
            if (recent_tail - steady_tail).abs() < (recent_first - steady_first).abs() {
                (recent_tail, steady_tail)
            } else {
                (recent_first, steady_first)
            };
        if (recent - steady).abs() > SAMPLING_NOISE * steady.abs() {
            recent
        } else {
            steady
        }
    }

    fn record(&mut self, next: Mark) {
        if next.us - self.newest().us < MIN_US {
            if self.len > 0 {
                self.tails[(self.head + self.len - 1) % CAPACITY] = next.pos;
            }
            return;
        }
        while self.len > 0 && next.us - self.marks[self.head].us > WINDOW_US {
            self.head = (self.head + 1) % CAPACITY;
            self.len -= 1;
            if self.len == 0 {
                // A more recent move within the last batch can still be in
                // the window even when its first coordinate has expired.
                self.origin = Mark { pos: self.latest, us: self.last_us };
                self.origin_tail = self.latest;
            }
        }
        let i = (self.head + self.len) % CAPACITY;
        self.marks[i] = next;
        self.tails[i] = next.pos;
        self.len += 1;
    }

    /// Retire the entire old direction before considering elapsed time. Even
    /// two events with the same timestamp can establish a turning point.
    fn accept(&mut self, next: Mark) -> bool {
        if !next.pos.is_finite() || next.us < self.last_us {
            return false;
        }
        if next.us - self.last_us > WINDOW_US {
            *self = Self::new(next.pos, next.us);
            return false;
        }
        if (next.pos - self.latest) * (self.latest - self.origin.pos) < 0. {
            *self = Self::new(self.latest, self.last_us);
        }
        true
    }

    pub(super) fn sample(&mut self, position: f32, us: u64, flipped: bool) {
        let next = Mark { pos: position, us };
        if !self.accept(next) || position == self.latest {
            return;
        }
        if us == self.origin.us {
            self.origin_tail = position;
        }
        self.record(next);
        self.latest = position;
        self.last_us = us;
        let speed = if self.len >= 2 {
            self.release_speed()
        } else {
            self.newest().speed_from(self.origin)
        };
        self.speed = if flipped { -speed } else { speed };
    }

    pub(super) fn lift(&mut self, position: f32, us: u64, flipped: bool) {
        let end = Mark { pos: position, us };
        if !self.accept(end) {
            return;
        }
        let tail = Mark { pos: self.latest, us: self.last_us };
        let speed = if self.len >= 2 {
            // The marks describe the motion up to the last move, so only travel
            // that arrives with the lift is new. A host can hold back a whole
            // frame of it and stamp the lift right after that move.
            end.speed_from(Mark { us: tail.us.min(us.saturating_sub(RECENT_US)), ..tail })
        } else if self.len == 1 && us - self.newest().us < MIN_US {
            // The lift shares the final interval. Compare like endpoints
            // of the two groups, in addition to the first-to-first slope.
            tail.speed_from(Mark { pos: self.origin_tail, us: self.origin.us })
        } else {
            // The lift supplies the only complete interval.
            end.speed_from(self.origin)
        };
        // Lifting in place, or nearly so, keeps the measured momentum.
        if speed.abs() > self.speed.abs() {
            self.speed = if flipped { -speed } else { speed };
        }
        self.latest = position;
    }
}
