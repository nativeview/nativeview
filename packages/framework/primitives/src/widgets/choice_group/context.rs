//! Reactive [`ChoiceGroupContext`], [`ChoiceItemContext`], and hooks (`use_choice_group`,
//! `use_choice_item_selected`, `use_choice_item_value`) shared by `choice_group`, `radio_group`,
//! and `tabs`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_interop::traits::{Locale, try_use_trait};
use nativeview_reactive::{CopyProp, LocalSignal, provide_context, try_use_context, untrack};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::LayoutDirection;
use nativeview_view::{ControlledSignal, NodeRef};

use crate::focus::Orientation;

use super::nav::{
    ChoiceActivation, ChoiceRole, ChoiceSelectionMode, activate_single_value, choice_nav_index,
    choice_nav_index_any_axis, choice_tab_stop, collect_live_choice_items, toggle_choice_value,
};

#[derive(Clone)]
enum ChoiceSelection {
    Single {
        signal: ControlledSignal<String>,
        required: bool,
    },
    Multiple {
        signal: ControlledSignal<Vec<String>>,
    },
}

impl ChoiceSelection {
    fn mode(&self) -> ChoiceSelectionMode {
        match self {
            Self::Single { required, .. } => ChoiceSelectionMode::Single {
                required: *required,
            },
            Self::Multiple { .. } => ChoiceSelectionMode::Multiple,
        }
    }

    fn is_selected(&self, value: &str) -> bool {
        match self {
            Self::Single { signal, .. } => !value.is_empty() && signal.get() == value,
            Self::Multiple { signal } => signal.get().iter().any(|v| v == value),
        }
    }

    fn is_selected_untracked(&self, value: &str) -> bool {
        untrack(|| self.is_selected(value))
    }

    fn activate(&self, value: &str) {
        match self {
            Self::Single { signal, required } => {
                let cur = untrack(|| signal.get());
                if let Some(next) = activate_single_value(&cur, value, *required) {
                    signal.set(next);
                }
            }
            Self::Multiple { signal } => {
                let next = untrack(|| toggle_choice_value(&signal.get(), value));
                signal.set(next);
            }
        }
    }

    fn select_on_navigate(&self, value: &str) {
        match self {
            Self::Single { signal, .. } => {
                if untrack(|| signal.get()) != value {
                    signal.set(value.to_owned());
                }
            }
            // In multi-select mode, arrow navigation moves focus without paint-selecting every
            // visited option; `Enter`/`Space` toggles membership.
            Self::Multiple { .. } => {}
        }
    }
}

#[derive(Clone)]
struct RegisteredChoiceItem {
    node: NodeId,
    value: String,
    disabled: CopyProp<bool>,
}

/// Configuration for creating a [`ChoiceGroupContext`].
pub struct ChoiceGroupConfig {
    /// WAI-ARIA role projection (`RadioGroup`, `TabList`, or `ToggleGroup`).
    pub role: ChoiceRole,
    /// Layout & arrow axis orientation.
    pub orientation: CopyProp<Orientation>,
    /// Optional explicit reading direction (`None` inherits ambient [`Locale`]).
    pub direction: CopyProp<Option<LayoutDirection>>,
    /// Automatic (select on arrow) vs manual (focus on arrow, activate on Enter/Space).
    pub activation: ChoiceActivation,
    /// Whether arrow navigation wraps from last to first item and vice versa.
    pub loop_navigation: bool,
    /// Group-level disabled flag.
    pub disabled: CopyProp<bool>,
    /// Bound `NodeRef` of the root container.
    pub root_node: NodeRef,
}

/// Shared reactive context provided by `choice_group::{Root, MultiRoot}`, `radio_group::Root`, and
/// `tabs::Root` to descendant choice items and indicators.
#[derive(Clone)]
pub struct ChoiceGroupContext {
    selection: ChoiceSelection,
    role: ChoiceRole,
    orientation: CopyProp<Orientation>,
    direction: CopyProp<Option<LayoutDirection>>,
    activation: ChoiceActivation,
    loop_navigation: bool,
    disabled: CopyProp<bool>,
    root_node: NodeRef,
    list_node: NodeRef,
    nodes: Rc<RefCell<HashMap<NodeId, String>>>,
    roster: LocalSignal<Vec<RegisteredChoiceItem>>,
    focused_value: LocalSignal<Option<String>>,
}

impl ChoiceGroupContext {
    /// Creates and provides a single-select [`ChoiceGroupContext`] into the current reactive scope.
    pub fn provide_single(
        signal: ControlledSignal<String>,
        required: bool,
        cfg: ChoiceGroupConfig,
    ) -> Self {
        Self::provide_inner(ChoiceSelection::Single { signal, required }, cfg)
    }

