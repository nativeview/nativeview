//! Canonical controlled-text echo-suppression and explicit `value_gen` reset state machine
//! ([`ControlledText`]) plus single-sourced cross-language policy ([`TEXT_INPUT_CONTROLLED_POLICY`]).
//!
//! ## Protocol
//!
//! - **Same-generation publish** (`!synced` or `value_gen == last_value_gen`):
//!   - Unrelated frames carrying an unchanged `app_value` return `false` without touching the
//!     in-flight echo queue (preventing `A -> B -> A` races from evicting delayed echoes).
//!   - A value matching an in-flight local user edit (bounded FIFO of [`TEXT_INPUT_MAX_IN_FLIGHT`]
//!     entries) absorbs that echo prefix and preserves newer user typing.
//!   - Any other change updates `dispatched`, clears the echo queue, and requests a host write
//!     when `value != shown`.
//! - **Changed-generation publish** (`synced && value_gen != last_value_gen`):
//!   - Unconditional explicit application reset (wrapping 32-bit comparison).
//!   - Bypasses and clears the in-flight echo queue, resets `dispatched` and `app_value` to
//!     `value`, and requests a host write whenever `value != shown` — even when `value` equals
//!     an earlier locally emitted edit or the previous `app_value`.

use std::collections::VecDeque;

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Controlled-text echo queue limits shared across native host leaves for `nv.text_input`.
    pub policy TEXT_INPUT_CONTROLLED_POLICY = "text-input-controlled" in PolicyHome::Module("text-input"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/text-input/cxx/include/nv/text_input/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/text-input/apple/Sources/NativeViewTextInputApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/text-input/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/text-input/dart/lib/",
        },
    ];
    /// Maximum number of in-flight user edits tracked for same-generation echo suppression.
    pub const TEXT_INPUT_MAX_IN_FLIGHT: usize = 32;
}

/// Canonical controlled-text state machine shared by Rust/Web and mirrored in C++, Swift, Java,
/// and Dart host leaves.
#[derive(Debug, Clone, Default)]
pub struct ControlledText {
    app_value: String,
    dispatched: String,
    in_flight: VecDeque<String>,
    last_value_gen: u32,
    synced: bool,
    pending: Option<(String, u32)>,
}

impl ControlledText {
    /// Creates an unsynced controlled-text tracker with empty initial state.
    #[must_use]
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Last value published by the application.
    #[must_use]
    #[inline]
    pub fn app_value(&self) -> &str {
        &self.app_value
    }

    /// Last text dispatched as a user edit or written by the host.
    #[must_use]
    #[inline]
    pub fn dispatched(&self) -> &str {
        &self.dispatched
    }

    /// Last `nv.text_input.value_gen` observed.
    #[must_use]
    #[inline]
    pub const fn last_value_gen(&self) -> u32 {
        self.last_value_gen
    }

    /// Whether an initial publish or baseline sync has been observed.
    #[must_use]
    #[inline]
    pub const fn is_synced(&self) -> bool {
        self.synced
    }

    /// Whether an app publish was deferred while IME composition is active.
    #[must_use]
    #[inline]
    pub const fn has_pending_publish(&self) -> bool {
        self.pending.is_some()
    }

    /// Returns the deferred `(value, value_gen)` queued during active IME composition, if any.
    #[must_use]
    #[inline]
    pub fn pending_publish(&self) -> Option<(&str, u32)> {
        self.pending.as_ref().map(|(v, g)| (v.as_str(), *g))
    }

    /// Records an app publish received while IME composition is active without advancing
    /// [`Self::app_value`] or [`Self::last_value_gen`] until composition ends or cancels.
    #[inline]
    pub fn defer_app_value(&mut self, value: &str, value_gen: u32) {
        self.pending = Some((value.to_owned(), value_gen));
    }

    /// Drops any app publish deferred during active IME composition.
    #[inline]
    pub fn clear_pending_publish(&mut self) {
        self.pending = None;
    }

