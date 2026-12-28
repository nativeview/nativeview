//! Opt-in component ownership provenance (`devtools` feature).
//!
//! Records live `#[component]` mount frames and generation-checked `NodeId -> ComponentId`
//! ownership so DevTools can display a Component Tree alongside the raw `NodeStore` Elements
//! Tree and show the full component stack for any clicked box — with zero cost when `devtools`
//! is disabled.

use core::num::NonZeroU32;

use nativeview_reactive::{ScopeId, parent_scope_of};
use nativeview_store::{NodeId, NodeSlotTable};
use rustc_hash::FxHashMap;

/// Most components [`ComponentTrace::frames_of`] walks up.
const MAX_COMPONENT_DEPTH: usize = 128;

/// Typed 1-based identifier of a `#[component]` mount frame. It is not used again after the
/// component unmounts.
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
    /// Where the component is defined, and where this use of it stands.
    #[cfg(feature = "origins")]
    pub places: Option<crate::origins::ComponentPlaces>,
}

/// Per-surface component provenance index mapping mounted `NodeId`s to owning `#[component]` frames.
#[derive(Debug, Default)]
pub struct ComponentTrace {
    /// Mounted components, in no order. [`Self::live_frames`] sorts them.
    frames: FxHashMap<ComponentId, ComponentFrame>,
    /// Components mounted so far.
    mounted: u32,
    active_stack: Vec<ComponentId>,
    scope_to_component: FxHashMap<ScopeId, ComponentId>,
    node_owner: NodeSlotTable<ComponentId>,
    /// The style of each node that has no effect for it. The first edit gives it one.
    #[cfg(feature = "origins")]
    pub(crate) applied_once: NodeSlotTable<nativeview_style::StyleSpec>,
    /// The values that each node was given as an element.
    #[cfg(feature = "origins")]
    pub(crate) shown_ops: NodeSlotTable<crate::origins::ShownOps>,
    /// The edits of the source that the surface shows ([`crate::origins::edits_so_far`]).
    #[cfg(feature = "origins")]
    pub(crate) seen_edits: u64,
    /// Last style/value edit revision applied on this surface.
    #[cfg(feature = "origins")]
    pub(crate) seen_style_value_rev: u64,
    /// Last live-template batch revision applied on this surface.
    #[cfg(feature = "origins")]
    pub(crate) seen_template_batch_rev: u64,
    /// Dev-only repeatable input captures keyed by live [`ComponentId`].
    #[cfg(feature = "origins")]
    captured: FxHashMap<ComponentId, crate::origins::capture::CapturedComponentUse>,
    /// Per-surface Component Page overlay controller.
    #[cfg(feature = "origins")]
    pub(crate) component_page: crate::origins::component_page::ComponentPageHost,
    /// Per-surface registry of live mounted `view!` template instances.
    #[cfg(feature = "origins")]
    pub(crate) live_templates: crate::origins::template::SurfaceTemplates,
    /// Per-surface registry of live remountable `#[component]` instances.
    #[cfg(feature = "origins")]
    pub(crate) live_components: crate::origins::template::SurfaceRemountableComponents,
}

impl ComponentTrace {
    /// Creates an empty component trace with zero eager allocations.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    fn component_in_scope_chain(&self, scope: ScopeId) -> Option<ComponentId> {
        let mut cur = Some(scope);
        for _ in 0..MAX_COMPONENT_DEPTH {
            let sid = cur?;
            if let Some(&cid) = self.scope_to_component.get(&sid) {
                return Some(cid);
            }
            cur = parent_scope_of(sid);
        }
        None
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
        self.mounted = self
            .mounted
            .checked_add(1)
            .expect("fewer than 2^32 components mount");
        let id = ComponentId(NonZeroU32::new(self.mounted).expect("counted from 1"));
        let parent = self
            .active_stack
            .last()
            .copied()
            .or_else(|| self.component_in_scope_chain(parent_scope))
            .or_else(|| {
                if parent_node.is_null() {
                    None
                } else {
                    self.node_owner.get(parent_node).copied()
                }
            });
        let frame = ComponentFrame {
            id,
            name,
            parent,
            scope,
            #[cfg(feature = "origins")]
            places: None,
        };
        self.frames.insert(id, frame);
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

