//! Reactive context, persistent parent lineage, memoized collapsed-ancestor resolution, and
//! DOM/tree-order keyboard navigation for [`crate::widgets::sidebar`].

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_interop::traits::{Locale, try_use_trait};
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, Memo, provide_context, try_use_context, untrack,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::LayoutDirection;
use nativeview_view::{ControlledSignal, NodeRef};

use crate::widgets::choice_group::collect_live_choice_items;

use super::state::{
    MAX_SIDEBAR_DEPTH, SidebarCollapseBehavior, SidebarEntry, SidebarKeyActionRef, SidebarMode,
    SidebarState,
};

#[derive(Clone)]
pub(super) struct RegisteredSidebarRow {
    pub(super) node: Option<NodeId>,
    pub(super) entry: SidebarEntry,
    pub(super) disabled: CopyProp<bool>,
}

/// Parent subgroup context installed by [`super::Subgroup`] so nested [`super::Item`]s
/// automatically record their `parent_id`, nesting depth, and reactive visibility.
#[derive(Clone)]
pub(super) struct SidebarParentContext {
    pub(super) parent_id: String,
    pub(super) depth: u16,
    pub(super) visible: CopyProp<bool>,
}

/// Shared reactive context provided by [`super::Root`] to every sidebar part (`Panel`, `Body`,
/// `Item`, `Subgroup`, `Trigger`, `ActiveIndicator`, `HoverIndicator`, and custom controls via
/// [`use_sidebar`]).
#[derive(Clone)]
pub struct SidebarContext {
    active: ControlledSignal<Option<String>>,
    mode: ControlledSignal<SidebarMode>,
    mobile_open: ControlledSignal<bool>,
    is_mobile: LocalSignal<bool>,
    panel_width_px: LocalSignal<f32>,
    collapse_behavior: CopyProp<SidebarCollapseBehavior>,
    direction: CopyProp<Option<LayoutDirection>>,
    expanded: LocalSignal<Vec<String>>,
    focused_id: LocalSignal<Option<String>>,
    roster: LocalSignal<Vec<RegisteredSidebarRow>>,
    parent_of: Rc<RefCell<HashMap<String, String>>>,
    lineage_rev: LocalSignal<u64>,
    nodes: Rc<RefCell<HashMap<NodeId, String>>>,
    expand_handlers: Rc<RefCell<HashMap<String, Callback<bool>>>>,
    resolved_active: Memo<Option<String>>,
    tab_stop_id: Memo<Option<String>>,
    panel_id: String,
    root_node: NodeRef,
    body_node: NodeRef,
}

