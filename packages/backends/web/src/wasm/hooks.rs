//! Trait-object lazy subsystem hook slots for `wasm32` [`crate::WebBackend`].
//!
//! Storing `Option<Box<dyn *Hook>>` (initialized to `None`) keeps every concrete subsystem type,
//! its vtable, and its `Drop` glue completely absent from `WebBackend::new` and `WebBackend::drop`.
//! Each `ensure_*` helper guards lazy instantiation behind a 1-byte link-time
//! `nativeview_tables::usage::*_used()` witness so LTO automatically dead-strips unused
//! subsystems (including `nativeview-layout` and `nativeview-engine::shape`) with zero manual
//! Cargo feature flags.

use nativeview_abi::hash::{HashMap, HashSet};
use nativeview_abi::DisplayCornerRadii;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{Overlay, Responsive};

use crate::events::{EventSinks, WebEventState};
use crate::overlay_anchor::stacked::Stacks;
use crate::overlay_anchor::{
    FallbackSyncState, OverlayAnchorFallbackManager, should_reposition_overlay_anchors,
};
use crate::table_system::shadow::DomShadow;
use crate::wasm::anchors::reconcile_anchor_targets_inner;
use crate::wasm::box_shape::{BoxShapeOverlayManager, ConcentricShapeSink};
use crate::wasm::concentric::ConcentricManager;
use crate::wasm::layout_observer::LayoutObserver;
use crate::wasm::scroll_dom::MaintainScrollState;
use crate::wasm::theme_color::DocumentColorScheme;

/// Lazy hook slot for CSS anchor positioning fallback + anchor-target ownership tracking.
pub(crate) trait AnchorFallbackHook {
    fn clear(&mut self);
    fn remove(&mut self, id: NodeId) -> FallbackSyncState;
    fn sync_node(&mut self, store: &NodeStore, id: NodeId, el: &web_sys::Element) -> FallbackSyncState;
    fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element);
    fn reposition_if_dirty(&mut self);
    fn on_detached(&mut self, changes: &ChangeSet, dom_shadow: &mut DomShadow);
    fn reconcile_targets(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        created: &HashSet<NodeId>,
    ) -> Vec<NodeId>;
    fn post_commit_reposition(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        scroll_synced: bool,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        dom_shadow: &mut DomShadow,
    );
}

#[derive(Default)]
struct AnchorFallbackState {
    manager: OverlayAnchorFallbackManager,
    targets: HashMap<NodeId, NodeId>,
    stacks: Stacks,
}

impl AnchorFallbackHook for AnchorFallbackState {
    fn clear(&mut self) {
        self.manager.clear();
        self.targets.clear();
        self.stacks.clear();
    }

    fn remove(&mut self, id: NodeId) -> FallbackSyncState {
        self.manager.remove(id)
    }

    fn sync_node(&mut self, store: &NodeStore, id: NodeId, el: &web_sys::Element) -> FallbackSyncState {
        self.manager.sync_node(store, id, el)
    }

    fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) {
        self.manager.reapply_cached_inline(id, el);
    }

    fn reposition_if_dirty(&mut self) {
        if self.manager.take_dirty() && !self.manager.is_empty() {
            self.manager.reposition_all();
        }
    }

    fn on_detached(&mut self, changes: &ChangeSet, dom_shadow: &mut DomShadow) {
        for slot in [Overlay::slot(), Responsive::slot()] {
            if let Some(tc) = changes.table(slot) {
                for &id in &tc.detached {
                    if self.manager.remove(id) == FallbackSyncState::Exited {
                        dom_shadow.invalidate_attr(id, "style");
                    }
                }
            }
        }
    }

    fn reconcile_targets(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        created: &HashSet<NodeId>,
    ) -> Vec<NodeId> {
        let mut resync = reconcile_anchor_targets_inner(&mut self.targets, store, changes, created);
        self.stacks.reconcile(store, changes, &mut resync);
        resync
    }

    fn post_commit_reposition(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        scroll_synced: bool,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        dom_shadow: &mut DomShadow,
    ) {
        if let Some(tc) = changes.table(Responsive::slot()) {
            for &nid in tc.nodes.iter().chain(&tc.detached) {
                let mut cur = store.parent(nid).filter(|&p| p != nid);
                for _ in 0..nativeview_store::MAX_TREE_DEPTH {
                    let Some(anc) = cur else { break };
                    if store.is_live(anc)
                        && (store.has::<Overlay>(anc)
                            || store
                                .try_row::<Responsive>(anc)
                                .is_some_and(|r| r.has_anchor_target()))
                    {
                        if let Some(ael) = live_elements.get(&anc) {
                            if self.manager.sync_node(store, anc, ael) == FallbackSyncState::Exited {
                                dom_shadow.invalidate_attr(anc, "style");
                            }
                        }
                        break;
                    }
                    cur = store.parent(anc).filter(|&p| p != anc);
                }
            }
        }
        let fallback_dirty = self.manager.take_dirty();
        if should_reposition_overlay_anchors(
            !self.manager.is_empty(),
            fallback_dirty,
            scroll_synced,
            store,
            changes,
            &self.targets,
        ) {
            self.manager.resolve_anchor_elements(store, live_elements);
            self.manager.reposition_all();
        }
    }
}

#[inline(always)]
pub(crate) fn ensure_anchor_fallback(
    slot: &mut Option<Box<dyn AnchorFallbackHook>>,
) -> Option<&mut dyn AnchorFallbackHook> {
    if !nativeview_tables::usage::anchor_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(AnchorFallbackState::default())))
}

/// Lazy hook slot for sparse custom `Visual::border_shape` / `clip_path` / `DashPattern` /
/// `Cutout` SVG overlays.
pub(crate) trait BoxShapeHook {
    fn clear(&mut self);
    fn remove(&mut self, id: NodeId);
    fn has_chrome_element(&self, parent: NodeId) -> bool;
    fn is_chrome_element(&self, parent: NodeId, el: &web_sys::Element) -> bool;
    fn is_tracked(&self, id: NodeId) -> bool;
    fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element);
    fn concentric_sink(&self) -> ConcentricShapeSink;
    #[allow(clippy::too_many_arguments)]
    fn sync(
        &mut self,
        doc: &web_sys::Document,
        id_scope: Option<&str>,
        store: &NodeStore,
        changes: &ChangeSet,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        dom_shadow: &mut DomShadow,
        resync: &mut Vec<NodeId>,
    );
}

impl BoxShapeHook for BoxShapeOverlayManager {
    fn clear(&mut self) { BoxShapeOverlayManager::clear(self); }
    fn remove(&mut self, id: NodeId) { let _ = BoxShapeOverlayManager::remove(self, id); }
    fn has_chrome_element(&self, parent: NodeId) -> bool { BoxShapeOverlayManager::has_chrome_element(self, parent) }
    fn is_chrome_element(&self, parent: NodeId, el: &web_sys::Element) -> bool { BoxShapeOverlayManager::is_chrome_element(self, parent, el) }
    fn is_tracked(&self, id: NodeId) -> bool { BoxShapeOverlayManager::is_tracked(self, id) }
    fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) { BoxShapeOverlayManager::reapply_cached_inline(self, id, el); }
    fn concentric_sink(&self) -> ConcentricShapeSink { BoxShapeOverlayManager::concentric_sink(self) }
    fn sync(
        &mut self,
        doc: &web_sys::Document,
        id_scope: Option<&str>,
        store: &NodeStore,
        changes: &ChangeSet,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        dom_shadow: &mut DomShadow,
        resync: &mut Vec<NodeId>,
    ) {
        BoxShapeOverlayManager::sync(self, doc, id_scope, store, changes, live_elements, retagged, dom_shadow, resync);
    }
}

