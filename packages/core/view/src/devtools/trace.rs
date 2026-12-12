//! Opt-in component ownership provenance (`devtools` feature).
//!
//! Records live `#[component]` mount frames and generation-checked `NodeId -> ComponentId`
//! ownership so DevTools can display a Component Tree alongside the raw `NodeStore` Elements
//! Tree and show the full component stack for any clicked box — with zero cost when `devtools`
//! is disabled.

use core::num::NonZeroU32;

use nativeview_reactive::ScopeId;
use nativeview_store::{NodeId, NodeSlotTable};
use rustc_hash::FxHashMap;

/// Typed 1-based identifier of a live or historical `#[component]` mount frame.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ComponentId(NonZeroU32);

impl ComponentId {
    /// Constructs a [`ComponentId`] from a non-zero raw `u32`.
    #[inline]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match NonZeroU32::new(raw) {
            Some(nz) => Some(Self(nz)),
            None => None,
        }
    }

    /// Returns the raw non-zero `u32` identifier.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0.get()
    }

    #[inline]
    const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }
}

/// Metadata recorded for one mounted `#[component]` instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentFrame {
    /// Unique identifier of this component instance.
    pub id: ComponentId,
    /// Rust component struct/function name (e.g. `"Button"`, `"Card"`).
    pub name: &'static str,
    /// Enclosing parent component frame, if mounted inside another component.
    pub parent: Option<ComponentId>,
    /// Reactive scope owned by this component instance.
    pub scope: ScopeId,
    /// Whether this component's reactive scope is still alive.
    pub alive: bool,
}

/// Per-surface component provenance index mapping mounted `NodeId`s to owning `#[component]` frames.
#[derive(Debug, Default)]
pub struct ComponentTrace {
    frames: Vec<ComponentFrame>,
    active_stack: Vec<ComponentId>,
    scope_to_component: FxHashMap<ScopeId, ComponentId>,
    node_owner: NodeSlotTable<ComponentId>,
}

impl ComponentTrace {
    /// Creates an empty component trace with zero eager allocations.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pushes a new component mount frame onto the active stack and returns its [`ComponentId`].
    ///
    /// Resolves the enclosing parent component from the synchronous mount stack first, then from
    /// `parent_scope` or `parent_node`'s owner so components mounted asynchronously inside
    /// `Show`/`For`/`Match` effects keep their full ancestor component stack.
    pub fn push_frame(
        &mut self,
        name: &'static str,
        scope: ScopeId,
        parent_scope: ScopeId,
        parent_node: NodeId,
    ) -> ComponentId {
        let raw = (self.frames.len() as u32).saturating_add(1).max(1);
        let id = ComponentId(NonZeroU32::new(raw).expect("non-zero ComponentId"));
        let parent = self
            .active_stack
            .last()
            .copied()
            .or_else(|| self.scope_to_component.get(&parent_scope).copied())
            .or_else(|| {
                if parent_node.is_null() {
                    None
                } else {
                    self.node_owner.get(parent_node).copied()
                }
            });
        self.frames.push(ComponentFrame {
            id,
            name,
            parent,
            scope,
            alive: true,
        });
        self.active_stack.push(id);
        self.scope_to_component.insert(scope, id);
        id
    }

    /// Pops the innermost active component mount frame.
    #[inline]
    pub fn pop_frame(&mut self, expected: ComponentId) {
        if self.active_stack.last().copied() == Some(expected) {
            self.active_stack.pop();
        } else if let Some(pos) = self.active_stack.iter().rposition(|&id| id == expected) {
            self.active_stack.remove(pos);
        }
    }

    /// Marks `id` as disposed when its owning reactive scope tears down.
    pub fn dispose_frame(&mut self, id: ComponentId) {
        if let Some(frame) = self.frames.get_mut(id.index()) {
            frame.alive = false;
            self.scope_to_component.remove(&frame.scope);
        }
    }

    /// Associates a newly created `node` with the active component frame (or scope/parent owner).
    pub fn bind_node(&mut self, node: NodeId, scope: ScopeId, parent_node: NodeId) {
        if node.is_null() {
            return;
        }
        let owner = self
            .active_stack
            .last()
            .copied()
            .or_else(|| self.scope_to_component.get(&scope).copied())
            .or_else(|| {
                if parent_node.is_null() {
                    None
                } else {
                    self.node_owner.get(parent_node).copied()
                }
            });
        if let Some(comp_id) = owner {
            self.node_owner.insert(node, comp_id);
        }
    }

    /// Evicts `node` from the ownership table in O(1) when unmounted/destroyed.
    #[inline]
    pub fn unbind_node(&mut self, node: NodeId) {
        let _ = self.node_owner.remove(node);
    }

    /// Returns the immediate owning [`ComponentId`] of `node`, if any.
    #[inline]
    pub fn owner_of(&self, node: NodeId) -> Option<ComponentId> {
        self.node_owner.get(node).copied()
    }

    /// Returns the immediate owning component name of `node`, if any.
    #[inline]
    pub fn owner_name(&self, node: NodeId) -> Option<&'static str> {
        self.owner_of(node)
            .and_then(|id| self.frame(id))
            .map(|f| f.name)
    }

    /// Looks up a [`ComponentFrame`] by [`ComponentId`].
    #[inline]
    pub fn frame(&self, id: ComponentId) -> Option<&ComponentFrame> {
        self.frames.get(id.index())
    }

    /// Returns the full ancestor component name stack for `node` from outermost to innermost.
    pub fn component_stack(&self, node: NodeId) -> Vec<&'static str> {
        let mut stack = Vec::new();
        let mut cur = self.owner_of(node);
        let mut depth = 0usize;
        while let Some(id) = cur {
            if depth >= 128 {
                break;
            }
            depth += 1;
            let Some(frame) = self.frame(id) else {
                break;
            };
            stack.push(frame.name);
            cur = frame.parent;
        }
        stack.reverse();
        stack
    }

    /// Iterates over all currently alive [`ComponentFrame`]s in mount order.
    pub fn live_frames(&self) -> impl Iterator<Item = &ComponentFrame> {
        self.frames.iter().filter(|f| f.alive)
    }

    /// Resets all tracked frames and node ownership bindings.
    pub fn clear(&mut self) {
        self.frames.clear();
        self.active_stack.clear();
        self.scope_to_component.clear();
        self.node_owner.reset();
    }
}