impl SidebarContext {
    /// Creates and provides a [`SidebarContext`] into the current reactive scope.
    #[allow(clippy::too_many_arguments)]
    pub fn provide(
        active: ControlledSignal<Option<String>>,
        mode: ControlledSignal<SidebarMode>,
        mobile_open: ControlledSignal<bool>,
        collapse_behavior: CopyProp<SidebarCollapseBehavior>,
        direction: CopyProp<Option<LayoutDirection>>,
        default_expanded: Vec<String>,
        panel_id: String,
        root_node: NodeRef,
        body_node: NodeRef,
    ) -> Self {
        let is_mobile = LocalSignal::new(false);
        let expanded = LocalSignal::new(default_expanded);
        let parent_of: Rc<RefCell<HashMap<String, String>>> =
            Rc::new(RefCell::new(HashMap::default()));
        let lineage_rev = LocalSignal::new(0u64);

        let resolved_active = {
            let active_m = active.clone();
            let mode_m = mode.clone();
            let parent_m = Rc::clone(&parent_of);
            Memo::new(move || {
                let raw = active_m.get()?;
                if raw.is_empty() {
                    return None;
                }
                let _ = lineage_rev.get();
                let is_rail = !is_mobile.get() && mode_m.get().is_rail();
                let parents = parent_m.borrow();
                // Stack-allocated parent chain walk: 0 heap allocations.
                let mut chain: [&str; MAX_SIDEBAR_DEPTH + 1] = [""; MAX_SIDEBAR_DEPTH + 1];
                let mut len = 0usize;
                let mut cur = raw.as_str();
                while len <= MAX_SIDEBAR_DEPTH {
                    chain[len] = cur;
                    len += 1;
                    match parents.get(cur) {
                        Some(p) if !p.is_empty() && !chain[..len].contains(&p.as_str()) => {
                            cur = p.as_str();
                        }
                        _ => break,
                    }
                }
                // `chain` is ordered [active, parent, grandparent, ..., top_level].
                if len == 1 {
                    return Some(raw);
                }
                if is_rail {
                    // In Rail mode only the top-level ancestor is visible.
                    return Some(chain[len - 1].to_owned());
                }
                expanded.with(|open_ids| {
                    // Walk from top-level ancestor downward; stop at the first collapsed group.
                    let mut visible_id = chain[len - 1];
                    for idx in (1..len).rev() {
                        let ancestor = chain[idx];
                        if open_ids.iter().any(|x| x == ancestor) {
                            visible_id = chain[idx - 1];
                        } else {
                            break;
                        }
                    }
                    Some(visible_id.to_owned())
                })
            })
        };

        let focused_id = LocalSignal::new(Option::<String>::None);
        let roster = LocalSignal::new(Vec::<RegisteredSidebarRow>::new());

        let tab_stop_id = {
            let mode_t = mode.clone();
            let resolved_t = resolved_active;
            Memo::new(move || {
                let is_rail = !is_mobile.get() && mode_t.get().is_rail();
                let focused = focused_id.get();
                let active = resolved_t.get();
                expanded.with(|open_ids| {
                    roster.with(|rows| {
                        let is_row_nav = |row: &RegisteredSidebarRow| -> bool {
                            if row.disabled.get() {
                                return false;
                            }
                            if is_rail && row.entry.parent_id.is_some() {
                                return false;
                            }
                            let mut parent = row.entry.parent_id.as_deref();
                            let mut depth = 0usize;
                            while let Some(pid) = parent {
                                if depth >= MAX_SIDEBAR_DEPTH || !open_ids.iter().any(|x| x == pid)
                                {
                                    return false;
                                }
                                depth += 1;
                                parent = rows
                                    .iter()
                                    .find(|r| r.entry.id == pid)
                                    .and_then(|r| r.entry.parent_id.as_deref());
                            }
                            true
                        };
                        if let Some(ref f) = focused
                            && rows.iter().any(|r| r.entry.id == *f && is_row_nav(r))
                        {
                            return Some(f.clone());
                        }
                        if let Some(ref a) = active
                            && rows.iter().any(|r| r.entry.id == *a && is_row_nav(r))
                        {
                            return Some(a.clone());
                        }
                        rows.iter()
                            .find(|r| is_row_nav(r))
                            .map(|first| first.entry.id.clone())
                            .or(active)
                    })
                })
            })
        };

        let ctx = Self {
            active,
            mode,
            mobile_open,
            is_mobile,
            panel_width_px: LocalSignal::new(248.0),
            collapse_behavior,
            direction,
            expanded,
            focused_id,
            roster,
            parent_of,
            lineage_rev,
            nodes: Rc::new(RefCell::new(HashMap::default())),
            expand_handlers: Rc::new(RefCell::new(HashMap::default())),
            resolved_active,
            tab_stop_id,
            panel_id,
            root_node,
            body_node,
        };
        provide_context(ctx.clone());
        ctx
    }

    /// Reads the nearest enclosing [`SidebarContext`], if mounted inside a [`super::Root`].
    #[inline]
    pub fn try_use() -> Option<Self> {
        try_use_context::<Self>()
    }

    /// Canonical DOM/ARIA `id` of the sidebar [`super::Panel`] (for `aria-controls` on
    /// [`super::Trigger`]).
    #[inline]
    pub fn panel_id(&self) -> &str {
        &self.panel_id
    }

    /// Bound [`NodeRef`] of the root container.
    #[inline]
    pub const fn root_node(&self) -> NodeRef {
        self.root_node
    }

    /// Bound [`NodeRef`] of the navigation body container.
    #[inline]
    pub const fn body_node(&self) -> NodeRef {
        self.body_node
    }

    /// Configured optional [`LayoutDirection`] override signal.
    #[inline]
    pub const fn direction_prop(&self) -> CopyProp<Option<LayoutDirection>> {
        self.direction
    }