    /// Notes where the component that mounts now is defined, and where it is used.
    #[cfg(feature = "origins")]
    pub fn note_places(&mut self, places: crate::origins::ComponentPlaces) {
        if let Some(id) = self.active_stack.last()
            && let Some(frame) = self.frames.get_mut(id)
        {
            frame.places = Some(places);
        }
    }

    /// Registers a repeatable input capture for the active mounting component frame.
    #[cfg(feature = "origins")]
    pub fn note_capture(&mut self, captured: crate::origins::capture::CapturedComponentUse) {
        if let Some(&id) = self.active_stack.last() {
            self.captured.insert(id, captured);
        }
    }

    /// Returns the captured repeatable inputs for `id`, if recorded.
    #[cfg(feature = "origins")]
    #[inline]
    pub fn captured_use(
        &self,
        id: ComponentId,
    ) -> Option<&crate::origins::capture::CapturedComponentUse> {
        self.captured.get(&id)
    }

    /// Forgets `id` when its owning reactive scope tears down.
    pub fn dispose_frame(&mut self, id: ComponentId) {
        if let Some(frame) = self.frames.remove(&id) {
            self.scope_to_component.remove(&frame.scope);
        }
        #[cfg(feature = "origins")]
        {
            self.captured.remove(&id);
        }
    }

    /// Reassigns child component frames and direct node ownership entries from `old_id` to
    /// `new_id` when a Layer-B component instance remounts in place with hoisted live children.
    #[cfg(feature = "origins")]
    pub(crate) fn reparent_children(&mut self, old_id: ComponentId, new_id: ComponentId) {
        if old_id == new_id {
            return;
        }
        for frame in self.frames.values_mut() {
            if frame.parent == Some(old_id) {
                frame.parent = Some(new_id);
            }
        }
        let nodes: Vec<NodeId> = self
            .node_owner
            .iter()
            .filter_map(|(node, &owner)| (owner == old_id).then_some(node))
            .collect();
        for node in nodes {
            self.node_owner.insert(node, new_id);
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
            .or_else(|| self.component_in_scope_chain(scope))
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

    /// Whether somebody edited the source since the surface looked.
    #[cfg(feature = "origins")]
    pub(crate) fn has_new_edits(&self) -> bool {
        self.seen_edits != crate::origins::edits_so_far()
    }

    /// Evicts `node` from the ownership table in O(1) when unmounted/destroyed.
    #[inline]
    pub fn unbind_node(&mut self, node: NodeId) {
        let _ = self.node_owner.remove(node);
        #[cfg(feature = "origins")]
        let _ = (self.applied_once.remove(node), self.shown_ops.remove(node));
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
        self.frames.get(&id)
    }

    /// Returns the components around `node`, outermost first.
    pub fn frames_of(&self, node: NodeId) -> Vec<&ComponentFrame> {
        let mut frames = Vec::new();
        let mut next = self.owner_of(node);
        while let Some(frame) = next.and_then(|id| self.frame(id))
            && frames.len() < MAX_COMPONENT_DEPTH
        {
            frames.push(frame);
            next = frame.parent;
        }
        frames.reverse();
        frames
    }

    /// Returns the names of [`Self::frames_of`].
    pub fn component_stack(&self, node: NodeId) -> Vec<&'static str> {
        self.frames_of(node).iter().map(|f| f.name).collect()
    }

    /// The [`ComponentFrame`]s of all mounted components in mount order.
    pub fn live_frames(&self) -> Vec<&ComponentFrame> {
        let mut frames: Vec<_> = self.frames.values().collect();
        frames.sort_unstable_by_key(|frame| frame.id);
        frames
    }

    /// Resets all tracked frames and node ownership bindings.
    pub fn clear(&mut self) {
        self.frames.clear();
        self.active_stack.clear();
        self.scope_to_component.clear();
        self.node_owner.reset();
        #[cfg(feature = "origins")]
        {
            self.applied_once.reset();
            self.shown_ops.reset();
            self.captured.clear();
            self.live_templates.clear();
            self.live_components.clear();
        }
    }
}
