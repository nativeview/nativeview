//! Cross-target Visual Layout & Recomposition Inspector state for [`WebBackend`].
//!
//! When disabled (`WebBackend::inspector` is `None`, 8 B), commits execute a single predicted-not-
//! taken check (`0` allocations, `< 1 ns`). On `wasm32`, enabling attaches an isolated ShadowRoot
//! overlay directly to `document.body` (strictly outside `mount_root`) so `NodeStore`, hydration,
//! and `collect_ancestors` never observe it.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::table::effect;
use nativeview_abi::NodeId;
use nativeview_store::{IndexVec, NodeIndex, NodeStore};
use nativeview_tables::tables::{
    is_translucent_opacity, Interaction, Isolation, Layout, Overlay, Position, Transform, Visual,
};

pub use nativeview_layout::{
    InspectorFlags, InspectorHeatTracker, NodeHeat, SceneDirtyKind, DEFAULT_FLASH_TTL,
    MAX_FLASH_RECTS,
};

use nativeview_backend_web::{DomOverlayCommitCtx, DomOverlayLayer, WebBackend};

#[cfg(target_arch = "wasm32")]
#[derive(Clone, Default)]
struct InspectorHooks {
    on_close: Option<Rc<dyn Fn()>>,
    on_flags_change: Option<Rc<dyn Fn(InspectorFlags)>>,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static INSPECTOR_HOOKS: std::cell::RefCell<nativeview_abi::hash::HashMap<usize, InspectorHooks>> =
        std::cell::RefCell::new(nativeview_abi::hash::HashMap::default());
}

#[cfg(target_arch = "wasm32")]
#[inline]
fn backend_hook_key(backend: &mut WebBackend) -> usize {
    backend.with_pending_events(|q| std::ptr::from_mut(q) as usize)
}

#[cfg(target_arch = "wasm32")]
fn lookup_hooks(key: usize) -> InspectorHooks {
    if key == 0 {
        return InspectorHooks::default();
    }
    INSPECTOR_HOOKS.with(|map| map.borrow().get(&key).cloned().unwrap_or_default())
}

#[cfg(target_arch = "wasm32")]
fn update_hooks(key: usize, f: impl FnOnce(&mut InspectorHooks)) {
    INSPECTOR_HOOKS.with(|map| {
        let mut map = map.borrow_mut();
        let entry = map.entry(key).or_default();
        f(entry);
        if entry.on_close.is_none() && entry.on_flags_change.is_none() {
            map.remove(&key);
        }
    });
}

pub(crate) const MAX_SC_CANDIDATES: usize = 64;

fn is_sc_candidate(store: &NodeStore, id: NodeId) -> bool {
    if store.try_row::<Overlay>(id).is_some() || store.try_row::<Transform>(id).is_some() {
        return true;
    }
    if let Some(v) = store.try_row::<Visual>(id)
        && (v.z_index().is_some()
            || is_translucent_opacity(v.opacity())
            || v.isolation() == Isolation::Isolate)
    {
        return true;
    }
    if let Some(l) = store.try_row::<Layout>(id)
        && matches!(l.position(), Position::Fixed | Position::Sticky)
    {
        return true;
    }
    if store.try_row::<Interaction>(id).is_some_and(|i| i.disabled()) {
        return true;
    }
    store
        .node_tables(id)
        .intersects(store.stacking_context_tables())
}

fn collect_sc_candidates(store: &NodeStore, out: &mut Vec<NodeId>, stack: &mut Vec<NodeId>) {
    out.clear();
    stack.clear();
    if !store.is_live(NodeId::ROOT) {
        return;
    }
    stack.push(NodeId::ROOT);
    while let Some(id) = stack.pop() {
        if id != NodeId::ROOT && is_sc_candidate(store, id) {
            out.push(id);
            if out.len() >= MAX_SC_CANDIDATES {
                break;
            }
        }
        for &child in store.children(id).iter().rev() {
            if store.is_live(child) {
                stack.push(child);
            }
        }
    }
}

/// Heap-boxed inspector state owned lazily by [`WebBackend`] (`Option<Box<WebInspectorState>>`).
pub struct WebInspectorState {
    /// Shared with the live ShadowRoot HUD pill so in-overlay flag toggles take effect immediately
    /// without re-entrantly borrowing the host `WebAppSession`.
    pub(crate) flags: Rc<Cell<InspectorFlags>>,
    pub heat: InspectorHeatTracker,
    pub last_node_count: usize,
    pub last_commit_mutations: u32,
    pub last_commit_us: u64,
    pub(crate) sc_candidates: Vec<NodeId>,
    pub(crate) walk_scratch: Vec<NodeId>,
    /// Per-node flush counter `(owner, count, last_frame)` indexed by `NodeIndex`.
    pub(crate) node_flushes: IndexVec<NodeIndex, (NodeId, u64, u64)>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) backend_key: usize,
    #[cfg(target_arch = "wasm32")]
    pub(crate) dom: Option<crate::dom::WebInspectorOverlay>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) on_close: Option<Rc<dyn Fn()>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) on_flags_change: Option<Rc<dyn Fn(InspectorFlags)>>,
}

