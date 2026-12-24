//! The order in which changes reach the browser's history.
//!
//! `history.go` arrives later, while `pushState` and `replaceState` act on the entry shown at that
//! moment; and browsers refuse changes that come too fast. So what is asked for goes through an
//! [`Outbox`], which says when to do it.

use std::collections::VecDeque;

use super::throttle::{Offer, WriteThrottle};

/// A `history.go` whose `popstate` did not arrive after this long went nowhere.
const GO_TIMEOUT_MS: f64 = 5000.0;

/// Something to do in the browser now.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Act<W> {
    /// Add an entry.
    Push(W),
    /// Change the current entry.
    Replace(W),
    /// `history.go`.
    Go(isize),
    /// Call [`Outbox::woke`] after this many milliseconds.
    WakeIn(f64),
}

#[derive(Debug)]
pub(crate) struct Outbox<W> {
    throttle: WriteThrottle<W>,
    /// Start of a `history.go` that has not arrived.
    going_since: Option<f64>,
    /// What follows it, in order. Never [`Act::WakeIn`].
    held: VecDeque<Act<W>>,
}

impl<W> Outbox<W> {
    pub(crate) fn new(now_ms: f64) -> Self {
        Self { throttle: WriteThrottle::new(now_ms), going_since: None, held: VecDeque::new() }
    }

    /// Whether a `history.go` is under way.
    pub(crate) fn is_going(&self, now_ms: f64) -> bool {
        self.going_since.is_some_and(|at| (now_ms - at).abs() < GO_TIMEOUT_MS)
    }

    /// The newest write the current entry will have, if the browser does not have it yet.
    pub(crate) fn pending(&self) -> Option<&W> {
        match self.held.back() {
            Some(Act::Push(write) | Act::Replace(write)) => Some(write),
            Some(_) => None,
            None => self.throttle.waiting(),
        }
    }

    /// Asks for a push, a replace, or a step.
    pub(crate) fn ask(&mut self, now_ms: f64, act: Act<W>, run: &mut impl FnMut(Act<W>)) {
        if self.going_since.is_some() && !self.is_going(now_ms) {
            self.arrived(now_ms, run);
        }
        if self.going_since.is_some() {
            self.held.push_back(act);
        } else {
            self.act(now_ms, act, run);
        }
    }

    fn act(&mut self, now_ms: f64, act: Act<W>, run: &mut impl FnMut(Act<W>)) {
        match act {
            Act::Replace(write) => match self.throttle.offer(now_ms, write) {
                Offer::Write(write) => run(Act::Replace(write)),
                Offer::WakeIn(ms) => run(Act::WakeIn(ms)),
                Offer::Wait => {}
            },
            Act::Push(write) => {
                self.leaves(now_ms, run);
                self.throttle.wrote(now_ms);
                run(Act::Push(write));
            }
            Act::Go(delta) => {
                self.leaves(now_ms, run);
                self.going_since = Some(now_ms);
                run(Act::Go(delta));
            }
            Act::WakeIn(_) => {}
        }
    }

    /// The current entry is about to be left: a write that waits is made now.
    fn leaves(&mut self, now_ms: f64, run: &mut impl FnMut(Act<W>)) {
        if let Some(write) = self.throttle.take(now_ms) {
            run(Act::Replace(write));
        }
    }

    /// The browser shows another entry (`popstate`).
    pub(crate) fn arrived(&mut self, now_ms: f64, run: &mut impl FnMut(Act<W>)) {
        self.going_since = None;
        // The entry it was meant for is no longer the current one.
        self.throttle.discard();
        while self.going_since.is_none()
            && let Some(act) = self.held.pop_front()
        {
            self.act(now_ms, act, run);
        }
    }

