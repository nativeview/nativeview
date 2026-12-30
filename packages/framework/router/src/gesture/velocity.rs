//! Directional velocity in logical pixels per second. Hardware samples can
//! arrive in bursts and several positions can share one host timestamp.
use nativeview_physics::VelocityTrackerConfig;

const DRAG: VelocityTrackerConfig = VelocityTrackerConfig::DRAG;
const MIN_US: u64 = DRAG.min_dt_ms.as_u64() * 1_000;
const WINDOW_US: u64 = DRAG.pause_reset_ms.as_u64() * 1_000;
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

    fn record(&mut self, next: Mark) {
        if next.us - self.newest().us < MIN_US {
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
        self.marks[(self.head + self.len) % CAPACITY] = next;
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
            self.newest().speed_from(self.marks[self.head])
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
        // Two independent motion marks already describe the release. On
        // shorter traces, the lift can supply the only complete interval.
        if self.len < 2 {
            let speed = if self.len == 1 && us - self.newest().us < MIN_US {
                // The lift shares the final interval. Compare like endpoints
                // of the two groups, in addition to the first-to-first slope.
                let tail = Mark { pos: self.latest, us: self.last_us };
                tail.speed_from(Mark { pos: self.origin_tail, us: self.origin.us })
            } else {
                end.speed_from(self.origin)
            };
            if speed.abs() > self.speed.abs() {
                self.speed = if flipped { -speed } else { speed };
            }
        }
        self.latest = position;
    }
}