impl WebInspectorState {
    pub fn new(flags: InspectorFlags) -> Self {
        Self {
            flags: Rc::new(Cell::new(flags)),
            heat: InspectorHeatTracker::new(),
            last_node_count: 0,
            last_commit_mutations: 0,
            last_commit_us: 0,
            sc_candidates: Vec::new(),
            walk_scratch: Vec::new(),
            node_flushes: IndexVec::new(),
            #[cfg(target_arch = "wasm32")]
            backend_key: 0,
            #[cfg(target_arch = "wasm32")]
            dom: None,
            #[cfg(target_arch = "wasm32")]
            on_close: None,
            #[cfg(target_arch = "wasm32")]
            on_flags_change: None,
        }
    }

    #[inline]
    pub fn flags(&self) -> InspectorFlags {
        self.flags.get()
    }

    #[inline]
    pub fn flush_count_of(&self, id: NodeId) -> Option<u64> {
        self.node_flushes
            .get(id.node_index())
            .filter(|&&(owner, _, _)| owner == id)
            .map(|&(_, count, _)| count)
    }

    #[inline]
    fn record_node_flush(&mut self, id: NodeId, frame: u64) {
        let idx = id.node_index();
        while self.node_flushes.len() <= idx.as_usize() {
            self.node_flushes.push((NodeId::NULL, 0, 0));
        }
        let slot = &mut self.node_flushes[idx];
        if slot.0 == id {
            if slot.2 != frame {
                slot.1 += 1;
                slot.2 = frame;
            }
        } else {
            *slot = (id, 1, frame);
        }
    }
}

