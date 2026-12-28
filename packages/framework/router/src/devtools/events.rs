//! Bounded navigation & guard telemetry event ring buffer (`devtools` feature).

use std::collections::VecDeque;
use std::fmt;

use crate::guard::{GuardChain, GuardOutcome};
use crate::route::Routable;
use crate::stack::{NavigationAction, NavigationError};

/// Default maximum number of navigation/guard events retained in [`RouterEventLog`].
pub const DEFAULT_EVENT_LOG_CAPACITY: usize = 128;

/// Classification of a navigation or guard event recorded in [`RouterEventLog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RouterEventKind {
    /// Pushed a new route onto the history stack.
    Push,
    /// Replaced the current route entry in place (or switched tabs).
    Replace,
    /// Popped one or more routes from the history stack.
    Pop,
    /// Stepped backward through history without truncating forward entries.
    Back,
    /// Stepped forward through preserved history entries.
    Forward,
    /// Opened a modal overlay route.
    ModalPush,
    /// Dismissed one or more modal overlay routes.
    ModalPop,
    /// Applied an inbound deep-link route.
    DeepLink,
    /// A navigation guard redirected a candidate route to a different destination.
    GuardRedirect,
    /// A navigation guard blocked a transition or detected a redirect cycle.
    GuardReject,
}

impl RouterEventKind {
    /// Returns a stable short label for UI badges and headless plugin snapshots.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Push => "Push",
            Self::Replace => "Replace",
            Self::Pop => "Pop",
            Self::Back => "Back",
            Self::Forward => "Forward",
            Self::ModalPush => "ModalPush",
            Self::ModalPop => "ModalPop",
            Self::DeepLink => "DeepLink",
            Self::GuardRedirect => "GuardRedirect",
            Self::GuardReject => "GuardReject",
        }
    }
}

impl fmt::Display for RouterEventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One recorded navigation or guard event stored inside [`RouterEventLog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterHistoryEvent {
    /// Monotonically increasing event sequence number (`>= 1`).
    pub seq: u64,
    /// Transition or guard event classification.
    pub kind: RouterEventKind,
    /// Canonical path active prior to the event (or requested route on redirect).
    pub from_path: String,
    /// Canonical target/resulting path for the event.
    pub to_path: String,
    /// Optional human-readable diagnostic context (e.g. redirect hops, guard reason, tab id).
    pub detail: String,
}

/// Bounded ring buffer of [`RouterHistoryEvent`] records attached to router state when the
/// `devtools` feature is enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterEventLog {
    events: VecDeque<RouterHistoryEvent>,
    capacity: usize,
    next_seq: u64,
}

impl Default for RouterEventLog {
    fn default() -> Self {
        Self::new()
    }
}

impl RouterEventLog {
    /// Creates an empty event log with [`DEFAULT_EVENT_LOG_CAPACITY`].
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_EVENT_LOG_CAPACITY)
    }

    /// Creates an empty event log bounded to `capacity.max(1)` entries.
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            events: VecDeque::with_capacity(cap.min(32)),
            capacity: cap,
            next_seq: 1,
        }
    }

    /// Appends one event, evicting the oldest entry if the ring buffer is at capacity.
    pub fn record(
        &mut self,
        kind: RouterEventKind,
        from_path: impl Into<String>,
        to_path: impl Into<String>,
        detail: impl Into<String>,
    ) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        if self.events.len() >= self.capacity {
            self.events.pop_front();
        }
        self.events.push_back(RouterHistoryEvent {
            seq,
            kind,
            from_path: from_path.into(),
            to_path: to_path.into(),
            detail: detail.into(),
        });
        seq
    }

    /// Clears all retained events while preserving monotonic sequence numbering.
    pub fn clear(&mut self) {
        self.events.clear();
    }

    /// Returns the underlying oldest-to-newest event ring buffer.
    #[inline]
    pub fn events(&self) -> &VecDeque<RouterHistoryEvent> {
        &self.events
    }

    /// Iterates over retained events from oldest to newest.
    #[inline]
    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, RouterHistoryEvent> {
        self.events.iter()
    }

    /// Returns a cloned snapshot vector ordered oldest-to-newest.
    pub fn snapshot_vec(&self) -> Vec<RouterHistoryEvent> {
        self.events.iter().cloned().collect()
    }

    /// Returns the number of currently retained events.
    #[inline]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` when no events are retained.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Returns the configured ring-buffer capacity.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the sequence number of the most recently recorded event (`0` if never recorded).
    #[inline]
    pub fn last_seq(&self) -> u64 {
        self.next_seq.saturating_sub(1)
    }

    /// Mirrors any events recorded in `source` with `seq > after_seq` into `self`.
    pub(crate) fn mirror_since(
        &mut self,
        source: &RouterEventLog,
        after_seq: u64,
        tab_id: Option<&str>,
    ) {
        for ev in source.iter() {
            if ev.seq > after_seq {
                let detail = match tab_id {
                    Some(tid) if !tid.is_empty() => {
                        if ev.detail.is_empty() {
                            format!("tab: {tid}")
                        } else {
                            format!("tab: {tid} | {}", ev.detail)
                        }
                    }
                    _ => ev.detail.clone(),
                };
                self.record(ev.kind, ev.from_path.clone(), ev.to_path.clone(), detail);
            }
        }
    }

    /// Evaluates `guards` and records [`RouterEventKind::GuardRedirect`] or
    /// [`RouterEventKind::GuardReject`] telemetry automatically.
    pub(crate) fn evaluate_guards<R: Routable>(
        &mut self,
        guards: &GuardChain<R>,
        from: Option<&R>,
        target: R,
        action: NavigationAction,
    ) -> Result<(R, usize), NavigationError> {
        if guards.is_empty() {
            return Ok((target, 0));
        }
        let req_path = target.to_path();
        match guards.evaluate(from, target, action) {
            GuardOutcome::Allowed(r) => Ok((r, 0)),
            GuardOutcome::Redirected { route, hops } => {
                self.record(
                    RouterEventKind::GuardRedirect,
                    req_path,
                    route.to_path(),
                    format!("redirected ({hops} hop(s)) during {action:?}"),
                );
                Ok((route, hops))
            }
            GuardOutcome::Blocked => {
                let from_path = from.map(Routable::to_path).unwrap_or_default();
                self.record(
                    RouterEventKind::GuardReject,
                    from_path,
                    req_path,
                    format!("blocked by guard ({action:?})"),
                );
                Err(NavigationError::Blocked)
            }
            GuardOutcome::Forbidden => {
                let from_path = from.map(Routable::to_path).unwrap_or_default();
                self.record(
                    RouterEventKind::GuardReject,
                    from_path,
                    req_path,
                    format!("forbidden (403) by guard ({action:?})"),
                );
                Err(NavigationError::Forbidden)
            }
            GuardOutcome::RedirectCycle { hops } => {
                let from_path = from.map(Routable::to_path).unwrap_or_default();
                self.record(
                    RouterEventKind::GuardReject,
                    from_path,
                    req_path,
                    format!("redirect cycle after {hops} hop(s) ({action:?})"),
                );
                Err(NavigationError::RedirectCycle { hops })
            }
        }
    }
}
