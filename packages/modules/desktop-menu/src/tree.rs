//! Ergonomic [`MenuTree`] and [`MenuBuilder`] helpers producing validated flat parent-indexed
//! `Vec<MenuItemSpec>` tables without manual `parent_id` bookkeeping.

use nativeview_abi::NvModStatus;

use crate::validate::validate_menu_items;
use crate::{MenuItemKind, MenuItemSpec, PredefinedMenuRole};

/// Validated flat parent-indexed menu item table ready for `set_app_menu`, `set_window_menu`,
/// `show_context_menu`, or `set_tray_icon`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MenuTree {
    items: Vec<MenuItemSpec>,
}

impl MenuTree {
    /// Creates a new [`MenuBuilder`] starting at root (`parent_id == 0`).
    #[inline]
    pub fn builder() -> MenuBuilder {
        MenuBuilder::new()
    }

    /// Validates an existing flat `Vec<MenuItemSpec>` and wraps it in a [`MenuTree`].
    pub fn try_from_items(items: Vec<MenuItemSpec>) -> Result<Self, NvModStatus> {
        validate_menu_items(&items)?;
        Ok(Self { items })
    }

    #[inline]
    pub fn items(&self) -> &[MenuItemSpec] {
        &self.items
    }

    #[inline]
    pub fn into_items(self) -> Vec<MenuItemSpec> {
        self.items
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Strongly typed menu item identifier (`0` denotes the menu root in `parent_id`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct MenuItemId(u32);

impl MenuItemId {
    pub const ROOT: Self = Self(0);

    #[inline]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Fluent builder constructing a topologically ordered flat [`MenuTree`].
#[derive(Debug, Clone, Default)]
pub struct MenuBuilder {
    items: Vec<MenuItemSpec>,
    parent_id: MenuItemId,
}

impl MenuBuilder {
    #[inline]
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            parent_id: MenuItemId::ROOT,
        }
    }

    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity),
            parent_id: MenuItemId::ROOT,
        }
    }

    /// Appends a clickable action menu item under the current parent.
    pub fn action(
        mut self,
        id: u32,
        label: impl Into<String>,
        accelerator: impl Into<String>,
    ) -> Self {
        self.push_action(id, label, accelerator, true);
        self
    }

    /// Appends a clickable action menu item with explicit enabled state.
    pub fn action_enabled(
        mut self,
        id: u32,
        label: impl Into<String>,
        accelerator: impl Into<String>,
        enabled: bool,
    ) -> Self {
        self.push_action(id, label, accelerator, enabled);
        self
    }

    /// Appends a horizontal separator under the current parent.
    pub fn separator(mut self, id: u32) -> Self {
        self.items.push(MenuItemSpec {
            id,
            parent_id: self.parent_id.raw(),
            kind: MenuItemKind::Separator,
            role: PredefinedMenuRole::None,
            label: String::new(),
            accelerator: String::new(),
            enabled: false,
            checked: false,
            radio_group: 0,
        });
        self
    }

    /// Appends a toggleable checkbox menu item under the current parent.
    pub fn checkbox(
        mut self,
        id: u32,
        label: impl Into<String>,
        accelerator: impl Into<String>,
        checked: bool,
    ) -> Self {
        self.items.push(MenuItemSpec {
            id,
            parent_id: self.parent_id.raw(),
            kind: MenuItemKind::Checkbox,
            role: PredefinedMenuRole::None,
            label: label.into(),
            accelerator: accelerator.into(),
            enabled: true,
            checked,
            radio_group: 0,
        });
        self
    }

    /// Appends a mutually exclusive radio menu item in `radio_group` under the current parent.
    pub fn radio(
        mut self,
        id: u32,
        label: impl Into<String>,
        accelerator: impl Into<String>,
        radio_group: u16,
        checked: bool,
    ) -> Self {
        self.items.push(MenuItemSpec {
            id,
            parent_id: self.parent_id.raw(),
            kind: MenuItemKind::Radio,
            role: PredefinedMenuRole::None,
            label: label.into(),
            accelerator: accelerator.into(),
            enabled: true,
            checked,
            radio_group,
        });
        self
    }

    /// Appends a platform-predefined OS menu role item (e.g. `Copy`, `Paste`, `Quit`).
    pub fn predefined(mut self, id: u32, role: PredefinedMenuRole) -> Self {
        self.items.push(MenuItemSpec {
            id,
            parent_id: self.parent_id.raw(),
            kind: MenuItemKind::Predefined,
            role,
            label: String::new(),
            accelerator: String::new(),
            enabled: true,
            checked: false,
            radio_group: 0,
        });
        self
    }

    /// Appends a submenu container item and populates its children using `build_children`.
    pub fn submenu(
        mut self,
        id: u32,
        label: impl Into<String>,
        build_children: impl FnOnce(MenuBuilder) -> MenuBuilder,
    ) -> Self {
        self.items.push(MenuItemSpec {
            id,
            parent_id: self.parent_id.raw(),
            kind: MenuItemKind::Submenu,
            role: PredefinedMenuRole::None,
            label: label.into(),
            accelerator: String::new(),
            enabled: true,
            checked: false,
            radio_group: 0,
        });
        let prev_parent = self.parent_id;
        self.parent_id = MenuItemId::from_raw(id);
        let mut child_builder = build_children(self);
        child_builder.parent_id = prev_parent;
        child_builder
    }

    /// Validates the accumulated items and builds an immutable [`MenuTree`].
    pub fn build(self) -> Result<MenuTree, NvModStatus> {
        MenuTree::try_from_items(self.items)
    }

    /// Validates and returns the raw flat `Vec<MenuItemSpec>`.
    pub fn build_items(self) -> Result<Vec<MenuItemSpec>, NvModStatus> {
        self.build().map(MenuTree::into_items)
    }

    fn push_action(
        &mut self,
        id: u32,
        label: impl Into<String>,
        accelerator: impl Into<String>,
        enabled: bool,
    ) {
        self.items.push(MenuItemSpec {
            id,
            parent_id: self.parent_id.raw(),
            kind: MenuItemKind::Action,
            role: PredefinedMenuRole::None,
            label: label.into(),
            accelerator: accelerator.into(),
            enabled,
            checked: false,
            radio_group: 0,
        });
    }
}
