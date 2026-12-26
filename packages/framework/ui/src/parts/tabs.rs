//! Canonical reactive [`TabsContext`] and [`TabListVariant`] published in `nativeview_ui::parts`.
//!
//! Defining [`TabsContext`] here ensures that a copied `TabTrigger` or `TabPanel` resolves an
//! enclosing library `TabsRoot` (and a copied `TabsRoot` provides context to library triggers and
//! panels) using the exact same [`core::any::TypeId`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_engine::is_subtree_disabled;
use nativeview_engine::semantics::{resolve_effective_visibility_hidden, StaticSemanticOracle};
use nativeview_reactive::{provide_context, try_use_context, untrack, LocalSignal};
use nativeview_store::{NodeId, NodeStore, MAX_TREE_DEPTH};
use nativeview_tables::tables::{Accessibility, AriaRole, Display, Layout, Visibility, Visual};
use nativeview_view::{ControlledSignal, NodeRef};

use crate::focus::{FocusableEntry, Orientation, RovingFocus};
use crate::recipes::TabsSlots;

/// Visual surface style for [`crate::TabList`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabListVariant {
    /// Standard subtle tab bar surface (default; automatically upgrades to Liquid Glass when
    /// `Theme::prefers_glass_chrome()` is `true`).
    #[default]
    Surface,
    /// Translucent Liquid Glass tab bar (`nv.glass`) over backdrop content.
    Glass,
    /// Unadorned surface that never auto-upgrades to Liquid Glass, allowing custom sliding-pill
    /// indicators to own the sole active highlight across all OS themes.
    Plain,
}

nativeview_abi::impl_variant_cases!(TabListVariant => Surface, Glass, Plain);

/// Reactive context provided by [`crate::TabsRoot`] to [`crate::TabList`], [`crate::TabTrigger`],
/// and [`crate::TabPanel`].
#[derive(Clone)]
pub struct TabsContext {
    active: ControlledSignal<String>,
    tabs: Rc<RefCell<HashMap<NodeId, String>>>,
    root_node: NodeRef,
    orientation: Orientation,
    id_prefix: String,
    slots: TabsSlots,
    glass_list: LocalSignal<bool>,
    has_panels: Rc<Cell<bool>>,
}

impl TabsContext {
    /// Creates and provides a new [`TabsContext`] into the current reactive scope.
    pub fn provide(
        active: ControlledSignal<String>,
        root_node: NodeRef,
        orientation: Orientation,
        id_prefix: String,
        slots: TabsSlots,
    ) -> Self {
        let ctx = Self {
            active,
            tabs: Rc::new(RefCell::new(HashMap::default())),
            root_node,
            orientation,
            id_prefix,
            slots,
            glass_list: LocalSignal::new(false),
            has_panels: Rc::new(Cell::new(true)),
        };
        provide_context(ctx.clone());
        ctx
    }

    /// Configures whether this tab root renders matching [`crate::TabPanel`] elements (and should
    /// therefore emit `aria-controls` on each [`crate::TabTrigger`]).
    #[inline]
    pub fn set_has_panels(&self, has_panels: bool) {
        self.has_panels.set(has_panels);
    }

    /// Returns `true` when matching [`crate::TabPanel`] elements are expected for this tab root.
    #[inline]
    pub fn has_panels(&self) -> bool {
        self.has_panels.get()
    }

    /// Reads the enclosing [`TabsContext`] from the current reactive scope, if present.
    #[inline]
    pub fn try_use() -> Option<Self> {
        try_use_context::<Self>()
    }

    /// Returns the controlled active tab value signal.
    #[inline]
    pub fn active(&self) -> &ControlledSignal<String> {
        &self.active
    }

    /// Returns the tabs layout orientation (`Horizontal` or `Vertical`).
    #[inline]
    pub const fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Returns the slot overrides supplied to [`crate::TabsRoot`].
    #[inline]
    pub fn slots(&self) -> &TabsSlots {
        &self.slots
    }