impl DomOverlayLayer for WebInspectorState {
    fn on_commit(&mut self, ctx: DomOverlayCommitCtx<'_>) -> bool {
        let flags = self.flags.get();
        if flags.is_empty() {
            return false;
        }
        let store = ctx.store;
        let changes = ctx.changes;
        let fx_union = changes.effects_union();
        let commit_kind = if !changes.created.is_empty()
            || !changes.removed.is_empty()
            || !changes.children.is_empty()
            || (fx_union & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0
        {
            SceneDirtyKind::LayoutOrTree
        } else if (fx_union & effect::PAINT) != 0 {
            SceneDirtyKind::PaintOnly
        } else if (fx_union & effect::COMPOSITE) != 0 {
            SceneDirtyKind::CompositeOnly
        } else {
            SceneDirtyKind::None
        };

        self.heat.begin_commit(store.capacity(), commit_kind);
        self.last_commit_mutations = ctx.mutation_count;
        self.last_commit_us = ctx.commit_us;
        self.last_node_count = store.live_nodes().count();

        for &id in &changes.removed {
            self.heat.record_removed(id);
            if let Some(slot) = self.node_flushes.get_mut(id.node_index())
                && slot.0 == id
            {
                *slot = (NodeId::NULL, 0, 0);
            }
        }
        for &id in &changes.created {
            if store.is_live(id) {
                self.record_node_flush(id, changes.frame);
                self.heat.record_dirty(id, SceneDirtyKind::LayoutOrTree);
                self.heat
                    .record_paint_reemit(id, SceneDirtyKind::LayoutOrTree);
            }
        }
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if !store.is_live(id) {
                continue;
            }
            let node_kind = if (fx & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0 {
                SceneDirtyKind::LayoutOrTree
            } else if fx == effect::COMPOSITE {
                SceneDirtyKind::CompositeOnly
            } else if (fx & effect::PAINT) != 0 || fx != 0 {
                SceneDirtyKind::PaintOnly
            } else {
                continue;
            };
            self.record_node_flush(id, changes.frame);
            self.heat.record_dirty(id, node_kind);
            if node_kind != SceneDirtyKind::CompositeOnly {
                self.heat.record_paint_reemit(id, node_kind);
            }
        }

        collect_sc_candidates(store, &mut self.sc_candidates, &mut self.walk_scratch);

        #[cfg(target_arch = "wasm32")]
        if let Some(mount_root) = ctx.mount_root {
            if self.dom.as_ref().is_some_and(|d| !d.is_connected()) {
                self.dom = None;
            }
            let hooks = lookup_hooks(self.backend_key);
            let on_close = self.on_close.clone().or(hooks.on_close);
            self.on_close = on_close.clone();
            let on_flags_change = self.on_flags_change.clone().or(hooks.on_flags_change);
            self.on_flags_change = on_flags_change.clone();
            let overlay = self.dom.get_or_insert_with(|| {
                crate::dom::WebInspectorOverlay::attach(
                    mount_root.clone(),
                    Rc::clone(&self.flags),
                    on_close,
                    on_flags_change,
                )
            });
            overlay.sync_after_commit(
                flags,
                &self.sc_candidates,
                ctx.live_elements,
                &self.node_flushes,
                &self.heat,
                self.last_node_count,
                ctx.commit_us,
            );
            self.heat.clear_active_flashes();
        }
        true
    }

    fn on_reset(&mut self) {
        self.heat.clear();
        self.sc_candidates.clear();
        self.node_flushes.truncate(0);
        #[cfg(target_arch = "wasm32")]
        if let Some(dom) = self.dom.as_mut() {
            dom.reset_view();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// Extension methods attaching [`WebInspectorState`] to [`WebBackend`] via [`DomOverlayLayer`].
pub trait WebBackendInspectorExt {
    fn inspector_flags(&self) -> InspectorFlags;
    #[cfg(target_arch = "wasm32")]
    fn set_inspector_on_close(&mut self, cb: Option<Rc<dyn Fn()>>);
    #[cfg(target_arch = "wasm32")]
    fn set_inspector_on_flags_change(&mut self, cb: Option<Rc<dyn Fn(InspectorFlags)>>);
    fn set_inspector_flags(&mut self, flags: InspectorFlags);
    fn set_inspector_flags_with_store(&mut self, store: &NodeStore, flags: InspectorFlags);
    fn toggle_inspector(&mut self) -> InspectorFlags;
    fn toggle_inspector_with_store(&mut self, store: &NodeStore) -> InspectorFlags;
    fn inspector_state(&self) -> Option<&WebInspectorState>;
}

impl WebBackendInspectorExt for WebBackend {
    #[inline]
    fn inspector_flags(&self) -> InspectorFlags {
        self.inspector_state()
            .map_or(InspectorFlags::NONE, WebInspectorState::flags)
    }

    #[cfg(target_arch = "wasm32")]
    fn set_inspector_on_close(&mut self, cb: Option<Rc<dyn Fn()>>) {
        let key = backend_hook_key(self);
        update_hooks(key, |h| h.on_close = cb.clone());
        if let Some(insp) = self
            .overlay_layer_mut()
            .and_then(|l| l.as_any_mut().downcast_mut::<WebInspectorState>())
        {
            insp.backend_key = key;
            if let Some(dom) = insp.dom.as_ref() {
                dom.set_on_close(cb.clone());
            }
            insp.on_close = cb;
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn set_inspector_on_flags_change(&mut self, cb: Option<Rc<dyn Fn(InspectorFlags)>>) {
        let key = backend_hook_key(self);
        update_hooks(key, |h| h.on_flags_change = cb.clone());
        if let Some(insp) = self
            .overlay_layer_mut()
            .and_then(|l| l.as_any_mut().downcast_mut::<WebInspectorState>())
        {
            insp.backend_key = key;
            if let Some(dom) = insp.dom.as_ref() {
                dom.set_on_flags_change(cb.clone());
            }
            insp.on_flags_change = cb;
        }
    }

    fn set_inspector_flags(&mut self, flags: InspectorFlags) {
        set_inspector_flags_inner(self, None, flags);
    }

    fn set_inspector_flags_with_store(&mut self, store: &NodeStore, flags: InspectorFlags) {
        set_inspector_flags_inner(self, Some(store), flags);
    }

    fn toggle_inspector(&mut self) -> InspectorFlags {
        let next = if self.inspector_flags().is_enabled() {
            InspectorFlags::NONE
        } else {
            InspectorFlags::ALL
        };
        self.set_inspector_flags(next);
        next
    }

    fn toggle_inspector_with_store(&mut self, store: &NodeStore) -> InspectorFlags {
        let next = if self.inspector_flags().is_enabled() {
            InspectorFlags::NONE
        } else {
            InspectorFlags::ALL
        };
        self.set_inspector_flags_with_store(store, next);
        next
    }

    #[inline]
    #[expect(clippy::disallowed_methods, reason = "DomOverlayLayer extension-point boundary (cold toggle/control path, never per-node)")]
    fn inspector_state(&self) -> Option<&WebInspectorState> {
        self.overlay_layer()
            .and_then(|l| l.as_any().downcast_ref::<WebInspectorState>())
    }
}

fn set_inspector_flags_inner(backend: &mut WebBackend, store: Option<&NodeStore>, flags: InspectorFlags) {
    if flags.is_empty() {
        backend.set_overlay_layer(None);
        return;
    }
    let stale = backend.inspector_state().is_some_and(|insp| {
        let detached = {
            #[cfg(target_arch = "wasm32")]
            {
                insp.dom.as_ref().is_some_and(|d| !d.is_connected())
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                false
            }
        };
        insp.flags.get().is_empty() || detached
    });
    #[cfg(target_arch = "wasm32")]
    let hook_key = backend_hook_key(backend);
    if stale || backend.inspector_state().is_none() {
        #[cfg_attr(not(target_arch = "wasm32"), allow(unused_mut))]
        let mut next = WebInspectorState::new(flags);
        #[cfg(target_arch = "wasm32")]
        {
            next.backend_key = hook_key;
        }
        backend.set_overlay_layer(Some(Box::new(next)));
    }
    #[cfg(target_arch = "wasm32")]
    let mount_root = backend.mount_root().cloned();
    #[cfg(target_arch = "wasm32")]
    let live_keys: Vec<NodeId> = if store.is_none() {
        let mut keys: Vec<NodeId> = backend
            .live_elements()
            .keys()
            .copied()
            .filter(|&id| id != NodeId::ROOT)
            .collect();
        keys.sort_unstable_by_key(|id| id.index());
        keys
    } else {
        Vec::new()
    };
    #[cfg(target_arch = "wasm32")]
    let live_count = backend.live_elements().len();

    #[cfg(target_arch = "wasm32")]
    let (layer_opt, live_elements) = backend.overlay_layer_and_live_elements_mut();
    #[cfg(not(target_arch = "wasm32"))]
    let layer_opt = backend.overlay_layer_mut();
    let Some(insp) = layer_opt.and_then(|l| l.as_any_mut().downcast_mut::<WebInspectorState>()) else {
        return;
    };
    insp.flags.set(flags);
    if let Some(store) = store {
        collect_sc_candidates(store, &mut insp.sc_candidates, &mut insp.walk_scratch);
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(mount_root) = mount_root {
        if store.is_none() && insp.sc_candidates.is_empty() {
            insp.sc_candidates.extend(live_keys);
        }
        insp.backend_key = hook_key;
        insp.last_node_count = live_count;
        let hooks = lookup_hooks(hook_key);
        let on_close = insp.on_close.clone().or(hooks.on_close);
        insp.on_close = on_close.clone();
        let on_flags_change = insp.on_flags_change.clone().or(hooks.on_flags_change);
        insp.on_flags_change = on_flags_change.clone();
        let overlay = insp.dom.get_or_insert_with(|| {
            crate::dom::WebInspectorOverlay::attach(
                mount_root,
                Rc::clone(&insp.flags),
                on_close,
                on_flags_change,
            )
        });
        overlay.sync_flags_and_view(
            flags,
            &insp.sc_candidates,
            live_elements,
            live_count,
            insp.last_commit_us,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;
    use nativeview_engine::StoreBackend;
    use nativeview_tables::tables::register_core_tables;

    #[test]
    fn reenable_after_hud_close_replaces_stale_inspector_state() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let child = {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            let n = tx.create();
            tx.edit::<Visual>(n).opacity(0.5);
            tx.set_children(NodeId::ROOT, &[n]);
            tx.commit_into(&mut changes);
            n
        };

        let mut backend = WebBackend::new();
        backend.commit(&store, &changes).expect("initial commit");
        backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
        assert_eq!(backend.inspector_flags(), InspectorFlags::ALL);
        assert_eq!(backend.inspector_state().expect("active").sc_candidates, vec![child]);

        // Mutate child so cumulative heat > 0 on the current inspector box.
        {
            let mut tx = store.tx();
            tx.edit::<Visual>(child).opacity(0.6);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("second commit");
        assert!(
            backend
                .inspector_state()
                .expect("active")
                .heat
                .heat_of(child)
                .is_some_and(|h| h.dirty_commits > 0)
        );

        // Simulate HUD `×` click clearing shared `flags` BEFORE deferred `on_close` drops the box.
        backend
            .inspector_state()
            .expect("box still allocated before microtask")
            .flags
            .set(InspectorFlags::NONE);
        assert_eq!(backend.inspector_flags(), InspectorFlags::NONE);

        // Re-enabling immediately must drop the stale box and allocate a fresh inspector state.
        backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
        let fresh = backend.inspector_state().expect("fresh inspector state");
        assert_eq!(fresh.flags(), InspectorFlags::ALL);
        assert!(fresh.heat.heat_of(child).is_none(), "stale heat must be dropped on re-enable");
        assert_eq!(fresh.sc_candidates, vec![child]);
    }
}
