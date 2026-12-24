//! What a browser history entry remembers about its [`RouteEntry`](crate::RouteEntry).

use std::fmt::Write as _;

/// Identity of a history entry, kept in the browser's `history.state` so that it outlives the page:
/// after a reload, Back and Forward still find the right entry and view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryState {
    /// [`RouteEntry::entry_id`](crate::RouteEntry::entry_id).
    pub entry_id: u64,
    /// Zero-based position among the entries of this app in the browser's history.
    pub position: u32,
    /// [`RouteEntry::views`](crate::RouteEntry::views).
    pub views: Vec<u64>,
}

impl EntryState {
    /// Compact text form: `entry_id.position.view[.view…]`.
    pub fn encode(&self) -> String {
        let mut out = format!("{}.{}", self.entry_id, self.position);
        for view in &self.views {
            let _ = write!(out, ".{view}");
        }
        out
    }

    /// Reads [`Self::encode`]'s form; `None` for anything else.
    pub fn decode(raw: &str) -> Option<Self> {
        let mut parts = raw.split('.');
        let entry_id = parts.next()?.parse().ok().filter(|&id| id > 0)?;
        let position = parts.next()?.parse().ok()?;
        let views = parts.map(|v| v.parse().ok()).collect::<Option<Vec<u64>>>()?;
        (!views.is_empty()).then_some(Self { entry_id, position, views })
    }
}