    /// Creates and provides a multi-select [`ChoiceGroupContext`] into the current reactive scope.
    pub fn provide_multiple(signal: ControlledSignal<Vec<String>>, cfg: ChoiceGroupConfig) -> Self {
        Self::provide_inner(ChoiceSelection::Multiple { signal }, cfg)
    }

    fn provide_inner(selection: ChoiceSelection, cfg: ChoiceGroupConfig) -> Self {
        let ctx = Self {
            selection,
            role: cfg.role,
            orientation: cfg.orientation,
            direction: cfg.direction,
            activation: cfg.activation,
            loop_navigation: cfg.loop_navigation,
            disabled: cfg.disabled,
            root_node: cfg.root_node,
            list_node: NodeRef::new(),
            nodes: Rc::new(RefCell::new(HashMap::default())),
            roster: LocalSignal::new(Vec::new()),
            focused_value: LocalSignal::new(None),
        };
        provide_context(ctx.clone());
        ctx
    }

    /// Reads the enclosing [`ChoiceGroupContext`] from the current reactive scope, if mounted.
    #[inline]
    pub fn try_use() -> Option<Self> {
        try_use_context::<Self>()
    }

    /// Returns the group's [`ChoiceRole`].
    #[inline]
    pub const fn role(&self) -> ChoiceRole {
        self.role
    }

    /// Returns the group's [`ChoiceSelectionMode`].
    #[inline]
    pub fn selection_mode(&self) -> ChoiceSelectionMode {
        self.selection.mode()
    }

    /// Returns the group's [`ChoiceActivation`] policy.
    #[inline]
    pub const fn activation(&self) -> ChoiceActivation {
        self.activation
    }

    /// Returns the current [`Orientation`] (reactive).
    #[inline]
    pub fn orientation(&self) -> Orientation {
        self.orientation.get()
    }

    /// Returns `true` when the entire choice group is disabled (reactive).
    #[inline]
    pub fn is_disabled(&self) -> bool {
        self.disabled.get()
    }

    /// Returns `true` when horizontal arrows should be mirrored for RTL reading direction.
    #[inline]
    pub fn is_rtl(&self) -> bool {
        match self.direction.get() {
            Some(LayoutDirection::Rtl) => true,
            Some(LayoutDirection::Ltr) => false,
            None => try_use_trait::<Locale>().is_some_and(|l| l.is_rtl()),
        }
    }

    /// Returns the list container [`NodeRef`] (bound by `choice_group::List` or `tabs::List`).
    #[inline]
    pub const fn list_node(&self) -> NodeRef {
        self.list_node
    }

    /// Returns `true` when `value` is currently selected (reactive).
    #[inline]
    pub fn is_selected(&self, value: &str) -> bool {
        self.selection.is_selected(value)
    }

    /// Returns the currently focused roving item value, if any (reactive).
    #[inline]
    pub fn focused_value(&self) -> Option<String> {
        self.focused_value.get()
    }

    /// Registers a mounted choice item node, its value, and its effective disabled prop.
    pub fn register_node(&self, node: NodeId, value: String, disabled: CopyProp<bool>) {
        self.nodes.borrow_mut().insert(node, value.clone());
        let _ = self.roster.try_write(|items| {
            if let Some(existing) = items.iter_mut().find(|entry| entry.node == node) {
                existing.value = value;
                existing.disabled = disabled;
            } else {
                items.push(RegisteredChoiceItem {
                    node,
                    value,
                    disabled,
                });
            }
        });
    }

    /// Unregisters a choice item node when it unmounts.
    pub fn unregister_node(&self, node: NodeId) {
        self.nodes.borrow_mut().remove(&node);
        let _ = self.roster.try_write(|items| {
            items.retain(|entry| entry.node != node);
        });
    }

    /// Returns `true` if `value` currently owns the single roving `tabIndex = 0` stop (reactive).
    pub fn is_tab_stop(&self, value: &str) -> bool {
        if self.disabled.get() {
            return false;
        }
        self.roster.with(|items| {
            if items.is_empty() {
                return self.is_selected(value);
            }
            let len = items.len();
            let is_dis = |i: usize| items[i].disabled.get();
            let stop_idx = if matches!(self.selection, ChoiceSelection::Single { .. })
                && self.activation == ChoiceActivation::Automatic
            {
                (0..len)
                    .find(|&i| !is_dis(i) && self.is_selected(&items[i].value))
                    .or_else(|| {
                        let focused = self.focused_value.get();
                        choice_tab_stop(
                            len,
                            |i| focused.as_deref() == Some(items[i].value.as_str()),
                            is_dis,
                        )
                    })
            } else {
                let focused = self.focused_value.get();
                (0..len)
                    .find(|&i| !is_dis(i) && focused.as_deref() == Some(items[i].value.as_str()))
                    .or_else(|| choice_tab_stop(len, |i| self.is_selected(&items[i].value), is_dis))
            };
            stop_idx.is_some_and(|i| items[i].value == value)
        })
    }

