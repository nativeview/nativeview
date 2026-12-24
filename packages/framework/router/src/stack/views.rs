//! Identity of the views a history entry shows.

use std::ops::Deref;

use nativeview_hash::xxh64;

use crate::route::Routable;

/// Identity of one mounted view.
///
/// Computed from the path of the view and the serial number of its visit, so two views of
/// different paths never have the same one. Everything kept for a view (its mounted slot, its saved
/// state, its scroll offsets) is kept under this and cannot reach another page.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewId(u64);

impl ViewId {
    /// The bare number, for keys of other crates.
    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// The views an entry shows, outermost first ([`Routable::view_paths`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Views {
    serials: Vec<u64>,
    ids: Vec<ViewId>,
}

impl Views {
    /// Views of `route`. Each level takes its number from `serials`, or `new` where there is none.
    pub(crate) fn of<R: Routable>(route: &R, serials: &[u64], new: u64) -> Self {
        let paths = route.view_paths();
        let serials: Vec<u64> = (0..paths.len()).map(|i| serials.get(i).copied().unwrap_or(new)).collect();
        let ids = paths.iter().zip(&serials).map(|(path, &serial)| ViewId(xxh64(path.as_bytes(), serial))).collect();
        Self { serials, ids }
    }

    /// Views of `route` when it is reached from here: those of the same path stay.
    pub(crate) fn then<R: Routable>(&self, route: &R, new: u64) -> Self {
        let same = Self::of(route, &self.serials, new);
        let shared = self.shared_with(&same);
        Self::of(route, &self.serials[..shared], new)
    }

    /// Number of leading levels at which both show the same view.
    pub(crate) fn shared_with(&self, other: &Self) -> usize {
        self.ids.iter().zip(&other.ids).take_while(|(a, b)| a == b).count()
    }

    /// The views inside of the outermost one; `None` when there are none.
    pub(crate) fn nested(&self) -> Option<Self> {
        (self.ids.len() > 1).then(|| Self { serials: self.serials[1..].to_vec(), ids: self.ids[1..].to_vec() })
    }

    /// The numbers the views can be computed from again, after a reload.
    pub fn serials(&self) -> &[u64] {
        &self.serials
    }
}

impl Deref for Views {
    type Target = [ViewId];

    #[inline]
    fn deref(&self) -> &[ViewId] {
        &self.ids
    }
}