    /// Latest expanded sidebar panel width in logical px (synced by styled `Sidebar` so mobile
    /// drawer transforms always clear any custom child `Sidebar::width_px`).
    #[inline]
    pub fn panel_width_px(&self) -> f32 {
        self.panel_width_px.get()
    }

    /// Records the expanded sidebar panel width in logical px.
    #[inline]
    pub fn set_panel_width_px(&self, width_px: f32) {
        if width_px.is_finite()
            && width_px > 0.0
            && (untrack(|| self.panel_width_px.get()) - width_px).abs() > 0.5
        {
            let _ = self.panel_width_px.try_set(width_px);
        }
    }

    /// Current desktop [`SidebarMode`] (reactive).
    #[inline]
    pub fn mode(&self) -> SidebarMode {
        self.mode.get()
    }

    /// Returns `true` when rendered as a compact icon rail on desktop (reactive).
    #[inline]
    pub fn is_rail(&self) -> bool {
        !self.is_mobile.get() && self.mode.get().is_rail()
    }

    /// Returns `true` when the desktop sidebar is completely hidden (reactive).
    #[inline]
    pub fn is_hidden(&self) -> bool {
        !self.is_mobile.get() && self.mode.get().is_hidden()
    }

    /// Returns `true` when below the mobile drawer breakpoint (reactive).
    #[inline]
    pub fn is_mobile(&self) -> bool {
        self.is_mobile.get()
    }

    /// Returns `true` when the mobile edge drawer is open (reactive).
    #[inline]
    pub fn is_mobile_open(&self) -> bool {
        self.mobile_open.get()
    }

    /// Returns `true` when the sidebar is considered open for `aria-expanded` on triggers.
    #[inline]
    pub fn is_open(&self) -> bool {
        if self.is_mobile.get() {
            self.mobile_open.get()
        } else {
            matches!(self.mode.get(), SidebarMode::Expanded)
        }
    }

    /// Updates the desktop [`SidebarMode`].
    pub fn set_mode(&self, next: SidebarMode) {
        if untrack(|| self.mode.get()) != next {
            self.mode.set(next);
        }
    }

    /// Opens or closes the mobile drawer sheet.
    pub fn set_mobile_open(&self, open: bool) {
        if untrack(|| self.mobile_open.get()) != open {
            self.mobile_open.set(open);
        }
    }

    /// Updates mobile breakpoint state without mutating the desktop `mode` signal (so controlled
    /// desktop preferences like `Rail` are never overwritten across viewport resizes).
    pub fn set_mobile(&self, mobile: bool) {
        if untrack(|| self.is_mobile.get()) == mobile {
            return;
        }
        let _ = self.is_mobile.try_set(mobile);
        self.set_mobile_open(false);
    }

    /// Toggles sidebar visibility: mobile drawer on mobile, or `Expanded <-> collapse_behavior`
    /// on desktop.
    pub fn toggle(&self) {
        if untrack(|| self.is_mobile.get()) {
            let cur = untrack(|| self.mobile_open.get());
            self.set_mobile_open(!cur);
        } else {
            let cur = untrack(|| self.mode.get());
            let behavior = untrack(|| self.collapse_behavior.get());
            let next = match cur {
                SidebarMode::Expanded => behavior.collapsed_mode(),
                SidebarMode::Rail | SidebarMode::Hidden => SidebarMode::Expanded,
            };
            self.set_mode(next);
        }
    }

    /// Currently active / selected item id (reactive).
    #[inline]
    pub fn active_id(&self) -> Option<String> {
        self.active.get()
    }

    /// Returns `true` when `id` is the active item (reactive).
    #[inline]
    pub fn is_active(&self, id: &str) -> bool {
        !id.is_empty() && self.active.get().as_deref() == Some(id)
    }

    /// Selects `id` as the active navigation item.
    pub fn select(&self, id: impl Into<String>) {
        let s = id.into();
        let next = (!s.is_empty()).then_some(s);
        if untrack(|| self.active.get()) != next {
            self.active.set(next.clone());
        }
        if let Some(ref k) = next {
            self.on_item_focus(k);
        }
    }

    /// Returns `true` when subgroup `group_id` is currently expanded (reactive).
    #[inline]
    pub fn is_expanded(&self, group_id: &str) -> bool {
        self.expanded.with(|ids| ids.iter().any(|x| x == group_id))
    }

