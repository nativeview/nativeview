//! Places of child scopes and per-callsite ordinals in the scope tree, which persisted state is
//! found by.
//!
//! Both signals (`Signal::new`) and unkeyed child scopes (`create_child_scope` /
//! `ChildPlace::reserve`) count ordinals independently per `(file, line, col)` callsite via
//! [`CallsiteOrdinals`], so inserting, deleting, or reordering a sibling signal or unkeyed child
//! component never shifts surviving siblings' keys or `path_hash` across Tier-2 rebuilds.
//! [`ChildPlace`] reserves a single callsite-derived place once so conditional control flow
//! (`Show`, `Match`, `ErrorBoundary`, `LazyView`) shares that place across branch switches.

use core::panic::Location;

use nativeview_abi::RemappedPlace;

use crate::ids::{recycle, ScopeId};
use crate::runtime::{with_runtime, RuntimeInner};
use crate::state_slab::callsite_fingerprint;

use super::ScopeTree;

/// Compact per-callsite ordinal counter stored inline inside [`super::ScopeRecord`].
///
/// Counts `0, 1, 2, …` independently for each distinct `(file, line, col)` callsite within a
/// scope so inserting, deleting, or reordering another `Signal::new` or unkeyed child scope in
/// the same scope never shifts surviving siblings' keys. Stores up to 4 distinct callsites inline
/// with zero heap allocation, spilling to `Vec` only beyond that.
#[derive(Default)]
pub(crate) struct CallsiteOrdinals {
    inline: [(u64, u32); 4],
    inline_len: u8,
    overflow: Vec<(u64, u32)>,
}

impl CallsiteOrdinals {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.inline_len == 0 && self.overflow.is_empty()
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.inline_len = 0;
        recycle(&mut self.overflow);
    }

    #[inline]
    pub(crate) fn next_for(&mut self, callsite_hash: u64) -> u32 {
        let len = self.inline_len as usize;
        for entry in &mut self.inline[..len] {
            if entry.0 == callsite_hash {
                let ord = entry.1;
                entry.1 = ord.wrapping_add(1);
                return ord;
            }
        }
        for entry in &mut self.overflow {
            if entry.0 == callsite_hash {
                let ord = entry.1;
                entry.1 = ord.wrapping_add(1);
                return ord;
            }
        }
        if len < self.inline.len() {
            self.inline[len] = (callsite_hash, 1);
            self.inline_len = (len + 1) as u8;
        } else {
            self.overflow.push((callsite_hash, 1));
        }
        0
    }
}

#[derive(Debug, Clone, Copy)]
struct ReservedPlace {
    place: [u8; 12],
    old_place: Option<[u8; 12]>,
}

#[inline]
fn encode_callsite_place(callsite_hash: u64, ordinal: u32) -> [u8; 12] {
    let mut buf = [0u8; 12];
    buf[0..8].copy_from_slice(&callsite_hash.to_le_bytes());
    buf[8..12].copy_from_slice(&ordinal.to_le_bytes());
    buf
}

fn reserve_child_place_in(
    rt: &RuntimeInner,
    parent: ScopeId,
    loc: &'static Location<'static>,
) -> Option<ReservedPlace> {
    let cs_hash = callsite_fingerprint(loc.file(), loc.line(), loc.column());
    let ordinal = rt
        .core
        .borrow_mut()
        .scopes
        .reserve_child_ordinal_for(parent, cs_hash)?;
    let place = encode_callsite_place(cs_hash, ordinal);
    let old_place = if rt.scoped_snapshot_depth.get() == 0 {
        match rt.state_slab.try_borrow().ok().and_then(|slab| {
            slab.active_place_remap()
                .map(|remap| remap.map_to_old(loc.file(), loc.line(), loc.column()))
        }) {
            None | Some(RemappedPlace::Unchanged) => Some(place),
            Some(RemappedPlace::Moved(old_line, old_col)) => {
                let old_cs = callsite_fingerprint(loc.file(), old_line, old_col);
                Some(encode_callsite_place(old_cs, ordinal))
            }
            Some(RemappedPlace::Replaced) => None,
        }
    } else {
        Some(place)
    };
    Some(ReservedPlace { place, old_place })
}

impl ScopeTree {
    #[inline]
    pub(crate) fn reserve_child_ordinal_for(
        &mut self,
        parent: ScopeId,
        callsite_hash: u64,
    ) -> Option<u32> {
        if !self.is_alive(parent) {
            return None;
        }
        let p = &mut self.records[parent.index as usize];
        Some(p.child_callsites.next_for(callsite_hash))
    }
}

/// Creates a new child [`ScopeId`] owned by `parent` keyed by an explicit source [`Location`].
///
/// Prefer [`crate::create_child_scope`] when the callsite itself is the component or scope site;
/// use this helper when a lazy view captures `Location::caller()` at construction time and mounts
/// its child scope later.
#[inline]
pub fn create_child_scope_at(
    parent: ScopeId,
    loc: &'static Location<'static>,
) -> Option<ScopeId> {
    with_runtime(|rt| {
        let reserved = reserve_child_place_in(rt, parent, loc)?;
        rt.core.borrow_mut().scopes.create_child_at(
            parent,
            &reserved.place,
            reserved.old_place.as_ref().map(<[u8; 12]>::as_slice),
            rt.current_effect.get(),
        )
    })
}

/// Creates a child of `parent` whose persisted state belongs to `key` instead of to the order in
/// which children were created: a child created again under the same key resumes the same state.
///
/// At most one child per key may be alive at a time.
#[inline]
pub fn create_keyed_child_scope(parent: ScopeId, key: u64) -> Option<ScopeId> {
    with_runtime(|rt| {
        let bytes = key.to_le_bytes();
        rt.core.borrow_mut().scopes.create_child_at(
            parent,
            &bytes,
            Some(&bytes),
            rt.current_effect.get(),
        )
    })
}

/// One place among the children of a scope, held by a view that shows one child after another (a
/// condition, a match). Every child it creates has the same place, so state saved while the second
/// one was shown is found again when that one is the first after the view was rebuilt.
#[derive(Debug, Clone, Copy)]
pub struct ChildPlace {
    parent: ScopeId,
    reserved: Option<ReservedPlace>,
}

impl ChildPlace {
    /// Reserves the next callsite-derived place among the children of `parent`.
    #[track_caller]
    #[inline]
    pub fn reserve(parent: ScopeId) -> Self {
        Self::reserve_at(parent, Location::caller())
    }

    /// Reserves the next place among the children of `parent` for an explicit source [`Location`].
    #[inline]
    pub fn reserve_at(parent: ScopeId, loc: &'static Location<'static>) -> Self {
        let reserved = with_runtime(|rt| reserve_child_place_in(rt, parent, loc));
        Self { parent, reserved }
    }

    /// Creates the next child here. The previous one must be disposed.
    #[inline]
    pub fn create_scope(self) -> Option<ScopeId> {
        let reserved = self.reserved?;
        with_runtime(|rt| {
            let remap_active = rt.scoped_snapshot_depth.get() == 0
                && rt
                    .state_slab
                    .try_borrow()
                    .ok()
                    .is_some_and(|slab| slab.active_place_remap().is_some());
            let old_place = if remap_active {
                reserved.old_place.as_ref().map(<[u8; 12]>::as_slice)
            } else {
                Some(reserved.place.as_slice())
            };
            rt.core.borrow_mut().scopes.create_child_at(
                self.parent,
                &reserved.place,
                old_place,
                rt.current_effect.get(),
            )
        })
    }
}
