//! What a browser history entry remembers about its [`RouteEntry`](crate::RouteEntry),
//! plus portable browser-history error and scroll-target types.

use std::fmt::{self, Write as _};

/// Errors returned by browser History API operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebHistoryError {
    /// No global `window` object was available.
    NoWindow,
    /// `window.history` could not be accessed.
    HistoryUnavailable,
    /// Registering the `"popstate"` event listener failed.
    PopStateRegistrationFailed,
}

impl fmt::Display for WebHistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoWindow => "browser window object is unavailable",
            Self::HistoryUnavailable => "browser window.history is unavailable",
            Self::PopStateRegistrationFailed => "failed to register popstate listener",
        })
    }
}

impl std::error::Error for WebHistoryError {}

/// Recorded viewport scroll action for [`super::MemoryHistoryBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrollTarget {
    /// Scrolled viewport to `(0, 0)`.
    Top,
    /// Scrolled element with the given anchor ID into view.
    Anchor(String),
}

/// Identity of a history entry, kept in the browser's `history.state` so that it outlives the page:
/// after a reload, Back and Forward still find the right entry and view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryState {
    /// [`RouteEntry::entry_id`](crate::RouteEntry::entry_id).
    pub entry_id: u64,
    /// Zero-based position among the entries of this app in the browser's history.
    pub position: u32,
    /// Position of the last entry of this app, as far as it was known when this was written.
    pub last: u32,
    /// [`Views::serials`](crate::stack::Views::serials) of the entry.
    pub serials: Vec<u64>,
}

impl EntryState {
    /// Compact text form: `entry_id.position.last.serial[.serial…]`.
    pub fn encode(&self) -> String {
        let mut out = format!("{}.{}.{}", self.entry_id, self.position, self.last);
        for serial in &self.serials {
            let _ = write!(out, ".{serial}");
        }
        out
    }

    /// Reads [`Self::encode`]'s form; `None` for anything else.
    pub fn decode(raw: &str) -> Option<Self> {
        let mut parts = raw.split('.');
        let entry_id = parts.next()?.parse().ok().filter(|&id| id > 0)?;
        let position = parts.next()?.parse().ok()?;
        let last = parts.next()?.parse().ok()?;
        let serials = parts.map(|v| v.parse().ok()).collect::<Option<Vec<u64>>>()?;
        (!serials.is_empty()).then_some(Self { entry_id, position, last, serials })
    }
}