    /// Directly sets uncontrolled expansion state of `group_id`.
    pub fn set_expanded(&self, group_id: &str, open: bool) {
        let changed = self
            .expanded
            .try_write(|ids| {
                if open {
                    if !ids.iter().any(|x| x == group_id) {
                        ids.push(group_id.to_owned());
                        true
                    } else {
                        false
                    }
                } else {
                    let before = ids.len();
                    ids.retain(|x| x != group_id);
                    ids.len() != before
                }
            })
            .unwrap_or(false);
        let _ = changed;
    }

    /// Requests expanding or collapsing `group_id`: routes to a controlled subgroup's
    /// `on_open_change` handler when registered, or updates uncontrolled state directly.
    pub fn request_expand(&self, group_id: &str, open: bool) {
        if let Some(handler) = self.expand_handlers.borrow().get(group_id).copied() {
            let _ = handler.try_call(open);
        } else {
            self.set_expanded(group_id, open);
        }
    }

    /// Requests toggling expansion of `group_id` and returns the requested open state.
    pub fn toggle_expanded(&self, group_id: &str) -> bool {
        let next = !untrack(|| self.is_expanded(group_id));
        self.request_expand(group_id, next);
        next
    }

    /// Registers a controlled subgroup expansion handler (so keyboard `ArrowLeft`/`ArrowRight`
    /// never mutates `expanded` behind a controlled `open` prop).
    pub fn register_expand_handler(&self, group_id: String, handler: Callback<bool>) {
        self.expand_handlers.borrow_mut().insert(group_id, handler);
    }

    /// Unregisters a controlled subgroup expansion handler on unmount.
    pub fn unregister_expand_handler(&self, group_id: &str) {
        self.expand_handlers.borrow_mut().remove(group_id);
    }

    /// Returns `true` when horizontal tree arrows and edges should mirror for RTL reading
    /// direction.
    #[inline]
    pub fn is_rtl(&self) -> bool {
        match self.direction.get() {
            Some(LayoutDirection::Rtl) => true,
            Some(LayoutDirection::Ltr) => false,
            None => try_use_trait::<Locale>().is_some_and(|l| l.is_rtl()),
        }
    }

    /// Memoized visible anchor owning the active gliding indicator right now
    /// (collapsed-ancestor fallback anchoring, zero-clone reactive memo).
    #[inline]
    pub fn resolved_active_anchor(&self) -> Option<String> {
        self.resolved_active.get()
    }

    /// Returns `true` when an ancestor subgroup `group_id` contains the currently active
    /// descendant while collapsed (or while in desktop `Rail` mode).
    pub fn has_collapsed_active_descendant(&self, group_id: &str) -> bool {
        if self.is_active(group_id) {
            return false;
        }
        self.resolved_active
            .with(|r| r.as_deref() == Some(group_id))
    }

    /// Registers a sidebar entry and records its persistent `parent_id` lineage.
    pub fn register_entry(
        &self,
        node: Option<NodeId>,
        entry: SidebarEntry,
        disabled: CopyProp<bool>,
    ) {
        if let Some(n) = node {
            self.nodes.borrow_mut().insert(n, entry.id.clone());
        }
        let lineage_changed = {
            let mut parents = self.parent_of.borrow_mut();
            match entry.parent_id.as_deref() {
                Some(pid) if parents.get(&entry.id).map(String::as_str) != Some(pid) => {
                    parents.insert(entry.id.clone(), pid.to_owned());
                    true
                }
                None if parents.contains_key(&entry.id) => {
                    parents.remove(&entry.id);
                    true
                }
                _ => false,
            }
        };
        if lineage_changed {
            let _ = self.lineage_rev.try_write(|r| *r = r.wrapping_add(1));
        }
        let _ = self.roster.try_write(|rows| {
            if let Some(existing) = rows.iter_mut().find(|r| r.entry.id == entry.id) {
                if node.is_some() {
                    existing.node = node;
                }
                existing.entry = entry;
                existing.disabled = disabled;
            } else {
                rows.push(RegisteredSidebarRow {
                    node,
                    entry,
                    disabled,
                });
            }
        });
    }

