//! Web DOM & SSR adapter for `nativeview-context-menu` (`WebTableSystem`).
//!
//! Attaches declaratively to any live host view node without altering its element tag or
//! children:
//! - Emits `data-nv-context-menu=""`, `aria-haspopup="menu"`, `data-nv-context-menu-disabled`,
//!   and fallback `aria-label` in both SSR and live DOM commits.
//! - On `wasm32`, installs root `contextmenu` + touch long-press (`CONTEXT_MENU_LONG_PRESS_MS`)
//!   listeners and renders a top-layer `popover="manual"` `role="menu"` surface with roving focus,
//!   nested submenus, tri-state `menuitemcheckbox`, `data-destructive`, viewport-clamped `(x, y)`
//!   positioning, and live `ContextMenuDeferred` updates.

#![warn(missing_docs)]

pub mod cascade;
pub mod html;
pub mod icons;
pub mod menu;
pub mod panel;
pub mod stack;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
mod wasm_cascade;
#[cfg(target_arch = "wasm32")]
mod wasm_events;
#[cfg(target_arch = "wasm32")]
mod wasm_triggers;

use std::sync::{Arc, Mutex};

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_context_menu::{
    ContextMenu, read_context_menu_deferred, read_context_menu_spec,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_engine::semantics::is_subtree_disabled;
use nativeview_tables::tables::{Accessibility, Interaction};

pub use icons::{render_icon_html, unpack_rgba_css};
pub use menu::{
    CachedMenuSpec, FlatMenuRow, MenuNavOutcome, MenuNavState, flatten_level, flatten_level_sized,
    render_menu_html,
};
pub use panel::{PanelChild, PanelHit};
pub use stack::{
    WebStackSizes, accessory_transition_css, build_popover_css, dismiss_revision_changed,
    layout_web_stack, preview_background_css, preview_border_radius, resolved_accessory_edge,
};

const CM_SPEC_MASK: u32 =
    (1u32 << ContextMenu::SPEC.word()) | (1u32 << ContextMenu::DEFERRED_RESOLUTION.word());
const CM_DISABLED_MASK: u32 = 1u32 << ContextMenu::DISABLED.word();
const CM_LABEL_MASK: u32 = 1u32 << ContextMenu::LABEL.word();
const CM_DISMISS_MASK: u32 = 1u32 << ContextMenu::DISMISS_REVISION.word();

struct CoreAttrs {
    effective_disabled: bool,
    has_explicit_label: bool,
}


impl CoreAttrs {
    #[inline]
    fn resolve(store: &NodeStore, node: NodeId, row_disabled: bool) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let core_disabled = is_subtree_disabled(store, node);
        Self {
            effective_disabled: row_disabled || core_disabled,
            has_explicit_label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
        }
    }
}

/// [`WebTableSystem`] plugin for [`ContextMenu`] (`nv.context_menu`).
#[derive(Debug, Default, Clone)]
pub struct ContextMenuWebSystem {
    active_specs: Arc<Mutex<HashMap<NodeId, (CachedMenuSpec, bool)>>>,
}

impl ContextMenuWebSystem {
    /// Creates a new [`ContextMenuWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted nodes carrying `nv.context_menu`.
    #[inline]
    pub fn active_count(&self) -> usize {
        self.active_specs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Returns a cloned snapshot of the cached resolved menu spec for `node`, if mounted.
    #[inline]
    pub fn cached_spec(&self, node: NodeId) -> Option<CachedMenuSpec> {
        self.active_specs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|(s, _)| s.clone())
    }

    /// Returns the last committed `dismiss_revision` for `node`, if mounted.
    #[inline]
    pub fn dismiss_revision(&self, node: NodeId) -> Option<u32> {
        self.active_specs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|(s, _)| s.dismiss_revision)
    }
}

