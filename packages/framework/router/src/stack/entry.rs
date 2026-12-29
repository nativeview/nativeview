//! History entries, transitions and navigation errors.

use std::fmt;

use crate::route::Routable;

use super::views::Views;

pub use crate::spec::NavigationAction;

/// Errors returned when a navigation transition is rejected or out of bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationError {
    /// A synchronous guard returned [`crate::GuardDecision::Block`].
    Blocked,
    /// A synchronous guard returned [`crate::GuardDecision::Forbidden`] (HTTP 403 semantics).
    Forbidden,
    /// A [`use_leave_guard`](crate::use_leave_guard) asks first. Nothing has changed;
    /// [`LeaveAttempt::proceed`](crate::LeaveAttempt::proceed) goes there.
    Held,
    /// A guard redirect chain hit a cycle or exceeded the hop limit.
    RedirectCycle {
        /// Number of redirect hops executed before aborting.
        hops: usize,
    },
    /// Cannot pop when already at the root entry (`cursor == 0`).
    CannotPopRoot,
    /// `go(delta)` stepped outside `[0, history_len)`.
    HistoryOutOfBounds {
        /// Current history cursor index.
        cursor: usize,
        /// Total length of the history entries slice.
        len: usize,
        /// Requested signed delta.
        delta: isize,
    },
    /// Attempted to dismiss a modal when the modal overlay stack is empty.
    NoActiveModal,
    /// The view that wanted to change the route is no longer the one shown.
    NotShown,
    /// Tab key/index/id did not match any registered tab.
    UnknownTab,
    /// Tab router was constructed with an empty tab list or unknown initial tab.
    InvalidTabConfig(&'static str),
    /// `pop_to` did not find a matching route entry in the active stack.
    RouteNotFound,
    /// `replace_stack` / `reset` was called with an empty route list.
    EmptyStack,
}

impl fmt::Display for NavigationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blocked => write!(f, "navigation blocked by guard"),
            Self::Forbidden => write!(f, "navigation forbidden (403)"),
            Self::Held => write!(f, "a leave guard asks first"),
            Self::RedirectCycle { hops } => {
                write!(f, "navigation guard redirect cycle detected after {hops} hop(s)")
            }
            Self::CannotPopRoot => write!(f, "cannot pop root route entry"),
            Self::HistoryOutOfBounds { cursor, len, delta } => {
                write!(
                    f,
                    "history delta {delta} out of bounds for cursor {cursor} (len {len})"
                )
            }
            Self::NoActiveModal => write!(f, "no active modal to dismiss"),
            Self::NotShown => write!(f, "the view is not shown"),
            Self::UnknownTab => write!(f, "unknown tab key or index"),
            Self::InvalidTabConfig(msg) => write!(f, "invalid tab router configuration: {msg}"),
            Self::RouteNotFound => write!(f, "target route not found in history stack"),
            Self::EmptyStack => write!(f, "navigation stack cannot be replaced with an empty list"),
        }
    }
}

impl std::error::Error for NavigationError {}

/// Authoritative directional classification of a navigation transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NavDirection {
    /// Moving deeper / forward in history (push, deep-link, forward `go`, modal open).
    Forward,
    /// Moving back in history (pop, pop-to-root, pop-to, pop-n, browser back, modal dismiss).
    Backward,
    /// In-place replacement, stack reset, tab switch, or passive snapshot.
    #[default]
    Replace,
}

/// How a change of the current address is recorded in history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HistoryMode {
    /// Change the current entry (a selection, a filter): Back leaves the view.
    #[default]
    Replace,
    /// Add an entry (a tab, a panel): Back undoes the change.
    Push,
}

/// One committed entry on a router history stack or modal overlay stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteEntry<R> {
    /// Monotonically increasing identifier unique within this router instance.
    pub entry_id: u64,
    /// Typed route payload.
    pub route: R,
    /// Optional per-instance identity key (`get_id`) distinguishing separate entries/slots.
    pub instance_id: Option<String>,
    /// The views shown at each level. Entries with the same path (and matching `instance_id`)
    /// share them, so moving between them rebuilds nothing.
    pub views: Views,
}

impl<R: Routable> RouteEntry<R> {
    /// Entry `entry_id` for `route`, sharing the views it has in common with `from`.
    pub(crate) fn following(entry_id: u64, route: R, from: Option<&Self>) -> Self {
        let instance_id = route.route_instance_id().map(std::borrow::Cow::into_owned);
        Self::following_with_id(entry_id, route, instance_id, from)
    }

    /// Entry `entry_id` for `route` with explicit resolved `instance_id`.
    pub(crate) fn following_with_id(
        entry_id: u64,
        route: R,
        instance_id: Option<String>,
        from: Option<&Self>,
    ) -> Self {
        let views = from.map_or_else(
            || Views::of_with_id(&route, instance_id.as_deref(), &[], entry_id),
            |prev| {
                prev.views.then_with_id(
                    &route,
                    prev.instance_id.as_deref(),
                    instance_id.as_deref(),
                    entry_id,
                )
            },
        );
        Self {
            entry_id,
            route,
            instance_id,
            views,
        }
    }

    /// Returns the optional per-instance identity key (`get_id`) of this entry.
    #[inline]
    pub fn route_instance_id(&self) -> Option<&str> {
        self.instance_id.as_deref()
    }

    /// What is kept for this entry (scroll offsets) is kept under this: the entry and its view.
    pub(crate) fn state_key(&self) -> u64 {
        nativeview_hash::xxh64(
            &self.entry_id.to_le_bytes(),
            self.views.last().map_or(0, |v| v.get()),
        )
    }
}

/// Summary of a committed router transition, ready for [`crate::NavPacket`] channel broadcast or UI sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationTransition<R> {
    /// Transition kind that occurred.
    pub action: NavigationAction,
    /// Authoritative transition direction (`Forward`, `Backward`, or `Replace`).
    pub direction: NavDirection,
    /// Unique history/modal entry identifier.
    pub entry_id: u64,
    /// Resulting active route after guards resolved.
    pub route: R,
    /// Views the entry shows ([`RouteEntry::views`]).
    pub views: Views,
    /// Active stack depth from root through cursor (`>= 1`).
    pub stack_depth: u32,
    /// Whether back navigation is currently possible.
    pub can_go_back: bool,
    /// Whether forward navigation is currently possible.
    pub can_go_forward: bool,
    /// Whether `route` is presented in a modal overlay.
    pub is_modal: bool,
    /// Zero-based active tab index (`0` for non-tabbed routers).
    pub active_tab_index: u32,
    /// Active tab wire identifier (empty for non-tabbed routers).
    pub active_tab_id: String,
    /// Number of guard redirects followed to reach `route`.
    pub redirect_hops: usize,
}
