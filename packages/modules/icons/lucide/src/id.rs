//! Typed zero-cost [`IconId`] handle for bundled Lucide icons.

use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};

use nativeview_hash::Key64;
use nativeview_icons::{IconFlags, ResolvedIcon};

use crate::{ALIASES, ALL, PREFIX};

/// Typed, zero-cost identifier for one icon in the bundled Lucide pack.
///
/// Carries the canonical Lucide `0.511.0` short name (e.g. `"search"`, `"square-pen"`), full
/// Iconify ID (`"lucide:search"`), precomputed `const fn xxh64` [`Key64`], and [`IconFlags`] so
/// lookups in [`crate::PACK`] perform zero hashing and zero heap allocations.
#[derive(Debug, Clone, Copy)]
pub struct IconId {
    name: &'static str,
    full_id: &'static str,
    key: Key64,
    flags: IconFlags,
}

impl IconId {
    /// Internal `const` constructor used for the curated catalog constants.
    #[inline]
    pub(crate) const fn new(
        name: &'static str,
        full_id: &'static str,
        flags: IconFlags,
    ) -> Self {
        Self {
            name,
            full_id,
            key: Key64::of(full_id),
            flags,
        }
    }

    /// Canonical Lucide `0.511.0` short name without prefix (e.g. `"search"`, `"square-pen"`).
    #[inline]
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// Full canonical Iconify identifier `"lucide:<name>"` (e.g. `"lucide:search"`).
    #[inline]
    pub const fn id(self) -> &'static str {
        self.full_id
    }

    /// Alias for [`Self::id`], returning `"lucide:<name>"`.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        self.full_id
    }

    /// Precomputed `Key64` (`const fn xxh64`) matching `nativeview_icons::icon_key(self.id())`.
    #[inline]
    pub const fn key(self) -> Key64 {
        self.key
    }

    /// Per-icon rendering flags (`IconFlags::NONE` or `IconFlags::MIRROR_RTL`).
    #[inline]
    pub const fn flags(self) -> IconFlags {
        self.flags
    }

    /// Returns `true` when this icon defaults to horizontal mirroring in RTL layouts.
    #[inline]
    pub const fn mirror_rtl(self) -> bool {
        self.flags.mirror_rtl()
    }

    /// Resolves this icon from [`crate::PACK`] into a `&'static [u32]`-backed [`ResolvedIcon`]
    /// with zero heap allocations.
    #[inline]
    pub fn resolve(self) -> Option<ResolvedIcon> {
        crate::get(self)
    }

    /// Returns the raw validated `nv.res.svg_picture` word slice and flags with zero heap
    /// allocations.
    #[inline]
    pub fn words(self) -> Option<(&'static [u32], IconFlags)> {
        crate::pack().get_words(self.key)
    }

    /// Looks up a typed [`IconId`] by canonical Lucide `0.511.0` name (`"square-pen"`), full ID
    /// (`"lucide:square-pen"`), or supported legacy alias (`"edit"` / `"lucide:edit"`) via
    /// O(log N) binary search over [`ALL`] and [`ALIASES`], with zero heap allocations.
    #[inline]
    pub fn by_name(name_or_id: &str) -> Option<Self> {
        let short = match name_or_id.split_once(':') {
            Some((prefix, name)) if prefix == PREFIX => name,
            Some(_) => return None,
            None => name_or_id,
        };
        if let Ok(idx) = ALL.binary_search_by(|entry| entry.name.cmp(short)) {
            return ALL.get(idx).copied();
        }
        let alias_idx = ALIASES
            .binary_search_by(|&(alias, _)| alias.cmp(short))
            .ok()?;
        ALIASES.get(alias_idx).map(|&(_, id)| id)
    }
}

impl PartialEq for IconId {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for IconId {}

impl Hash for IconId {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}

impl PartialOrd for IconId {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for IconId {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.name.cmp(other.name)
    }
}

impl fmt::Display for IconId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.full_id)
    }
}

impl AsRef<str> for IconId {
    #[inline]
    fn as_ref(&self) -> &str {
        self.full_id
    }
}