    /// Records a committed local user edit; returns `true` when `text` differs from
    /// [`Self::dispatched`] and should be emitted as `TextInputEvent::Change`.
    pub fn user_edited(&mut self, text: &str) -> bool {
        if text == self.dispatched {
            return false;
        }
        self.dispatched.clear();
        self.dispatched.push_str(text);
        self.clear_pending_publish();
        if self.in_flight.len() >= TEXT_INPUT_MAX_IN_FLIGHT {
            self.in_flight.pop_front();
        }
        self.in_flight.push_back(text.to_owned());
        true
    }

    fn app_published_inner(&mut self, value: &str, shown: Option<&str>, value_gen: u32) -> bool {
        let differs_from_shown = |dispatched: &str| shown.unwrap_or(dispatched) != value;
        self.clear_pending_publish();
        if self.synced && value_gen != self.last_value_gen {
            self.last_value_gen = value_gen;
            let write = differs_from_shown(&self.dispatched);
            self.dispatched.clear();
            self.dispatched.push_str(value);
            self.in_flight.clear();
            self.app_value.clear();
            self.app_value.push_str(value);
            return write;
        }
        self.last_value_gen = value_gen;

        if self.synced && value == self.app_value {
            return false;
        }

        let mut write = false;
        if let Some(idx) = self.in_flight.iter().position(|e| e == value) {
            self.in_flight.drain(..=idx);
        } else if !self.synced || differs_from_shown(&self.dispatched) {
            self.dispatched.clear();
            self.dispatched.push_str(value);
            self.in_flight.clear();
            write = true;
        }
        self.app_value.clear();
        self.app_value.push_str(value);
        self.synced = true;
        write
    }

    /// Decides whether the host must write `value` into the widget while it currently displays
    /// `shown`.
    ///
    /// When `value_gen` changes after the initial sync, the app explicitly requested a controlled
    /// reset: in-flight echoes are discarded without matching, `dispatched` and `app_value` reset
    /// to `value`, and `true` is returned whenever `value != shown`. When `value_gen` is unchanged,
    /// in-flight echoes are absorbed so delayed echoes never clobber newer user typing.
    #[inline]
    pub fn app_published(&mut self, value: &str, shown: &str, value_gen: u32) -> bool {
        self.app_published_inner(value, Some(shown), value_gen)
    }

    /// Variant of [`Self::app_published`] for callers without a separate live widget text read
    /// (treating [`Self::dispatched`] as the currently displayed string without allocating).
    #[inline]
    pub fn app_published_assuming_dispatched(&mut self, value: &str, value_gen: u32) -> bool {
        self.app_published_inner(value, None, value_gen)
    }

    /// Replays a publish deferred during active IME composition once composition ends without
    /// emitting a new user edit; returns `true` when [`Self::app_value`] must be written into the
    /// widget.
    pub fn replay_pending_publish(&mut self, shown: &str) -> bool {
        let Some((value, value_gen)) = self.pending.take() else {
            return false;
        };
        self.app_published(&value, shown, value_gen)
    }

    /// Reconciles a synchronous app verdict (and optional `value_gen`) after dispatching an edit;
    /// returns `true` when `value` must be written back to the widget (transformed or rejected).
    pub fn app_answered(&mut self, value: &str, value_gen: Option<u32>) -> bool {
        self.clear_pending_publish();
        if let Some(vgen) = value_gen {
            self.last_value_gen = vgen;
        }
        self.synced = true;
        self.in_flight.clear();
        let write = value != self.dispatched;
        if write {
            self.dispatched.clear();
            self.dispatched.push_str(value);
        }
        self.app_value.clear();
        self.app_value.push_str(value);
        write
    }