    /// Records focus arrival on an item so roving `tabIndex` stays synchronized with real focus.
    pub fn on_item_focus(&self, value: &str) {
        let _ = self.focused_value.try_write(|cur| {
            if cur.as_deref() != Some(value) {
                *cur = Some(value.to_owned());
            }
        });
    }

    /// Activates or toggles `value` (on pointer press or `Enter`/`Space`) when the group is enabled.
    pub fn activate(&self, value: &str) {
        if untrack(|| self.disabled.get()) {
            return;
        }
        self.on_item_focus(value);
        self.selection.activate(value);
    }

    /// Handles directional / `Home` / `End` navigation from `current_node`, returning the target
    /// `(NodeId, value)` when a navigation key moved to a live enabled item.
    ///
    /// Moving `focused_value` (and selection under [`ChoiceActivation::Automatic`]) shifts the
    /// roving `tabIndex = 0` stop onto the target item, triggering deterministic focus transfer
    /// and ancestor `scroll_into_view` in `LaidOutScene` and `WebBackend`.
    pub fn navigate_key(
        &self,
        store: &NodeStore,
        current_node: NodeId,
        key: &str,
    ) -> Option<(NodeId, String)> {
        if untrack(|| self.disabled.get()) {
            return None;
        }
        let live = {
            let nodes = self.nodes.borrow();
            collect_live_choice_items(
                store,
                self.root_node.peek(),
                self.list_node.peek(),
                Some(self.role.container_role()),
                &nodes,
                current_node,
            )
        };
        if live.is_empty() {
            return None;
        }
        let current_idx = live
            .iter()
            .position(|(n, _, _)| *n == current_node)
            .or_else(|| {
                let fv = untrack(|| self.focused_value.get());
                fv.as_deref()
                    .and_then(|v| live.iter().position(|(_, val, _)| val == v))
            })
            .or_else(|| {
                live.iter()
                    .position(|(_, val, _)| self.selection.is_selected_untracked(val))
            });

        let orientation = untrack(|| self.orientation.get());
        let is_rtl = untrack(|| self.is_rtl());
        let is_dis = |i: usize| live[i].2;
        let next_idx = if self.role.accepts_both_axes() {
            choice_nav_index_any_axis(
                live.len(),
                current_idx,
                key,
                is_rtl,
                self.loop_navigation,
                is_dis,
            )
        } else {
            choice_nav_index(
                live.len(),
                current_idx,
                key,
                orientation,
                is_rtl,
                self.loop_navigation,
                is_dis,
            )
        }?;

        let (target_node, target_val, _) = &live[next_idx];
        self.on_item_focus(target_val);
        if self.activation == ChoiceActivation::Automatic {
            self.selection.select_on_navigate(target_val);
        }
        Some((*target_node, target_val.clone()))
    }
}

/// Context provided by `choice_group::Item` to descendant indicators and custom visual wrappers.
#[derive(Clone)]
pub struct ChoiceItemContext {
    value: String,
}

impl ChoiceItemContext {
    /// Provides a [`ChoiceItemContext`] for `value` into the current reactive scope.
    pub fn provide(value: String) {
        provide_context(Self { value });
    }

    /// Reads the enclosing [`ChoiceItemContext`], if mounted inside a choice item.
    #[inline]
    pub fn try_use() -> Option<Self> {
        try_use_context::<Self>()
    }

    /// Returns the item's string value.
    #[inline]
    pub fn value(&self) -> &str {
        &self.value
    }
}

/// Returns the enclosing [`ChoiceGroupContext`], if mounted inside a `choice_group`.
#[inline]
pub fn use_choice_group() -> Option<ChoiceGroupContext> {
    ChoiceGroupContext::try_use()
}

/// Returns `true` when `value` is currently selected in the enclosing `choice_group` (reactive).
#[inline]
pub fn use_choice_item_selected(value: &str) -> bool {
    ChoiceGroupContext::try_use().is_some_and(|ctx| ctx.is_selected(value))
}

/// Returns the enclosing `choice_group::Item`'s value, if mounted inside one.
#[inline]
pub fn use_choice_item_value() -> Option<String> {
    ChoiceItemContext::try_use().map(|c| c.value)
}
