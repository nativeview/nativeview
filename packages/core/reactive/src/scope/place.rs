//! Places of child scopes in the scope tree, which persisted state is found by.

use crate::ids::ScopeId;
use crate::runtime::with_runtime;

use super::ScopeTree;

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