    /// Returns the reactive signal tracking whether [`crate::TabList`] uses Liquid Glass chrome.
    #[inline]
    pub const fn glass_list(&self) -> LocalSignal<bool> {
        self.glass_list
    }

    /// Registers a live mounted [`crate::TabTrigger`] node with its tab `value`.
    pub fn register_node(&self, node: NodeId, value: String) {
        self.tabs.borrow_mut().insert(node, value);
    }

    /// Unregisters a [`crate::TabTrigger`] node on unmount.
    pub fn unregister_node(&self, node: NodeId) {
        self.tabs.borrow_mut().remove(&node);
    }

    /// Selects `next` if it differs from the currently active tab.
    pub fn select(&self, next: String) {
        if untrack(|| self.active.get()) != next {
            self.active.set(next);
        }
    }

    /// Collects live, visible [`crate::TabTrigger`] entries owned by this `TabsContext` in exact
    /// pre-order [`NodeStore`] tree order under the enclosing `tablist` (or `TabsRoot` fallback).
    pub fn collect_live_tabs(&self, store: &NodeStore, from: NodeId) -> Vec<FocusableEntry> {
        let root_bound = self.root_node.get().filter(|&id| store.is_live(id));
        let mut scope_root = None;
        if root_bound != Some(from) {
            let mut cur = store.parent(from);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(p) = cur else {
                    break;
                };
                if store
                    .try_row::<Accessibility>(p)
                    .and_then(|a| a.role())
                    == Some(AriaRole::TabList)
                {
                    scope_root = Some(p);
                    break;
                }
                if root_bound == Some(p) {
                    break;
                }
                let next = store.parent(p);
                if next == Some(p) {
                    break;
                }
                cur = next;
            }
        }
        let root = scope_root.or(root_bound).unwrap_or(from);

        let tabs = self.tabs.borrow();
        let mut items = Vec::with_capacity(tabs.len());
        let mut stack = Vec::with_capacity(16);
        if store.is_live(root) && store.is_connected(root) {
            let parent_hidden = store
                .parent(root)
                .filter(|&p| p != root)
                .is_some_and(|p| {
                    resolve_effective_visibility_hidden(store, &StaticSemanticOracle, p)
                });
            stack.push((root, parent_hidden));
        }
        while let Some((node, parent_hidden)) = stack.pop() {
            if !store.is_live(node)
                || store
                    .try_row::<Layout>(node)
                    .is_some_and(|l| l.display() == Display::None)
            {
                continue;
            }
            let node_hidden = match store
                .try_row::<Visual>(node)
                .map_or(Visibility::Inherit, |v| v.visibility())
            {
                Visibility::Hidden => true,
                Visibility::Visible => false,
                Visibility::Inherit => parent_hidden,
            };
            if let Some(val) = tabs.get(&node) {
                if !node_hidden {
                    items.push(FocusableEntry::disabled(
                        val.clone(),
                        is_subtree_disabled(store, node),
                    ));
                }
                continue;
            }
            let children = store.children(node);
            for &child in children.iter().rev() {
                stack.push((child, node_hidden));
            }
        }
        items
    }

    /// Moves active tab selection according to WAI-ARIA arrow/`Home`/`End` navigation.
    pub fn navigate_key(&self, store: &NodeStore, current_node: NodeId, key: &str) -> bool {
        let items = self.collect_live_tabs(store, current_node);
        let mut roving = RovingFocus::with_items(self.orientation, items);
        let cur = untrack(|| self.active.get());
        let _ = roving.set_active_id(&cur);
        if let Some(next_idx) = roving.handle_key(key)
            && let Some(entry) = roving.items().get(next_idx)
        {
            self.select(entry.id.clone());
            true
        } else {
            false
        }
    }

    /// Canonical DOM/a11y id for the trigger matching `value`.
    pub fn tab_id(&self, value: &str) -> String {
        format!("{}-tab-{value}", self.id_prefix)
    }

    /// Canonical DOM/a11y id for the panel matching `value`.
    pub fn panel_id(&self, value: &str) -> String {
        format!("{}-panel-{value}", self.id_prefix)
    }
}
