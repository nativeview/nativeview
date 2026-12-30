//! Canonical reactive [`TabsContext`] and [`TabListVariant`] published in `nativeview_ui::parts`.
//!
//! Defining [`TabsContext`] here ensures that a copied `TabTrigger` or `TabPanel` resolves an
//! enclosing library `TabsRoot` (and a copied `TabsRoot` provides context to library triggers and
//! panels) using the exact same [`core::any::TypeId`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_interop::traits::{Locale, try_use_trait};
use nativeview_primitives::{choice_nav_index, choice_tab_stop, collect_live_choice_items};
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, provide_context, try_use_context, untrack,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{ControlledSignal, NodeRef};

use crate::focus::{FocusableEntry, Orientation};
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
    /// Floating rounded-full Liquid Glass pill bar (`p-1.5 rounded-full`, `nv.glass`, polarity-
    /// adaptive hairline border & subtle inset highlight) whose selected [`crate::TabTrigger`]
    /// renders a concentric inner active pill.
    FloatingPill,
}

nativeview_abi::impl_variant_cases!(TabListVariant => Surface, Glass, Plain, FloatingPill);

/// Reactive context provided by [`crate::TabsRoot`] to [`crate::TabList`], [`crate::TabTrigger`],
/// and [`crate::TabPanel`].
#[derive(Clone)]
pub struct TabsContext {
    active: ControlledSignal<String>,
    tabs: Rc<RefCell<HashMap<NodeId, String>>>,
    roster: LocalSignal<Vec<(NodeId, String, CopyProp<bool>)>>,
    root_node: NodeRef,
    orientation: Orientation,
    id_prefix: String,
    slots: TabsSlots,
    glass_list: LocalSignal<bool>,
    floating_pill_list: LocalSignal<bool>,
    scrollable: LocalSignal<bool>,
    gliding: LocalSignal<bool>,
    gliding_fill: LocalSignal<bool>,
    hover_glide: LocalSignal<bool>,
    has_panels: Rc<Cell<bool>>,
    on_reselect: Rc<Cell<Option<Callback<String>>>>,
    reselect_seq: LocalSignal<u32>,
    reselect_value: LocalSignal<Option<String>>,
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
            roster: LocalSignal::new(Vec::new()),
            root_node,
            orientation,
            id_prefix,
            slots,
            glass_list: LocalSignal::new(false),
            floating_pill_list: LocalSignal::new(false),
            scrollable: LocalSignal::new(false),
            gliding: LocalSignal::new(false),
            gliding_fill: LocalSignal::new(false),
            hover_glide: LocalSignal::new(false),
            has_panels: Rc::new(Cell::new(true)),
            on_reselect: Rc::new(Cell::new(None)),
            reselect_seq: LocalSignal::new(0),
            reselect_value: LocalSignal::new(None),
        };
        provide_context(ctx.clone());
        ctx
    }

    /// Configures an optional callback invoked when the user explicitly re-activates (click,
    /// `Enter`, or `Space`) the already-active tab.
    #[inline]
    pub fn set_on_reselect(&self, cb: Option<Callback<String>>) {
        self.on_reselect.set(cb);
    }

    /// Records whether the enclosing [`crate::TabList`] scrolls its overflowing tabs.
    #[inline]
    pub fn set_scrollable(&self, enabled: bool) {
        self.scrollable.set_if_changed(enabled);
    }

    /// Returns `true` when the enclosing [`crate::TabList`] scrolls its overflowing tabs.
    #[inline]
    pub fn is_scrollable(&self) -> bool {
        self.scrollable.get()
    }

    /// Records whether the enclosing [`crate::TabList`] renders a gliding active indicator.
    #[inline]
    pub fn set_gliding(&self, enabled: bool) {
        self.gliding.set_if_changed(enabled);
    }

    /// Returns `true` when the enclosing [`crate::TabList`] renders a gliding active indicator.
    #[inline]
    pub fn is_gliding(&self) -> bool {
        self.gliding.get()
    }

    /// Records whether the enclosing [`crate::TabList`] renders a full-box (`GlideFit::Fill`)
    /// gliding pill indicator (as opposed to an accent underline/edge bar).
    #[inline]
    pub fn set_gliding_fill(&self, enabled: bool) {
        self.gliding_fill.set_if_changed(enabled);
    }

    /// Returns `true` when the enclosing [`crate::TabList`] renders a full-box (`GlideFit::Fill`)
    /// gliding pill indicator.
    #[inline]
    pub fn is_gliding_fill(&self) -> bool {
        self.gliding_fill.get()
    }

    /// Records whether the enclosing [`crate::TabList`] renders a gliding hover highlight.
    #[inline]
    pub fn set_hover_glide(&self, enabled: bool) {
        self.hover_glide.set_if_changed(enabled);
    }

    /// Returns `true` when the enclosing [`crate::TabList`] renders a gliding hover highlight.
    #[inline]
    pub fn is_hover_glide(&self) -> bool {
        self.hover_glide.get()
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

    /// Returns the reactive signal tracking whether [`crate::TabList`] uses
    /// [`TabListVariant::FloatingPill`] chrome.
    #[inline]
    pub const fn floating_pill_list(&self) -> LocalSignal<bool> {
        self.floating_pill_list
    }

    /// Monotonic sequence counter incremented whenever the already-active tab is re-activated.
    #[inline]
    pub const fn reselect_seq(&self) -> LocalSignal<u32> {
        self.reselect_seq
    }

    /// Value of the tab most recently re-activated while already active (`None` after tab switch).
    #[inline]
    pub const fn reselect_value(&self) -> LocalSignal<Option<String>> {
        self.reselect_value
    }

    /// Registers a live mounted [`crate::TabTrigger`] node with its tab `value`.
    pub fn register_node(&self, node: NodeId, value: String) {
        self.register_node_with_disabled(node, value, CopyProp::from_static(false));
    }

    /// Registers a live mounted [`crate::TabTrigger`] node with its tab `value` and reactive
    /// disabled state so roving `tabIndex` falls back cleanly when the active tab is disabled.
    pub fn register_node_with_disabled(
        &self,
        node: NodeId,
        value: String,
        disabled: CopyProp<bool>,
    ) {
        self.tabs.borrow_mut().insert(node, value.clone());
        let _ = self.roster.try_write(|items| {
            if let Some(existing) = items.iter_mut().find(|(n, _, _)| *n == node) {
                existing.1 = value;
                existing.2 = disabled;
            } else {
                items.push((node, value, disabled));
            }
        });
    }

    /// Unregisters a [`crate::TabTrigger`] node on unmount.
    pub fn unregister_node(&self, node: NodeId) {
        self.tabs.borrow_mut().remove(&node);
        let _ = self
            .roster
            .try_write(|items| items.retain(|(n, _, _)| *n != node));
    }

    /// Returns `true` when `value` currently owns the roving `tabIndex = 0` stop, falling back
    /// to the first enabled tab if the active value is disabled or unmatched.
    pub fn is_tab_stop(&self, value: &str) -> bool {
        let active = self.active.get();
        self.roster.with(|items| {
            if items.is_empty() {
                return active == value;
            }
            choice_tab_stop(items.len(), |i| items[i].1 == active, |i| items[i].2.get())
                .is_some_and(|i| items[i].1 == value)
        })
    }

    /// Selects `next` if it differs from the currently active tab, or bumps `reselect_seq` /
    /// `reselect_value` and invokes `on_reselect` when the already-active tab is explicitly
    /// re-activated (click, `Enter`, or `Space`).
    pub fn select(&self, next: String) {
        if untrack(|| self.active.get()) != next {
            self.reselect_value.set(None);
            self.active.set(next);
        } else {
            self.reselect_value.set(Some(next.clone()));
            let seq = self.reselect_seq.peek().wrapping_add(1).max(1);
            self.reselect_seq.set(seq);
            if let Some(cb) = self.on_reselect.get() {
                let _ = cb.try_call(next);
            }
        }
    }

    /// Collects live, visible [`crate::TabTrigger`] entries owned by this `TabsContext` in exact
    /// pre-order [`NodeStore`] tree order under the enclosing `tablist` (or `TabsRoot` fallback).
    pub fn collect_live_tabs(&self, store: &NodeStore, from: NodeId) -> Vec<FocusableEntry> {
        let tabs = self.tabs.borrow();
        collect_live_choice_items(
            store,
            self.root_node.peek(),
            None,
            Some(AriaRole::TabList),
            &tabs,
            from,
        )
        .into_iter()
        .map(|(_, id, disabled)| FocusableEntry::disabled(id, disabled))
        .collect()
    }

    /// Moves active tab selection according to WAI-ARIA arrow/`Home`/`End` navigation (RTL-aware),
    /// projected from [`nativeview_primitives::choice_group::choice_nav_index`]. Respects local
    /// explicit `Layout::direction` on the tablist/ancestors before falling back to ambient `Locale`.
    pub fn navigate_key(&self, store: &NodeStore, current_node: NodeId, key: &str) -> bool {
        let items = self.collect_live_tabs(store, current_node);
        let cur = untrack(|| self.active.get());
        let cur_idx = items.iter().position(|e| !e.disabled && e.id == cur);
        let is_rtl = local_layout_direction(store, current_node).unwrap_or_else(|| {
            untrack(|| try_use_trait::<Locale>().is_some_and(|l| l.is_rtl()))
        });
        if let Some(next_idx) = choice_nav_index(
            items.len(),
            cur_idx,
            key,
            self.orientation,
            is_rtl,
            true,
            |i| items[i].disabled,
        ) && let Some(entry) = items.get(next_idx)
        {
            if entry.id != cur {
                self.reselect_value.set(None);
                self.active.set(entry.id.clone());
            }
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

/// Returns `Some(true)` for explicit `Direction::Rtl`, `Some(false)` for explicit `Direction::Ltr`,
/// or `None` when every ancestor inherits direction from the ambient locale.
fn local_layout_direction(store: &NodeStore, start: NodeId) -> Option<bool> {
    use nativeview_tables::tables::{Direction, Layout};
    let mut cur = Some(start);
    let mut depth = 0u16;
    while let Some(id) = cur {
        if depth > 256 || !store.is_live(id) {
            break;
        }
        if let Some(l) = store.try_row::<Layout>(id) {
            match l.direction() {
                Direction::Rtl => return Some(true),
                Direction::Ltr => return Some(false),
                Direction::Inherit => {}
            }
        }
        cur = store.parent(id);
        depth += 1;
    }
    None
}

/// Polarity-adaptive hairline border, top inset specular highlight, and outer elevation drop
/// shadow for [`TabListVariant::FloatingPill`].
#[must_use]
pub fn floating_pill_list_style(theme: &crate::theme::Theme) -> nativeview_style::TypedStyle {
    if theme.is_high_contrast() {
        return nativeview_style::TypedStyle::new()
            .bg(theme.surface.base)
            .border(2.0, theme.border.strong)
            .box_shadows([]);
    }
    let (hairline, highlight) = if theme.is_dark() {
        (
            theme.text.primary.with_alpha(38),
            nativeview_store::Rgba::new(255, 255, 255, 32),
        )
    } else {
        (
            theme.text.primary.with_alpha(28),
            nativeview_store::Rgba::new(255, 255, 255, 200),
        )
    };
    let inset = nativeview_tables::tables::BoxShadow::new(0.0, 1.0, 0.0, highlight).inset();
    let st = nativeview_style::TypedStyle::new().border(1.0, hairline);
    if let Some(drop_shadow) = theme.elevation.overlay {
        st.box_shadows([inset, drop_shadow])
    } else {
        st.box_shadows([inset])
    }
}

/// Concentric inner pill surface and hairline border for a [`crate::TabTrigger`] inside a
/// [`TabListVariant::FloatingPill`] bar.
#[must_use]
pub fn floating_pill_trigger_style(
    theme: &crate::theme::Theme,
    selected: bool,
) -> nativeview_style::TypedStyle {
    let inner_floor = crate::theme::Radius::inner(theme.radius.xl, 6.0);
    if !selected {
        return nativeview_style::TypedStyle::new()
            .bg(nativeview_abi::ColorRgba::TRANSPARENT)
            .border(1.0, nativeview_abi::ColorRgba::TRANSPARENT)
            .rounded_concentric_min(inner_floor);
    }
    if theme.is_high_contrast() {
        return nativeview_style::TypedStyle::new()
            .bg(theme.surface.base)
            .border(1.0, theme.border.strong)
            .rounded_concentric_min(inner_floor);
    }
    let pill_bg = if theme.is_dark() {
        theme.text.primary.with_alpha(28)
    } else {
        theme.surface.base.with_alpha(216)
    };
    nativeview_style::TypedStyle::new()
        .bg(pill_bg)
        .border(1.0, theme.border.strong)
        .rounded_concentric_min(inner_floor)
}

/// Resolves [`TabsSlots`] against the active ambient [`crate::recipes::RecipeTheme`] (or the
/// default [`crate::recipes::TabsRecipe`] when no theme provider is mounted).
#[must_use]
pub fn resolve_tabs_slots(
    recipe_theme: Option<LocalSignal<crate::recipes::RecipeTheme>>,
    props: &crate::recipes::TabsRecipeProps,
) -> TabsSlots {
    use nativeview_style::SlotRecipe as _;
    match recipe_theme {
        Some(sig) => sig.with(|rt| rt.resolve_tabs(props)),
        None => crate::recipes::TabsRecipe.resolve_slots(props),
    }
}
