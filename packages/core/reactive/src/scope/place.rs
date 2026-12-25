//! Places of child scopes and per-callsite signal ordinals in the scope tree, which persisted
//! state is found by.
//!
//! Note: child scope ordinals (`reserve_child_ordinal`) currently count sequentially within each
//! parent scope (needed for `ChildPlace` branch-sharing in `view` control flow); reordering
//! unkeyed child scopes still shifts their ordinals unless `create_keyed_child_scope` is used.

use crate::ids::ScopeId;
use crate::runtime::with_runtime;

use super::ScopeTree;

/// Compact per-callsite signal ordinal counter stored inline inside [`super::ScopeRecord`].
///
/// Counts `0, 1, 2, …` independently for each distinct `(file, line, col)` callsite within a
/// scope so inserting, deleting, or reordering another `Signal::new` in the same scope never
/// shifts surviving signals' keys. Stores up to 16 distinct callsites inline with zero heap
/// allocation, spilling to `Vec` only beyond that.
#[derive(Default)]
pub(crate) struct CallsiteOrdinals {
    inline: [(u64, u32); 16],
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
        self.overflow.clear();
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

impl ScopeTree {
    pub(crate) fn create_child(&mut self, parent: ScopeId) -> Option<ScopeId> {
        let ordinal = self.reserve_child_ordinal(parent)?;
        self.create_child_at(parent, &ordinal.to_le_bytes())
    }

    pub(crate) fn reserve_child_ordinal(&mut self, parent: ScopeId) -> Option<u32> {
        if !self.is_alive(parent) {
            return None;
        }
        let p = &mut self.records[parent.index as usize];
        let ordinal = p.next_child_ordinal;
        p.next_child_ordinal = ordinal.wrapping_add(1);
        Some(ordinal)
    }
}

/// Creates a child of `parent` whose persisted state belongs to `key` instead of to the order in
/// which children were created: a child created again under the same key resumes the same state.
///
/// At most one child per key may be alive at a time.
#[inline]
pub fn create_keyed_child_scope(parent: ScopeId, key: u64) -> Option<ScopeId> {
    with_runtime(|rt| {
        rt.core.borrow_mut().scopes.create_child_at(parent, &key.to_le_bytes())
    })
}

/// One place among the children of a scope, held by a view that shows one child after another (a
/// condition, a match). Every child it creates has the same place, so state saved while the second
/// one was shown is found again when that one is the first after the view was rebuilt.
#[derive(Debug, Clone, Copy)]
pub struct ChildPlace {
    parent: ScopeId,
    ordinal: Option<u32>,
}

impl ChildPlace {
    /// Reserves the next place among the children of `parent`.
    #[inline]
    pub fn reserve(parent: ScopeId) -> Self {
        let ordinal = with_runtime(|rt| rt.core.borrow_mut().scopes.reserve_child_ordinal(parent));
        Self { parent, ordinal }
    }

    /// Creates the next child here. The previous one must be disposed.
    #[inline]
    pub fn create_scope(self) -> Option<ScopeId> {
        let ordinal = self.ordinal?;
        with_runtime(|rt| {
            rt.core.borrow_mut().scopes.create_child_at(self.parent, &ordinal.to_le_bytes())
        })
    }
}