impl WebTableSystem for ContextMenuWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        ContextMenu::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        0
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS | WebTableCaps::REMOVE_NODE | WebTableCaps::ROOT_LISTENERS
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit() | Interaction::slot().bit())
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        _tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<ContextMenu>(node) else {
            return;
        };
        let core = CoreAttrs::resolve(store, node, row.disabled());
        write_attr("data-nv-context-menu", "", out);
        if core.effective_disabled {
            write_attr("data-nv-context-menu-disabled", "true", out);
        } else {
            write_attr("aria-haspopup", "menu", out);
        }
        let label = row.label();
        if !core.has_explicit_label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<ContextMenu>(node) else {
            return;
        };
        let core = CoreAttrs::resolve(store, node, row.disabled());
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX;

        let dismiss_rev = row.dismiss_revision();
        let spec_dirty = sync_all || (dirty_words & CM_SPEC_MASK) != 0;
        let dismiss_dirty = sync_all || (dirty_words & CM_DISMISS_MASK) != 0;
        let (cached, dismiss_bumped) = if spec_dirty || watched_only {
            let resolved = read_context_menu_spec(store, row.spec())
                .map(|s| {
                    let def = read_context_menu_deferred(store, row.deferred_resolution());
                    CachedMenuSpec::from_views(s, def).with_dismiss_revision(dismiss_rev)
                })
                .unwrap_or_else(|| CachedMenuSpec::default().with_dismiss_revision(dismiss_rev));
            let mut map = self
                .active_specs
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let prev_rev = map.get(&node).map(|(s, _)| s.dismiss_revision);
            let bumped = dismiss_revision_changed(prev_rev, dismiss_rev);
            map.insert(node, (resolved.clone(), core.effective_disabled));
            (Some(resolved), bumped)
        } else {
            let mut map = self
                .active_specs
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let bumped = if let Some(entry) = map.get_mut(&node) {
                entry.1 = core.effective_disabled;
                if dismiss_dirty {
                    let prev = entry.0.dismiss_revision;
                    entry.0.dismiss_revision = dismiss_rev;
                    prev != dismiss_rev
                } else {
                    false
                }
            } else {
                false
            };
            (None, bumped)
        };

        if sync_all || watched_only {
            ctx.set_attr(node, "data-nv-context-menu", "");
        }
        if sync_all || watched_only || (dirty_words & CM_DISABLED_MASK) != 0 {
            if core.effective_disabled {
                ctx.set_attr(node, "data-nv-context-menu-disabled", "true");
                ctx.remove_attr(node, "aria-haspopup");
            } else {
                ctx.remove_attr(node, "data-nv-context-menu-disabled");
                ctx.set_attr(node, "aria-haspopup", "menu");
            }
        }
        if sync_all || watched_only || (dirty_words & CM_LABEL_MASK) != 0 {
            let label = row.label();
            ctx.sync_fallback_attr(
                node,
                "aria-label",
                core.has_explicit_label,
                (!label.is_empty()).then_some(label),
            );
        }

        #[cfg(target_arch = "wasm32")]
        if core.effective_disabled || dismiss_bumped {
            wasm::close_open_popover_if_matching(node, true);
        } else if let Some(ref resolved) = cached {
            wasm::refresh_open_popover_if_matching(node, resolved);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (cached, dismiss_bumped);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.active_specs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node);
        #[cfg(target_arch = "wasm32")]
        wasm::close_open_popover_if_matching(node, true);
    }

    fn reset(&self) {
        self.active_specs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        #[cfg(target_arch = "wasm32")]
        wasm::close_open_popover(false);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let has_active = !self
            .active_specs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        if !has_active {
            ctx.detach();
            wasm::close_open_popover(false);
            return;
        }
        if ctx.is_attached() {
            return;
        }
        wasm::attach_root_listeners(ctx, &self.active_specs);
    }
}

/// Registers [`ContextMenuWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(ContextMenuWebSystem::new());
}

#[cfg(test)]
mod tests;