#[inline(always)]
pub(crate) fn ensure_box_shape(
    slot: &mut Option<Box<dyn BoxShapeHook>>,
) -> Option<&mut dyn BoxShapeHook> {
    if !nativeview_tables::usage::box_shape_used()
        && !nativeview_tables::usage::box_borders_used()
        && !nativeview_tables::usage::mask_image_used()
        && !nativeview_tables::usage::concentric_corners_used()
    {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(BoxShapeOverlayManager::default())))
}

/// Lazy hook slot for sparse `CornerRadiusMode::Concentric` geometric radius resolution.
pub(crate) trait ConcentricHook {
    fn clear(&mut self);
    fn remove(&mut self, id: NodeId);
    fn is_tracked(&self, id: NodeId) -> bool;
    fn set_display_corners(&mut self, corners: DisplayCornerRadii);
    fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element);
    #[allow(clippy::too_many_arguments)]
    fn sync(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        dom_shadow: &mut DomShadow,
        shape_sink: Option<ConcentricShapeSink>,
        resync: &mut Vec<NodeId>,
    );
}

impl ConcentricHook for ConcentricManager {
    fn clear(&mut self) { ConcentricManager::clear(self); }
    fn remove(&mut self, id: NodeId) { let _ = ConcentricManager::remove(self, id); }
    fn is_tracked(&self, id: NodeId) -> bool { ConcentricManager::is_tracked(self, id) }
    fn set_display_corners(&mut self, corners: DisplayCornerRadii) { ConcentricManager::set_display_corners(self, corners); }
    fn reapply_cached_inline(&self, id: NodeId, el: &web_sys::Element) { ConcentricManager::reapply_cached_inline(self, id, el); }
    fn sync(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        dom_shadow: &mut DomShadow,
        shape_sink: Option<ConcentricShapeSink>,
        resync: &mut Vec<NodeId>,
    ) {
        ConcentricManager::sync(self, store, changes, live_elements, retagged, dom_shadow, shape_sink, resync);
    }
}

#[inline(always)]
pub(crate) fn ensure_concentric(
    slot: &mut Option<Box<dyn ConcentricHook>>,
    display_corners: DisplayCornerRadii,
) -> Option<&mut dyn ConcentricHook> {
    if !nativeview_tables::usage::concentric_corners_used() {
        return None;
    }
    let hook = slot.get_or_insert_with(|| {
        let mut mgr = ConcentricManager::default();
        mgr.set_display_corners(display_corners);
        Box::new(mgr)
    });
    Some(&mut **hook)
}

/// Lazy hook slot for page-surface document `color-scheme` and `<meta name="theme-color">`.
pub(crate) trait ThemeColorHook {
    fn sync(&mut self, doc: &web_sys::Document, store: &NodeStore, changes: &ChangeSet);
    fn release(&mut self, doc: &web_sys::Document);
}

impl ThemeColorHook for DocumentColorScheme {
    fn sync(&mut self, doc: &web_sys::Document, store: &NodeStore, changes: &ChangeSet) {
        DocumentColorScheme::sync(self, doc, store, changes);
    }
    fn release(&mut self, doc: &web_sys::Document) {
        DocumentColorScheme::release(self, doc);
    }
}

#[inline(always)]
pub(crate) fn ensure_theme_color(
    slot: &mut Option<Box<dyn ThemeColorHook>>,
) -> Option<&mut dyn ThemeColorHook> {
    if !nativeview_tables::usage::color_scheme_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(DocumentColorScheme::default())))
}

/// Lazy hook slot for `Scroll::maintain_visible_content_position` anchor capture & restore.
pub(crate) trait MaintainScrollHook {
    fn clear(&mut self);
    #[cfg(feature = "hydrate")]
    fn track_node(&mut self, node: NodeId);
    fn sync_nodes(&mut self, store: &NodeStore, changes: &ChangeSet);
    fn capture_anchors(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        pending_css: bool,
        live_elements: &HashMap<NodeId, web_sys::Element>,
    );
    fn restore_anchors(
        &mut self,
        store: &NodeStore,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        last_requested_scroll_seq: &[(NodeId, u32)],
        apply_scroll: &mut dyn FnMut(NodeId, &web_sys::Element, f64, f64) -> bool,
    ) -> bool;
}

