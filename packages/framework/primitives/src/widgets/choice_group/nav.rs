//! Pure, zero-allocation choice navigation, tab-stop resolution, selection transitions, and live
//! tree-order item collection shared across `choice_group`, `radio_group`, `tabs`,
//! `ui::RadioGroup`, `ui::SegmentedControl`, and `ui::Tabs`.

use nativeview_abi::hash::HashMap;
use nativeview_engine::is_subtree_disabled;
use nativeview_engine::semantics::{StaticSemanticOracle, resolve_effective_visibility_hidden};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AriaRole, Display, Interaction, Layout, Visibility, Visual,
};

use crate::focus::Orientation;
use crate::pressable::PressActivationKeys;

/// WAI-ARIA role and state attribute projection for a choice group.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChoiceRole {
    /// WAI-ARIA `radiogroup` / `radio` with `aria-checked`.
    #[default]
    RadioGroup = 0,
    /// WAI-ARIA `tablist` / `tab` with `aria-selected`.
    TabList = 1,
    /// WAI-ARIA `group` / `button` with `aria-pressed` (toggle groups and filter pill strips).
    ToggleGroup = 2,
}

impl ChoiceRole {
    /// Container ARIA role applied to the group list / root node.
    #[inline]
    pub const fn container_role(self) -> AriaRole {
        const ROLES: [AriaRole; 3] = [AriaRole::RadioGroup, AriaRole::TabList, AriaRole::Group];
        ROLES[self as usize]
    }

    /// Item ARIA role applied to each interactive choice item.
    #[inline]
    pub const fn item_role(self) -> AriaRole {
        const ROLES: [AriaRole; 3] = [AriaRole::Radio, AriaRole::Tab, AriaRole::Button];
        ROLES[self as usize]
    }

    /// Keyboard activation keys per WAI-ARIA APG (`Space` for radios; `Enter`/`Space` for tabs
    /// and toggle buttons).
    #[inline]
    pub const fn activation_keys(self) -> PressActivationKeys {
        match self {
            Self::RadioGroup => PressActivationKeys::SpaceOnly,
            Self::TabList | Self::ToggleGroup => PressActivationKeys::EnterAndSpace,
        }
    }

    /// Returns `true` when arrow navigation accepts both horizontal and vertical arrows regardless
    /// of layout orientation (WAI-ARIA Radio Group pattern).
    #[inline]
    pub const fn accepts_both_axes(self) -> bool {
        matches!(self, Self::RadioGroup)
    }
}

/// Whether keyboard arrow/`Home`/`End` navigation selects immediately or only moves focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChoiceActivation {
    /// Arrow/`Home`/`End` moves focus and immediately selects the destination item.
    #[default]
    Automatic,
    /// Arrow/`Home`/`End` moves roving focus only; `Enter`/`Space` activates or toggles.
    Manual,
}

/// Cardinality and deselection policy for a choice group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceSelectionMode {
    /// At most one active value. When `required == true`, activating the already-selected item
    /// keeps it selected; when `required == false`, activating it deselects to `""`.
    Single {
        /// Prevents deselecting the active item when `true`.
        required: bool,
    },
    /// Ordered unique set of selected values (`Vec<String>`); activating an item toggles it.
    Multiple,
}

impl Default for ChoiceSelectionMode {
    #[inline]
    fn default() -> Self {
        Self::Single { required: true }
    }
}

/// First enabled index in `0..len` (zero allocations).
#[inline]
pub fn first_enabled_index(len: usize, is_disabled: impl Fn(usize) -> bool) -> Option<usize> {
    (0..len).find(|&i| !is_disabled(i))
}

/// Last enabled index in `0..len` (zero allocations).
#[inline]
pub fn last_enabled_index(len: usize, is_disabled: impl Fn(usize) -> bool) -> Option<usize> {
    (0..len).rev().find(|&i| !is_disabled(i))
}

/// Steps from `current` forward or backward skipping disabled indices, optionally wrapping around
/// boundaries (zero allocations).
pub fn step_enabled_index(
    len: usize,
    current: Option<usize>,
    forward: bool,
    wrap: bool,
    is_disabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(cur) = current.filter(|&i| i < len) else {
        return if forward {
            first_enabled_index(len, is_disabled)
        } else {
            last_enabled_index(len, is_disabled)
        };
    };
    if wrap {
        for step in 1..=len {
            let idx = if forward {
                (cur + step) % len
            } else {
                (cur + len - (step % len)) % len
            };
            if !is_disabled(idx) {
                return Some(idx);
            }
        }
        None
    } else if forward {
        ((cur + 1)..len).find(|&i| !is_disabled(i))
    } else {
        (0..cur).rev().find(|&i| !is_disabled(i))
    }
}

