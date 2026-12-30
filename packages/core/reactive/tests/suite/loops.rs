//! What a flush does with effects that change what they read themselves.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_reactive::{
    FlushMode, MAX_FLUSH_ROUNDS, Memo, ReactiveRuntime, ScopeId, Signal, create_child_scope, create_effect,
    create_effect_in_scope, dispose_scope, flush, on_post_mount,
};

/// How often something ran.
#[derive(Clone, Default)]
struct Runs(Rc<Cell<usize>>);

impl Runs {
    fn add(&self) {
        self.0.set(self.0.get() + 1);
    }

    fn take(&self) -> usize {
        self.0.take()
    }
}

/// Signals that follow each other, each through an effect of its own. Returns the first and the last.
fn chain(len: usize) -> (Signal<u32>, Signal<u32>) {
    let signals: Vec<_> = (0..=len).map(|_| Signal::new(0_u32)).collect();
    for pair in signals.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        create_effect(move || to.set(from.get()));
    }
    (signals[0], signals[len])
}

/// An effect that runs again and again while `is_on`.
fn endless(is_on: Signal<bool>) -> Runs {
    let (runs, counter) = (Runs::default(), Signal::new(0_u32));
    let ran = runs.clone();
    create_effect(move || {
        ran.add();
        let count = counter.get();
        if is_on.get() {
            counter.set(count + 1);
        }
    });
    runs
}

fn run(test: impl FnOnce()) {
    ReactiveRuntime::with_flush_mode(FlushMode::Manual).run(test);
}

#[test]
fn a_long_way_is_no_loop() {
    run(|| {
        for len in [MAX_FLUSH_ROUNDS - 1, MAX_FLUSH_ROUNDS, MAX_FLUSH_ROUNDS + 1, 400] {
            let (first, last) = chain(len);
            flush();
            first.set(7);
            let result = flush();
            assert_eq!(last.peek(), 7, "{len}");
            assert!(!result.cycle_detected, "{len}");
            assert_eq!((result.passes, result.effects_run), (len, len));
        }
    });
}

#[test]
fn a_loop_takes_nothing_else_with_it() {
    run(|| {
        let is_on = Signal::new(false);
        // Some of them come before it, and some after.
        let (first, last) = chain(3 * MAX_FLUSH_ROUNDS);
        let runs = endless(is_on);
        let (later_first, later_last) = chain(3 * MAX_FLUSH_ROUNDS);
        let doubled = Memo::new(move || last.get() * 2 + later_last.get());
        let seen = Rc::new(Cell::new(0));
        let see = Rc::clone(&seen);
        create_effect(move || see.set(doubled.get()));
        assert!(!flush().cycle_detected);
        runs.take();

        is_on.set(true);
        first.set(5);
        later_first.set(1);
        assert!(flush().cycle_detected);
        assert_eq!(runs.take(), MAX_FLUSH_ROUNDS);
        assert_eq!(seen.get(), 11);
        assert!(!flush().cycle_detected, "nothing is left of it");
        assert_eq!(runs.take(), 0);
    });
}

#[test]
fn effects_that_run_each_other_stop_together() {
    run(|| {
        let (ping, pong) = (Signal::new(0_u32), Signal::new(0_u32));
        let runs = Runs::default();
        let (one, other) = (runs.clone(), runs.clone());
        create_effect(move || {
            one.add();
            pong.set(ping.get() + 1);
        });
        create_effect(move || {
            other.add();
            ping.set(pong.get() + 1);
        });
        let result = flush();
        assert!(result.cycle_detected);
        assert_eq!(runs.take(), result.effects_run);
        assert!((MAX_FLUSH_ROUNDS..=2 * MAX_FLUSH_ROUNDS).contains(&result.effects_run), "{result:?}");
    });
}