#[inline(always)]
pub(crate) fn ensure_maintain_scroll(
    slot: &mut Option<Box<dyn MaintainScrollHook>>,
) -> Option<&mut dyn MaintainScrollHook> {
    if !nativeview_tables::usage::maintain_scroll_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(MaintainScrollState::default())))
}

/// Lazy hook slot for document-unique `SharedTransition` `view-transition-name` tracking.
pub(crate) trait ViewTransitionHook {
    fn clear(&mut self);
    fn name_of(&self, id: NodeId) -> Option<&str>;
    fn refresh(&mut self, store: &NodeStore, changes: &ChangeSet) -> Vec<NodeId>;
}

#[derive(Default)]
struct ViewTransitionState {
    names: HashMap<NodeId, String>,
}

impl ViewTransitionHook for ViewTransitionState {
    fn clear(&mut self) {
        self.names.clear();
    }

    fn name_of(&self, id: NodeId) -> Option<&str> {
        self.names.get(&id).map(String::as_str)
    }

    fn refresh(&mut self, store: &NodeStore, changes: &ChangeSet) -> Vec<NodeId> {
        crate::wasm::element::refresh_view_transition_names_inner(&mut self.names, store, changes)
    }
}

#[inline(always)]
pub(crate) fn ensure_view_transition(
    slot: &mut Option<Box<dyn ViewTransitionHook>>,
) -> Option<&mut dyn ViewTransitionHook> {
    if !nativeview_tables::usage::shared_transition_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(ViewTransitionState::default())))
}

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function nv_install_view_transition_listeners() {
  const win = typeof window !== "undefined" ? window : null;
  const doc = typeof document !== "undefined" ? document : null;
  if (!win || !doc || win.__nvVtInit) return;
  win.__nvVtInit = 1;
  const KEY = "__nv_vt_dir";
  const resolveDir = (act) => {
    if (!act) return null;
    const t = act.navigationType;
    if (t === "traverse") {
      const f = act.from?.index, to = act.entry?.index;
      if (typeof f === "number" && typeof to === "number" && f >= 0 && to >= 0) {
        if (to < f) return "back";
        if (to > f) return "forward";
      }
      return "traverse";
    }
    if (t === "push") return "forward";
    if (t === "replace" || t === "reload") return t;
    return null;
  };
  const noop = () => {};
  let activeVt = null;
  const settle = (vt, cleanup) => {
    vt.ready?.catch?.(noop);
    vt.updateCallbackDone?.catch?.(noop);
    vt.finished?.then?.(cleanup, cleanup);
  };
  const apply = (vt, dir) => {
    if (!vt) return;
    activeVt = vt;
    const root = doc.documentElement;
    if (win.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches) {
      root.dataset.nvVtReduced = "1";
      delete root.dataset.nvVtDir;
      try { vt.types?.add?.("reduced-motion"); } catch {}
      try { vt.skipTransition?.(); } catch {}
      settle(vt, () => {
        if (activeVt !== vt) return;
        activeVt = null;
        delete root.dataset.nvVtReduced;
        delete root.dataset.nvVtDir;
      });
      return;
    }
    delete root.dataset.nvVtReduced;
    root.dataset.nvVtDir = dir;
    try { vt.types?.add?.(dir); } catch {}
    settle(vt, () => {
      if (activeVt !== vt) return;
      activeVt = null;
      delete root.dataset.nvVtDir;
    });
  };
  win.addEventListener("pageswap", (ev) => {
    const dir = resolveDir(ev.activation) ?? "forward";
    try { sessionStorage.setItem(KEY, JSON.stringify({ d: dir, u: ev.activation?.entry?.url ?? "", t: Date.now() })); } catch {}
    apply(ev.viewTransition, dir);
  });
  win.addEventListener("pagereveal", (ev) => {
    let dir = resolveDir(win.navigation?.activation);
    if (!dir) {
      try {
        const raw = sessionStorage.getItem(KEY);
        if (raw) {
          sessionStorage.removeItem(KEY);
          const p = JSON.parse(raw);
          if (p && typeof p.d === "string" && Date.now() - (p.t ?? 0) < 5000 && (!p.u || p.u === location.href)) dir = p.d;
        }
      } catch {}
    } else {
      try { sessionStorage.removeItem(KEY); } catch {}
    }
    apply(ev.viewTransition, dir ?? "forward");
  });
}
"#)]
extern "C" {
    fn nv_install_view_transition_listeners();
}

