//! Headless accessibility configuration ([`AriaConfig`]) and `SetSemantics` / `AriaProps`
//! modifier builders with zero hardcoded roles.

use nativeview_accessibility::SetSemantics;
use nativeview_reactive::ReadSignal;
use nativeview_tables::tables::{AriaOrientation, AriaRole, AriaTriState, Interaction};
use nativeview_view::{AriaProps, ModifierList, table_effect};

use crate::layout::Axis;

/// Optional WAI-ARIA and `SetSemantics` configuration for [`crate::view::VirtualList`].
///
/// By default (`AriaConfig::default()`), container and item roles are `None` (no hardcoded
/// `AriaRole::ListBox` or `AriaRole::Option`), while `set_semantics` is `true` so mounted items
/// report accurate 1-based `aria-posinset` and `aria-setsize` metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AriaConfig {
    /// Optional WAI-ARIA role for the scroll container (e.g. `Some(AriaRole::List)`).
    pub role: Option<AriaRole>,
    /// Optional accessible label (`aria-label`) for the scroll container.
    pub label: Option<String>,
    /// Optional WAI-ARIA role applied to each mounted item wrapper (e.g. `Some(AriaRole::ListItem)`).
    pub item_role: Option<AriaRole>,
    /// When `true`, attaches [`SetSemantics`] (`aria-posinset` 1-based, `aria-setsize`) to each
    /// mounted item wrapper.
    pub set_semantics: bool,
}

impl Default for AriaConfig {
    fn default() -> Self {
        Self {
            role: None,
            label: None,
            item_role: None,
            set_semantics: true,
        }
    }
}

impl AriaConfig {
    /// Creates an empty [`AriaConfig`] with `set_semantics: true` and no forced roles.
    pub const fn new() -> Self {
        Self {
            role: None,
            label: None,
            item_role: None,
            set_semantics: true,
        }
    }

    /// Convenience preset for a semantic `list` / `listitem` pair.
    pub fn list(label: impl Into<String>) -> Self {
        Self {
            role: Some(AriaRole::List),
            label: Some(label.into()),
            item_role: Some(AriaRole::ListItem),
            set_semantics: true,
        }
    }

    /// Convenience preset for a selectable `listbox` / `option` pair.
    pub fn listbox(label: impl Into<String>) -> Self {
        Self {
            role: Some(AriaRole::ListBox),
            label: Some(label.into()),
            item_role: Some(AriaRole::Option),
            set_semantics: true,
        }
    }

    /// Convenience preset for a semantic `grid` / `gridcell` pair.
    pub fn grid(label: impl Into<String>) -> Self {
        Self {
            role: Some(AriaRole::Grid),
            label: Some(label.into()),
            item_role: Some(AriaRole::GridCell),
            set_semantics: true,
        }
    }

    /// Sets the optional container WAI-ARIA role.
    pub fn role(mut self, role: AriaRole) -> Self {
        self.role = Some(role);
        self
    }

    /// Sets the optional container accessible label.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the optional per-item WAI-ARIA role.
    pub fn item_role(mut self, role: AriaRole) -> Self {
        self.item_role = Some(role);
        self
    }

    /// Enables or disables per-item [`SetSemantics`] (`aria-posinset` / `aria-setsize`).
    pub const fn set_semantics(mut self, enabled: bool) -> Self {
        self.set_semantics = enabled;
        self
    }
}

/// Builds container [`AriaProps`] from `config` and `axis`, attaching only fields that were
/// explicitly configured.
pub(crate) fn build_container_aria(config: &AriaConfig, axis: Axis) -> Option<AriaProps> {
    if config.role.is_none() && config.label.is_none() {
        return None;
    }
    let mut props = AriaProps::new();
    if let Some(role) = config.role {
        props = props.role(role);
        let orientation = match axis {
            Axis::Vertical => AriaOrientation::Vertical,
            Axis::Horizontal => AriaOrientation::Horizontal,
        };
        props = props.orientation(orientation);
    }
    if let Some(label) = &config.label {
        props = props.label(label.clone());
    }
    Some(props)
}

/// Builds per-item accessibility modifiers (`AriaProps`, optional `SetSemantics`, optional
/// roving `tab_index`) for a mounted item wrapper.
pub(crate) fn build_item_aria_modifiers(
    config: &AriaConfig,
    index_sig: ReadSignal<usize>,
    total_count_sig: ReadSignal<usize>,
    selected_sig: Option<ReadSignal<Option<usize>>>,
    active_sig: Option<ReadSignal<bool>>,
) -> ModifierList {
    let mut mods = ModifierList::new();

    if let Some(item_role) = config.item_role {
        let mut aria = AriaProps::new().role(item_role);
        if let Some(sel_sig) = selected_sig
            && matches!(
                item_role,
                AriaRole::Option | AriaRole::Tab | AriaRole::TreeItem | AriaRole::GridCell
            )
        {
            aria = aria.selected(move || {
                let idx = index_sig.get();
                let is_sel = sel_sig.get() == Some(idx);
                Some(if is_sel {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            });
        }
        mods.push(aria);
    }

    if let Some(sel_sig) = selected_sig {
        mods.push(table_effect(
            move || {
                if let Some(act) = active_sig
                    && !act.get()
                {
                    return None;
                }
                let idx = index_sig.get();
                Some(if sel_sig.get() == Some(idx) {
                    0i16
                } else {
                    -1i16
                })
            },
            |tx, node, &tab_idx| {
                tx.edit::<Interaction>(node).tab_index(tab_idx);
            },
        ));
    }

    if config.set_semantics {
        mods.push(table_effect(
            move || {
                if let Some(act) = active_sig
                    && !act.get()
                {
                    return (0u32, 0u32);
                }
                let total = total_count_sig.get();
                if total == 0 {
                    return (0u32, 0u32);
                }
                let idx = index_sig.get();
                let pos = u32::try_from(idx.saturating_add(1)).unwrap_or(u32::MAX);
                let size = u32::try_from(total).unwrap_or(u32::MAX);
                (pos, size)
            },
            |tx, node, &(pos, size)| {
                tx.edit::<SetSemantics>(node).pos_in_set(pos).set_size(size);
            },
        ));
    }

    mods
}