    /// Synchronizes both `app_value` and `dispatched` baselines (e.g. after SSR hydration
    /// reconciliation or element retagging) and clears any in-flight echoes.
    pub fn sync_baseline(&mut self, value: &str, value_gen: Option<u32>) {
        self.clear_pending_publish();
        if let Some(vgen) = value_gen {
            self.last_value_gen = vgen;
        }
        self.in_flight.clear();
        if self.dispatched != value {
            self.dispatched.clear();
            self.dispatched.push_str(value);
        }
        if self.app_value != value {
            self.app_value.clear();
            self.app_value.push_str(value);
        }
        self.synced = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controlled_text_shared_trace_value_gen_echo_ime_and_fifo_overflow() {
        assert_eq!(TEXT_INPUT_MAX_IN_FLIGHT, 32);
        assert!(
            TEXT_INPUT_CONTROLLED_POLICY
                .constants
                .iter()
                .any(|c| c.name == "TEXT_INPUT_MAX_IN_FLIGHT")
        );

        // 1. Same-generation delayed echo: A@0 -> user B -> user C -> app B@0 preserves C.
        let mut same_gen = ControlledText::new();
        assert!(same_gen.app_published("A", "", 0));
        assert!(same_gen.user_edited("B"));
        assert!(same_gen.user_edited("C"));
        assert!(!same_gen.app_published("B", "C", 0), "same-gen delayed echo absorbed");
        assert_eq!(same_gen.app_value(), "B");
        assert_eq!(same_gen.dispatched(), "C");
        assert!(!same_gen.app_published("C", "C", 0), "latest echo absorbed");
        assert!(same_gen.app_published("D", "C", 0), "genuine external change writes");

        // 2. Explicit generation-bumped reset to intermediate edit: A@0 -> user B -> user C -> app B@1
        //    unconditionally resets to B and clears the echo queue.
        let mut reset = ControlledText::new();
        assert!(reset.app_published("A", "", 0));
        assert!(reset.user_edited("B"));
        assert!(reset.user_edited("C"));
        assert!(
            reset.app_published("B", "C", 1),
            "bumped value_gen must unconditionally reset even to an in-flight edit"
        );
        assert_eq!(reset.app_value(), "B");
        assert_eq!(reset.dispatched(), "B");
        assert_eq!(reset.last_value_gen(), 1);
        assert!(
            reset.app_published("C", "B", 1),
            "cleared echo queue must not absorb C after reset"
        );

        // 3. ABA & repeated resets: A@0 -> user B -> app B@1 -> user C -> app B@2.
        let mut rep = ControlledText::new();
        assert!(rep.app_published("A", "", 0));
        assert!(rep.user_edited("B"));
        assert!(!rep.app_published("B", "B", 1), "already showing B, no redundant write");
        assert_eq!(rep.last_value_gen(), 1);
        assert!(rep.user_edited("C"));
        assert!(rep.app_published("B", "C", 2), "repeated reset to B@2 writes");
        assert_eq!(rep.app_value(), "B");
        assert_eq!(rep.dispatched(), "B");
        assert_eq!(rep.last_value_gen(), 2);

        // Same-gen A -> B -> A unrelated-frame echo race still preserves delayed echo B.
        let mut aba = ControlledText::new();
        assert!(aba.app_published("A", "", 0));
        assert!(aba.user_edited("B"));
        assert!(aba.user_edited("A"));
        assert!(!aba.app_published("A", "A", 0));
        assert!(!aba.app_published("B", "A", 0));
        assert!(!aba.app_published("A", "A", 0));
        assert!(aba.app_published("C", "A", 0));

        // 4. u32 wraparound: u32::MAX -> 0 -> 1.
        let mut wrap = ControlledText::new();
        assert!(wrap.app_published("init", "", u32::MAX));
        assert!(wrap.user_edited("typed"));
        assert!(wrap.app_published("init", "typed", 0));
        assert_eq!(wrap.last_value_gen(), 0);
        assert!(wrap.user_edited("typed2"));
        assert!(wrap.app_published("init", "typed2", 1));
        assert_eq!(wrap.last_value_gen(), 1);

        // 5. IME composition + deferred value_gen bump to intermediate edit:
        //    cancel replays reset to B; commit clears pending without advancing gen.
        let mut comp = ControlledText::new();
        assert!(comp.app_published("A", "", 0));
        assert!(comp.user_edited("B"));
        assert!(comp.user_edited("C"));
        comp.defer_app_value("B", 1);
        assert!(comp.has_pending_publish());
        assert_eq!(comp.last_value_gen(), 0);
        assert!(comp.replay_pending_publish("C"), "cancel replays bumped reset to B");
        assert_eq!(comp.app_value(), "B");
        assert_eq!(comp.last_value_gen(), 1);
        assert!(!comp.has_pending_publish());

        comp.defer_app_value("server", 2);
        assert!(comp.user_edited("committed"));
        assert!(!comp.has_pending_publish());
        assert_eq!(comp.last_value_gen(), 1);
        assert!(comp.app_published("server", "committed", 2));
        assert_eq!(comp.last_value_gen(), 2);

        // 6. >32-edit FIFO overflow: e0 evicted, e1..e32 remain in flight at same gen,
        //    but bumped value_gen still resets to e1 immediately.
        let mut fifo = ControlledText::new();
        assert!(fifo.app_published("", "", 0));
        for i in 0..=TEXT_INPUT_MAX_IN_FLIGHT {
            assert!(fifo.user_edited(&format!("e{i}")));
        }
        assert!(!fifo.app_published("e1", "e32", 0), "e1 still in flight at same gen");
        assert!(!fifo.app_published("e32", "e32", 0), "e32 still in flight at same gen");
        assert!(fifo.app_published("reset", "e32", 0));

        let mut fifo_gen = ControlledText::new();
        assert!(fifo_gen.app_published("", "", 0));
        for i in 0..=TEXT_INPUT_MAX_IN_FLIGHT {
            assert!(fifo_gen.user_edited(&format!("e{i}")));
        }
        assert!(
            fifo_gen.app_published("e1", "e32", 1),
            "bumped value_gen resets even to in-flight e1"
        );
        assert_eq!(fifo_gen.app_value(), "e1");
        assert_eq!(fifo_gen.dispatched(), "e1");
    }

    #[test]
    fn app_published_assuming_dispatched_matches_explicit_shown_and_zero_alloc_steady_state() {
        let mut a = ControlledText::new();
        let mut b = ControlledText::new();

        // Initial sync writes on both variants.
        assert_eq!(a.app_published("hello", "", 0), b.app_published_assuming_dispatched("hello", 0));
        assert!(b.is_synced());
        assert_eq!(a.app_value(), b.app_value());
        assert_eq!(a.dispatched(), b.dispatched());

        // Same-gen user edit + delayed echo absorption matches across both variants.
        assert!(a.user_edited("hello!"));
        assert!(b.user_edited("hello!"));
        assert!(a.user_edited("hello!!"));
        assert!(b.user_edited("hello!!"));
        assert!(!a.app_published("hello!", "hello!!", 0));
        assert!(!b.app_published_assuming_dispatched("hello!", 0));
        assert!(!a.app_published("hello!!", "hello!!", 0));
        assert!(!b.app_published_assuming_dispatched("hello!!", 0));

        // Explicit value_gen bump resets even when value matches an in-flight edit or wraps u32::MAX -> 0.
        assert!(a.user_edited("draft"));
        assert!(b.user_edited("draft"));
        assert!(a.app_published("hello!!", "draft", u32::MAX));
        assert!(b.app_published_assuming_dispatched("hello!!", u32::MAX));
        assert!(!b.app_published_assuming_dispatched("hello!!", 0));
        assert_eq!(b.last_value_gen(), 0);
        assert!(b.user_edited("typed"));
        assert!(b.app_published_assuming_dispatched("hello!!", 1));
        assert_eq!(b.dispatched(), "hello!!");

        // Steady-state unchanged same-gen publish allocates nothing.
        let (wrote, allocs) = nativeview_test_support::count_allocs(|| {
            let mut changed = false;
            for _ in 0..64 {
                changed |= b.app_published_assuming_dispatched("hello!!", 1);
                changed |= a.app_published("hello!!", "hello!!", u32::MAX);
            }
            changed
        });
        assert!(!wrote);
        assert_eq!(allocs, 0, "steady-state unchanged app_published must allocate 0 times");
    }
}
