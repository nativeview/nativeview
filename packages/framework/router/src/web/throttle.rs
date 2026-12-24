//! Rate limit for `history.pushState` and `history.replaceState`.

/// Calls that may follow each other without any delay.
const BURST: f64 = 30.0;
/// Time after which one more call is allowed. Safari throws after 100 calls in 30 s, Chrome and
/// Firefox drop calls beyond 200 in 10 s; `BURST` plus one call per interval stays below both.
const INTERVAL_MS: f64 = 450.0;

/// Lets address writes through at once as long as browsers allow it, and holds back the rest. Only
/// the newest one matters, so what waits is replaced by what follows.
#[derive(Debug)]
pub(crate) struct WriteThrottle<W> {
    allowance: f64,
    counted_ms: f64,
    waiting: Option<W>,
    timer_set: bool,
}

/// What the caller of [`WriteThrottle::offer`] has to do.
#[derive(Debug, PartialEq)]
pub(crate) enum Offer<W> {
    /// Write this now.
    Write(W),
    /// Call [`WriteThrottle::woke`] after this many milliseconds.
    WakeIn(f64),
    /// Nothing: a wake-up is already set.
    Wait,
}

impl<W> WriteThrottle<W> {
    pub(crate) fn new(now_ms: f64) -> Self {
        Self { allowance: BURST, counted_ms: now_ms, waiting: None, timer_set: false }
    }

    fn count(&mut self, now_ms: f64) {
        // A clock that jumped back earns nothing and costs nothing.
        let earned = (now_ms - self.counted_ms).max(0.0) / INTERVAL_MS;
        self.allowance = (self.allowance + earned).min(BURST);
        self.counted_ms = now_ms;
    }

    pub(crate) fn offer(&mut self, now_ms: f64, write: W) -> Offer<W> {
        self.count(now_ms);
        if self.allowance >= 1.0 && !self.timer_set {
            self.allowance -= 1.0;
            return Offer::Write(write);
        }
        self.waiting = Some(write);
        if std::mem::replace(&mut self.timer_set, true) {
            Offer::Wait
        } else {
            Offer::WakeIn((1.0 - self.allowance).max(0.0) * INTERVAL_MS)
        }
    }

    /// Takes the write that waits, before leaving the entry it belongs to.
    pub(crate) fn take(&mut self, now_ms: f64) -> Option<W> {
        let write = self.waiting.take();
        if write.is_some() {
            self.wrote(now_ms);
        }
        write
    }

    /// The wake-up of [`Offer::WakeIn`] happened.
    pub(crate) fn woke(&mut self, now_ms: f64) -> Option<W> {
        self.timer_set = false;
        self.take(now_ms)
    }

    /// Another history call was made at `now_ms`; it counts towards the same limit.
    pub(crate) fn wrote(&mut self, now_ms: f64) {
        self.count(now_ms);
        self.allowance -= 1.0;
    }

    /// The write that is held back.
    pub(crate) fn waiting(&self) -> Option<&W> {
        self.waiting.as_ref()
    }

    pub(crate) fn discard(&mut self) {
        self.waiting = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `writes` at the given times and returns every `(time, value)` that reached the browser.
    fn run(times: impl Iterator<Item = f64>) -> Vec<(f64, usize)> {
        let mut t = WriteThrottle::new(0.0);
        let mut wake: Option<f64> = None;
        let mut out = Vec::new();
        for (value, now) in times.enumerate() {
            while let Some(at) = wake.filter(|&at| at <= now) {
                wake = None;
                out.extend(t.woke(at).map(|v| (at, v)));
            }
            match t.offer(now, value) {
                Offer::Write(v) => out.push((now, v)),
                Offer::WakeIn(ms) => wake = Some(now + ms),
                Offer::Wait => {}
            }
        }
        if let Some(at) = wake {
            out.extend(t.woke(at).map(|v| (at, v)));
        }
        out
    }

    fn assert_below_every_limit(writes: &[(f64, usize)]) {
        for (window_ms, limit) in [(10_000.0, 200), (30_000.0, 100)] {
            for (i, start) in writes.iter().enumerate() {
                let n = writes[i..].iter().take_while(|w| w.0 < start.0 + window_ms).count();
                assert!(n < limit, "{n} calls in {window_ms} ms");
            }
        }
    }

    #[test]
    fn what_a_person_does_is_written_at_once() {
        for pause in [450.0, 600.0, 5_000.0] {
            let writes = run((0..500).map(|n| f64::from(n) * pause));
            assert_eq!(writes.len(), 500);
            assert!(writes.iter().enumerate().all(|(n, w)| w.1 == n && w.0 == n as f64 * pause));
        }
        assert_eq!(run((0..20).map(|n| f64::from(n) * 40.0)).len(), 20, "a short burst too");
    }

    #[test]
    fn a_burst_ends_with_the_newest_value() {
        let writes = run((0..500).map(|n| f64::from(n) * 0.5));
        assert_eq!(writes.len(), 31);
        assert_eq!(writes.last().map(|w| w.1), Some(499));
        assert!(writes.last().is_some_and(|w| w.0 < 500.0));
    }

    #[test]
    fn a_held_key_stays_below_every_browser_limit() {
        // 60 changes a second for two minutes, and bursts with every kind of pause in between.
        let writes = run((0..7200).map(|n| f64::from(n) * 1000.0 / 60.0));
        assert_eq!(writes.last().map(|w| w.1), Some(7199));
        assert_below_every_limit(&writes);
        for pause in [100.0, 1_000.0, 7_000.0, 15_000.0] {
            let times = (0..40).flat_map(|b| (0..100).map(move |n| f64::from(b) * (pause + 1_000.0) + f64::from(n) * 10.0));
            assert_below_every_limit(&run(times));
        }
    }

    #[test]
    fn leaving_the_entry_takes_the_waiting_write_once() {
        let mut t = WriteThrottle::new(0.0);
        for n in 0..30 {
            assert_eq!(t.offer(0.0, n), Offer::Write(n));
        }
        assert_eq!(t.offer(0.0, 30), Offer::WakeIn(450.0));
        assert_eq!(t.offer(2.0, 31), Offer::Wait);
        assert_eq!(t.waiting(), Some(&31));
        assert_eq!(t.take(3.0), Some(31));
        assert_eq!(t.woke(450.0), None);
        // The one taken early counted as well.
        assert_eq!(t.offer(450.0, 32), Offer::WakeIn(450.0));
        t.discard();
        assert_eq!(t.woke(900.0), None);
        assert_eq!(t.offer(900.0, 33), Offer::Write(33));
    }

    #[test]
    fn a_clock_that_jumps_back_does_not_freeze_the_address() {
        let mut t = WriteThrottle::new(1_000_000.0);
        for n in 0..30 {
            assert_eq!(t.offer(1_000_000.0, n), Offer::Write(n));
        }
        assert_eq!(t.offer(5.0, 30), Offer::WakeIn(450.0));
    }
}