    /// The wake-up of [`Act::WakeIn`].
    pub(crate) fn woke(&mut self, now_ms: f64, run: &mut impl FnMut(Act<W>)) {
        if let Some(write) = self.throttle.woke(now_ms) {
            run(Act::Replace(write));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A browser whose steps take a while.
    struct Browser {
        entries: Vec<u32>,
        at: usize,
        /// Steps under way, and when they arrive.
        steps: VecDeque<(f64, isize)>,
        wake: Option<f64>,
        now: f64,
        delay: f64,
        outbox: Outbox<u32>,
    }

    impl Browser {
        fn new(delay: f64) -> Self {
            Self { entries: vec![0], at: 0, steps: VecDeque::new(), wake: None, now: 0.0, delay, outbox: Outbox::new(0.0) }
        }

        fn with(&mut self, f: impl FnOnce(&mut Outbox<u32>, f64, &mut Vec<Act<u32>>)) {
            let mut acts = Vec::new();
            f(&mut self.outbox, self.now, &mut acts);
            for act in acts {
                match act {
                    Act::Push(write) => {
                        self.entries.truncate(self.at + 1);
                        self.entries.push(write);
                        self.at += 1;
                    }
                    Act::Replace(write) => self.entries[self.at] = write,
                    Act::Go(delta) => self.steps.push_back((self.now + self.delay, delta)),
                    Act::WakeIn(ms) => self.wake = Some(self.now + ms),
                }
            }
        }

        fn ask(&mut self, act: Act<u32>) {
            self.with(|outbox, now, acts| outbox.ask(now, act, &mut |a| acts.push(a)));
        }

        /// The user presses Back or Forward.
        fn user_goes(&mut self, delta: isize) {
            self.at = self.at.saturating_add_signed(delta).min(self.entries.len() - 1);
            self.with(|outbox, now, acts| outbox.arrived(now, &mut |a| acts.push(a)));
        }

        fn wait(&mut self, ms: f64) {
            let end = self.now + ms;
            loop {
                let step = self.steps.front().map(|s| s.0).filter(|&at| at <= end);
                let wake = self.wake.filter(|&at| at <= end && step.is_none_or(|s| at < s));
                if let Some(at) = wake {
                    (self.now, self.wake) = (at, None);
                    self.with(|outbox, now, acts| outbox.woke(now, &mut |a| acts.push(a)));
                } else if let Some(at) = step {
                    let (_, delta) = self.steps.pop_front().expect("a step");
                    self.now = at;
                    self.user_goes(delta);
                } else {
                    self.now = end;
                    return;
                }
            }
        }
    }

    #[test]
    fn everything_asked_for_happens_in_order_however_slow_the_browser_is() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut below = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 9) % n
        };
        for _ in 0..500 {
            let mut browser = Browser::new([0.0, 3.0, 40.0, 900.0][below(4) as usize]);
            let (mut entries, mut at) = (vec![0u32], 0usize);
            for value in 1..=(5 + below(80) as u32) {
                match below(6) {
                    0 => {
                        browser.ask(Act::Push(value));
                        entries.truncate(at + 1);
                        entries.push(value);
                        at += 1;
                    }
                    1 if at > 0 => {
                        browser.ask(Act::Go(-1));
                        at -= 1;
                    }
                    2 if at + 1 < entries.len() => {
                        browser.ask(Act::Go(1));
                        at += 1;
                    }
                    _ => {
                        browser.ask(Act::Replace(value));
                        entries[at] = value;
                    }
                }
                if browser.outbox.pending().is_none() && !browser.outbox.is_going(browser.now) {
                    assert_eq!(browser.entries[browser.at], entries[at]);
                }
                browser.wait([0.0, 1.0, 20.0, 500.0][below(4) as usize]);
            }
            browser.wait(200_000.0);
            assert_eq!((browser.entries, browser.at), (entries, at));
        }
    }

    #[test]
    fn a_write_that_waits_never_reaches_the_entry_the_user_went_to() {
        let mut browser = Browser::new(0.0);
        browser.ask(Act::Push(1));
        for value in 2..60 {
            browser.ask(Act::Replace(value));
        }
        assert!(browser.outbox.pending().is_some());
        browser.user_goes(-1);
        browser.wait(10_000.0);
        assert_eq!((browser.entries[0], browser.at), (0, 0));
    }

    #[test]
    fn a_step_that_goes_nowhere_does_not_hold_up_what_follows_for_ever() {
        let mut browser = Browser::new(f64::INFINITY);
        browser.ask(Act::Go(-1));
        browser.ask(Act::Replace(1));
        assert_eq!((browser.entries[0], browser.outbox.pending()), (0, Some(&1)));
        browser.wait(GO_TIMEOUT_MS);
        browser.ask(Act::Replace(2));
        assert_eq!(browser.entries[0], 2);
    }
}
