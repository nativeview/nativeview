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
    /// Views of `route` incorporating optional per-instance `instance_id` into the leaf [`ViewId`]
    /// so distinct instances on the same path pattern never collide in retention slots.
    pub(crate) fn of_with_id<R: Routable>(
        route: &R,
        instance_id: Option<&str>,
        serials: &[u64],
        new: u64,
    ) -> Self {
        let paths = route.view_paths();
        let len = paths.len();
        let serials: Vec<u64> = (0..len)
            .map(|i| serials.get(i).copied().unwrap_or(new))
            .collect();
        let ids = paths
            .iter()
            .zip(&serials)
            .enumerate()
            .map(|(idx, (path, &serial))| {
                let mut hash = xxh64(path.as_bytes(), serial);
                if idx + 1 == len
                    && let Some(key) = instance_id
                {
                    hash = xxh64(key.as_bytes(), hash ^ 0x9E37_79B9_7F4A_7C15);
                }
                ViewId(hash)
            })
            .collect();
        Self { serials, ids }
    }

    /// Views of `route` when it is reached from here: those of the same path and instance key stay.
    pub(crate) fn then_with_id<R: Routable>(
        &self,
        route: &R,
        prev_instance_id: Option<&str>,
        next_instance_id: Option<&str>,
        new: u64,
    ) -> Self {
        let same = Self::of_with_id(route, next_instance_id, &self.serials, new);
        let mut shared = self.shared_with(&same);
        if prev_instance_id != next_instance_id && shared == self.ids.len() && shared == same.ids.len() {
            shared = shared.saturating_sub(1);
        }
        Self::of_with_id(route, next_instance_id, &self.serials[..shared], new)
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