/// It says where, so that nobody has to look for it.
#[test]
fn a_loop_is_known_by_the_place_it_was_made_at() {
    run(|| {
        let counter = Signal::new(0_u32);
        create_effect(move || counter.set(counter.get() + 1));
        let line = line!() - 1;
        let result = flush();
        assert!(result.cycle_detected);
        let place = result.cycle_at.map(|place| (place.file().ends_with("loops.rs"), place.line()));
        assert_eq!(place, if cfg!(debug_assertions) { Some((true, line)) } else { None });
    });
}

#[test]
fn what_settles_in_the_last_round_is_no_loop() {
    const ROUNDS: u32 = MAX_FLUSH_ROUNDS as u32;
    run(|| {
        let goal = Signal::new(0_u32);
        let (count, runs) = (Signal::new(0_u32), Runs::default());
        let ran = runs.clone();
        create_effect(move || {
            ran.add();
            let now = count.get();
            if now < goal.get() {
                count.set(now + 1);
            }
        });
        flush();
        runs.take();
        // It runs once for the new goal, and once for each step to it.
        goal.set(ROUNDS - 1);
        assert!(!flush().cycle_detected);
        assert_eq!((runs.take(), count.peek()), (MAX_FLUSH_ROUNDS, ROUNDS - 1));
        // Every flush counts anew.
        goal.set(2 * (ROUNDS - 1));
        assert!(!flush().cycle_detected);
        assert_eq!(count.peek(), 2 * (ROUNDS - 1));
        goal.set(4 * ROUNDS);
        assert!(flush().cycle_detected);
    });
}

#[test]
fn one_that_was_stopped_runs_again_when_something_changes() {
    run(|| {
        let is_on = Signal::new(true);
        let runs = endless(is_on);
        assert!(flush().cycle_detected);
        assert_eq!(runs.take(), MAX_FLUSH_ROUNDS);
        is_on.set(false);
        assert!(!flush().cycle_detected);
        assert_eq!(runs.take(), 1);
        is_on.set(true);
        assert!(flush().cycle_detected);
    });
}

/// Another one can take its number. It starts with a clean record.
#[test]
fn a_new_effect_does_not_answer_for_the_one_before_it() {
    run(|| {
        const LEN: usize = 3 * MAX_FLUSH_ROUNDS;
        let signals: Vec<_> = (0..=LEN).map(|_| Signal::new(false)).collect();
        let (owner, runs) = (Rc::new(Cell::new(None::<ScopeId>)), Runs::default());
        for pair in signals.windows(2) {
            let (from, to, owner, runs) = (pair[0], pair[1], Rc::clone(&owner), runs.clone());
            // Its part takes the place of the one that the effect before it made, and wakes the next one.
            create_effect(move || {
                if !from.get() {
                    return;
                }
                if let Some(before) = owner.take() {
                    dispose_scope(before);
                }
                let scope = create_child_scope(ScopeId::ROOT).expect("a scope");
                owner.set(Some(scope));
                let runs = runs.clone();
                create_effect_in_scope(scope, move || {
                    runs.add();
                    to.set(true);
                });
            });
        }
        flush();
        signals[0].set(true);
        assert!(!flush().cycle_detected);
        assert_eq!((runs.take(), signals[LEN].peek()), (LEN, true));
    });
}

/// A hook can wait for the next one that long as it likes, but not without an end.
#[test]
fn hooks_without_an_end_are_a_loop() {
    fn again(left: usize, runs: Runs) {
        on_post_mount(move || {
            runs.add();
            if left > 0 {
                again(left - 1, runs);
            }
        });
    }
    run(|| {
        let runs = Runs::default();
        again(MAX_FLUSH_ROUNDS - 1, runs.clone());
        assert!(!flush().cycle_detected);
        assert_eq!(runs.take(), MAX_FLUSH_ROUNDS);
        again(usize::MAX, runs.clone());
        let result = flush();
        assert!(result.cycle_detected);
        assert_eq!((runs.take(), result.cycle_at), (MAX_FLUSH_ROUNDS, None));
    });
}