/// Pure axis-scoped keyboard navigation helper (zero allocations).
///
/// Handles `ArrowLeft`/`ArrowRight` (mirrored under `is_rtl`) for [`Orientation::Horizontal`],
/// `ArrowUp`/`ArrowDown` for [`Orientation::Vertical`], plus `Home`/`End`, skipping disabled
/// items and optionally wrapping at boundaries. Returns `None` for non-navigation keys,
/// perpendicular arrows, empty/all-disabled collections, or when clamped at a boundary with
/// `wrap == false`.
pub fn choice_nav_index(
    len: usize,
    current: Option<usize>,
    key: &str,
    orientation: Orientation,
    is_rtl: bool,
    wrap: bool,
    is_disabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    let forward = match (orientation, key) {
        (Orientation::Horizontal, "ArrowRight") => !is_rtl,
        (Orientation::Horizontal, "ArrowLeft") => is_rtl,
        (Orientation::Vertical, "ArrowDown") => true,
        (Orientation::Vertical, "ArrowUp") => false,
        (_, "Home") => return first_enabled_index(len, is_disabled),
        (_, "End") => return last_enabled_index(len, is_disabled),
        _ => return None,
    };
    step_enabled_index(len, current, forward, wrap, is_disabled)
}

/// Like [`choice_nav_index`], accepting both horizontal (`ArrowLeft`/`ArrowRight`, mirrored under
/// `is_rtl`) and vertical (`ArrowUp`/`ArrowDown`) arrows regardless of layout orientation, as
/// required by the WAI-ARIA Radio Group pattern (zero allocations).
pub fn choice_nav_index_any_axis(
    len: usize,
    current: Option<usize>,
    key: &str,
    is_rtl: bool,
    wrap: bool,
    is_disabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    let forward = match key {
        "ArrowDown" => true,
        "ArrowUp" => false,
        "ArrowRight" => !is_rtl,
        "ArrowLeft" => is_rtl,
        "Home" => return first_enabled_index(len, is_disabled),
        "End" => return last_enabled_index(len, is_disabled),
        _ => return None,
    };
    step_enabled_index(len, current, forward, wrap, is_disabled)
}

/// Pure roving tab-stop resolver (zero allocations).
///
/// Returns the first enabled index where `is_selected(i)` holds, else the first enabled index in
/// `0..len`, else `None` when empty or every item is disabled.
#[inline]
pub fn choice_tab_stop(
    len: usize,
    is_selected: impl Fn(usize) -> bool,
    is_disabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    (0..len)
        .find(|&i| !is_disabled(i) && is_selected(i))
        .or_else(|| first_enabled_index(len, is_disabled))
}

/// Computes the next single-select value when activating `value` from `current`.
///
/// Returns `Some(next)` when the selection should change (`""` when deselecting with
/// `required == false`), or `None` when no state change occurs.
pub fn activate_single_value(current: &str, value: &str, required: bool) -> Option<String> {
    if current == value {
        if required { None } else { Some(String::new()) }
    } else {
        Some(value.to_owned())
    }
}

/// Toggles `value` inside an ordered unique multi-selection list `current`, returning the next
/// selection vector (preserving existing item order).
pub fn toggle_choice_value(current: &[String], value: &str) -> Vec<String> {
    if let Some(pos) = current.iter().position(|v| v == value) {
        let mut next = Vec::with_capacity(current.len().saturating_sub(1));
        next.extend_from_slice(&current[..pos]);
        next.extend_from_slice(&current[pos + 1..]);
        next
    } else {
        let mut next = Vec::with_capacity(current.len() + 1);
        next.extend_from_slice(current);
        next.push(value.to_owned());
        next
    }
}

/// Collects live, visible registered choice item nodes in exact pre-order [`NodeStore`] tree order
/// under the enclosing group container, skipping `Display::None` and effective
/// `Visibility::Hidden` subtrees (while honoring explicit `Visibility::Visible` overrides).
pub fn collect_live_choice_items(
    store: &NodeStore,
    root_node: Option<NodeId>,
    list_node: Option<NodeId>,
    container_role: Option<AriaRole>,
    registered: &HashMap<NodeId, String>,
    from: NodeId,
) -> Vec<(NodeId, String, bool)> {
    let list_bound = list_node.filter(|&id| store.is_live(id));
    let root_bound = root_node.filter(|&id| store.is_live(id));
    let mut scope_root = list_bound;
    if scope_root.is_none() && root_bound != Some(from) {
        let mut cur = store.parent(from);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(p) = cur else {
                break;
            };
            let matches_role = container_role.is_some_and(|want| {
                store.try_row::<Accessibility>(p).and_then(|a| a.role()) == Some(want)
            });
            let is_roving = store
                .try_row::<Interaction>(p)
                .is_some_and(|i| i.roving_focus_group());
            if matches_role || is_roving {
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

    let mut items = Vec::with_capacity(registered.len());
    let mut stack = Vec::with_capacity(16);
    if store.is_live(root) && store.is_connected(root) {
        let parent_hidden = store
            .parent(root)
            .filter(|&p| p != root)
            .is_some_and(|p| resolve_effective_visibility_hidden(store, &StaticSemanticOracle, p));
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
        if let Some(val) = registered.get(&node) {
            if !node_hidden {
                items.push((node, val.clone(), is_subtree_disabled(store, node)));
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