#[inline(always)]
pub(crate) fn install_view_transition_listeners() {
    nv_install_view_transition_listeners();
}

/// Lazy hook slot for per-node `LayoutEvent::{Layout, Resize}` `ResizeObserver`.
pub(crate) trait LayoutObserverHook {
    fn attach(&mut self, mount_root: web_sys::Element, sinks: EventSinks);
    fn is_active(&self) -> bool;
    fn observed_count(&self) -> usize;
    fn clear(&mut self);
    fn detach(&mut self);
    fn sync(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        state: &WebEventState,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        media: &nativeview_tables::media::MediaEnv,
        interaction: Option<&nativeview_engine::InteractionTracker>,
    );
    fn refresh_style_visibility(
        &mut self,
        store: &NodeStore,
        state: &WebEventState,
        media: &nativeview_tables::media::MediaEnv,
        interaction: Option<&nativeview_engine::InteractionTracker>,
    );
    /// Emits any pending style-driven visibility transitions after caller `RefCell` borrows drop.
    fn flush_visibility_transitions(&mut self);
}

impl LayoutObserverHook for LayoutObserver {
    fn attach(&mut self, mount_root: web_sys::Element, sinks: EventSinks) {
        LayoutObserver::attach(self, mount_root, sinks);
    }
    fn is_active(&self) -> bool { LayoutObserver::is_active(self) }
    fn observed_count(&self) -> usize { LayoutObserver::observed_count(self) }
    fn clear(&mut self) { LayoutObserver::clear(self); }
    fn detach(&mut self) { LayoutObserver::detach(self); }
    fn sync(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        state: &WebEventState,
        live_elements: &HashMap<NodeId, web_sys::Element>,
        retagged: &[NodeId],
        media: &nativeview_tables::media::MediaEnv,
        interaction: Option<&nativeview_engine::InteractionTracker>,
    ) {
        LayoutObserver::sync(self, store, changes, state, live_elements, retagged, media, interaction);
    }
    fn refresh_style_visibility(
        &mut self,
        store: &NodeStore,
        state: &WebEventState,
        media: &nativeview_tables::media::MediaEnv,
        interaction: Option<&nativeview_engine::InteractionTracker>,
    ) {
        LayoutObserver::refresh_style_visibility(self, store, state, media, interaction);
    }
    fn flush_visibility_transitions(&mut self) {
        LayoutObserver::flush_visibility_transitions(self);
    }
}

#[inline(always)]
pub(crate) fn ensure_layout_observer(
    slot: &mut Option<Box<dyn LayoutObserverHook>>,
) -> Option<&mut dyn LayoutObserverHook> {
    if !nativeview_tables::usage::layout_events_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| Box::new(LayoutObserver::default())))
}