    /// Unregisters a sidebar entry's live node on unmount (preserving `parent_of` lineage so
    /// collapsed-ancestor fallback anchoring survives dynamic child unmounts).
    pub fn unregister_entry(&self, node: Option<NodeId>, id: &str) {
        if let Some(n) = node {
            self.nodes.borrow_mut().remove(&n);
        }
        let _ = self.roster.try_write(|rows| {
            rows.retain(|r| r.entry.id != id || (node.is_some() && r.node != node));
        });
    }

    /// Records keyboard focus arrival on `id` to keep roving `tabIndex = 0` synchronized.
    pub fn on_item_focus(&self, id: &str) {
        let _ = self.focused_id.try_write(|cur| {
            if cur.as_deref() != Some(id) {
                *cur = Some(id.to_owned());
            }
        });
    }

    /// Returns `true` when `id` currently owns the roving `tabIndex = 0` stop (O(1) memoized
    /// zero-clone reactive check).
    #[inline]
    pub fn is_tab_stop(&self, id: &str) -> bool {
        self.tab_stop_id.with(|s| s.as_deref() == Some(id))
    }

    /// Handles a keyboard event from `current_node` (`current_id`) in exact pre-order
    /// [`NodeStore`] tree order, updating expansion, selection, or roving focus stop (`tabIndex =
    /// 0`, triggering deterministic focus transfer + ancestor `scroll_into_view` in `LaidOutScene`
    /// and `WebBackend`). Returns `true` if the key was handled.
    pub fn navigate_key(
        &self,
        store: &NodeStore,
        current_node: NodeId,
        current_id: &str,
        key: &str,
    ) -> bool {
        let is_rtl = untrack(|| self.is_rtl());
        let is_rail = untrack(|| self.is_rail());

        // Collect live visible entries in exact pre-order `NodeStore` tree order (automatically
        // skipping `Display::None` collapsed subtrees and honoring dynamic reorderings).
        let live = {
            let nodes = self.nodes.borrow();
            collect_live_choice_items(
                store,
                self.root_node.peek(),
                self.body_node.peek(),
                None,
                &nodes,
                current_node,
            )
        };
        if live.is_empty() {
            return false;
        }

        let entries: Vec<SidebarEntry> = untrack(|| {
            self.roster.with(|rows| {
                live.iter()
                    .map(|(_, id, live_disabled)| {
                        if let Some(r) = rows.iter().find(|r| r.entry.id == *id) {
                            let mut e = r.entry.clone();
                            e.disabled = *live_disabled || r.disabled.get();
                            e
                        } else {
                            SidebarEntry::new(id.clone()).with_disabled(*live_disabled)
                        }
                    })
                    .collect()
            })
        });

        let mut st = SidebarState::new().with_mode(if is_rail {
            SidebarMode::Rail
        } else {
            SidebarMode::Expanded
        });
        untrack(|| {
            if let Some(a) = self.active.get() {
                st.select(a);
            }
            self.expanded.with(|ids| {
                for id in ids {
                    st.set_expanded(id, true);
                }
            });
        });

        match st.handle_key_ref(&entries, current_id, key, is_rtl, true) {
            SidebarKeyActionRef::None => false,
            SidebarKeyActionRef::Focus(target) => {
                self.on_item_focus(target);
                true
            }
            SidebarKeyActionRef::Activate(target) => {
                self.select(target.to_owned());
                true
            }
            SidebarKeyActionRef::ToggleExpand(group_id, open) => {
                self.request_expand(group_id, open);
                true
            }
        }
    }
}

/// Reads the nearest enclosing [`SidebarContext`], if mounted inside a [`super::Root`].
#[inline]
pub fn use_sidebar() -> Option<SidebarContext> {
    SidebarContext::try_use()
}

/// Returns the nesting depth of the current [`SidebarParentContext`] (`0` at top level).
#[inline]
pub fn use_sidebar_depth() -> u16 {
    try_use_context::<SidebarParentContext>().map_or(0, |p| p.depth)
}

/// Returns the reactive visibility signal inherited from enclosing [`super::Subgroup`]s (`true`
/// at top level), allowing composite subgroup headers to unregister glide targets when collapsed.
#[inline]
pub fn current_sidebar_visible() -> CopyProp<bool> {
    try_use_context::<SidebarParentContext>()
        .map_or_else(|| CopyProp::from_static(true), |p| p.visible)
}