/// Lazy hook slot for the runtime CSS-in-Rust stylesheet compiler ([`crate::StyleSheetCache`]).
///
/// Apps that only emit static pre-extracted CSS classes (`class_tokens`) + inline styles never
/// mark [`nativeview_tables::usage::runtime_css_used`], allowing LTO to dead-strip
/// `StyleSheetCache`, `resolve_store_node_style_scoped_with_active`,
/// `write_store_node_css_scoped_opts`, `emit_row_patch_decls`, and `document_host::cascade`.
pub(crate) trait StyleSheetHook {
    fn set_id_scope(&mut self, scope: Option<String>);
    fn set_class_naming(&mut self, naming: crate::CssClassNaming);
    fn class_naming(&self) -> crate::CssClassNaming;
    fn clear(&mut self);
    fn rule_count(&self) -> usize;
    #[cfg(feature = "hydrate")]
    fn seed_ssr_hashes_csv(&mut self, hashes_csv: &str);
    fn resolve_node(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &crate::WebTableRegistry,
    ) -> std::rc::Rc<crate::stylesheet::AppliedStyle>;
    fn resolve_node_with_active(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &crate::WebTableRegistry,
        active: u128,
    ) -> std::rc::Rc<crate::stylesheet::AppliedStyle>;
    fn has_pending_rules(&self) -> bool;
    fn sync_token_palettes(&mut self, store: &NodeStore);
    fn flush_to_dom(&mut self, doc: &web_sys::Document);
    fn release_palette_sheet(&mut self);
}

impl StyleSheetHook for crate::StyleSheetCache {
    fn set_id_scope(&mut self, scope: Option<String>) {
        crate::StyleSheetCache::set_id_scope(self, scope);
    }
    fn set_class_naming(&mut self, naming: crate::CssClassNaming) {
        crate::StyleSheetCache::set_class_naming(self, naming);
    }
    fn class_naming(&self) -> crate::CssClassNaming {
        crate::StyleSheetCache::class_naming(self)
    }
    fn clear(&mut self) {
        crate::StyleSheetCache::clear(self);
    }
    fn rule_count(&self) -> usize {
        crate::StyleSheetCache::rule_count(self)
    }
    #[cfg(feature = "hydrate")]
    fn seed_ssr_hashes_csv(&mut self, hashes_csv: &str) {
        crate::StyleSheetCache::seed_ssr_hashes(self, hashes_csv.split(','));
    }
    fn resolve_node(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &crate::WebTableRegistry,
    ) -> std::rc::Rc<crate::stylesheet::AppliedStyle> {
        crate::StyleSheetCache::resolve_node(self, store, id, systems)
    }
    fn resolve_node_with_active(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &crate::WebTableRegistry,
        active: u128,
    ) -> std::rc::Rc<crate::stylesheet::AppliedStyle> {
        crate::StyleSheetCache::resolve_node_with_active(self, store, id, systems, active)
    }
    fn has_pending_rules(&self) -> bool {
        crate::StyleSheetCache::has_pending_rules(self)
    }
    fn sync_token_palettes(&mut self, store: &NodeStore) {
        if nativeview_tables::usage::token_palette_used() {
            crate::StyleSheetCache::sync_token_palettes(self, store);
        }
    }
    fn flush_to_dom(&mut self, doc: &web_sys::Document) {
        crate::StyleSheetCache::flush_to_dom(self, doc);
    }
    fn release_palette_sheet(&mut self) {
        crate::StyleSheetCache::release_palette_sheet(self);
    }
}

#[inline(always)]
pub(crate) fn ensure_stylesheet<'a>(
    slot: &'a mut Option<Box<dyn StyleSheetHook>>,
    id_scope: Option<&str>,
    class_naming: crate::CssClassNaming,
    naming_explicit: bool,
) -> Option<&'a mut dyn StyleSheetHook> {
    if !nativeview_tables::usage::runtime_css_used() {
        return None;
    }
    Some(&mut **slot.get_or_insert_with(|| {
        let mut sheet = crate::StyleSheetCache::live();
        if let Some(scope) = id_scope {
            sheet.set_id_scope(Some(scope.to_owned()));
        }
        if naming_explicit {
            sheet.set_class_naming(class_naming);
        }
        Box::new(sheet)
    }))
}
