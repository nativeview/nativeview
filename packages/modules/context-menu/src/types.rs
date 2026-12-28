//! Owned context menu types, ABI events, action/submenu bitflags, tri-state item state,
//! element size hints, icon rendering modes, and preview configuration for [`crate::ContextMenu`].

use core::ops::{BitOr, BitOrAssign};

use nativeview_abi::{NvAbi, ReprEnum};

pub use crate::events::{ContextMenuEvent, ContextMenuEventData};
pub use crate::preview::{
    AccessoryAlignment, AccessoryDelayMs, AccessoryEdge, AccessoryLocation, AccessoryTransition,
    MenuAccessory, PreviewCommitStyle, PreviewConfig, PreviewSize,
};
pub use crate::wire::*;

/// Bitflags describing action presentation and behavior (`UIMenuElementAttributes` parity).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MenuActionAttributes(pub u32);

impl MenuActionAttributes {
    /// Empty attribute mask.
    pub const NONE: Self = Self(0);
    /// Destructive action styling (`UIMenuElementAttributesDestructive`).
    pub const DESTRUCTIVE: Self = Self(1 << 0);
    /// Disabled action (`UIMenuElementAttributesDisabled`).
    pub const DISABLED: Self = Self(1 << 1);
    /// Hidden action (`UIMenuElementAttributesHidden`).
    pub const HIDDEN: Self = Self(1 << 2);
    /// Keeps the menu presented after activation (`UIMenuElementAttributesKeepsMenuPresented`).
    pub const KEEPS_MENU_PRESENTED: Self = Self(1 << 3);

    /// Mask of all valid attribute bits.
    pub const ALL_BITS: u32 =
        Self::DESTRUCTIVE.0 | Self::DISABLED.0 | Self::HIDDEN.0 | Self::KEEPS_MENU_PRESENTED.0;

    /// Returns raw bitmask words.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Constructs from raw bits, rejecting unknown upper bits.
    #[inline]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if (bits & !Self::ALL_BITS) == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }

    /// Returns `true` if all bits in `other` are set.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` if the `DESTRUCTIVE` bit is set.
    #[inline]
    pub const fn is_destructive(self) -> bool {
        self.contains(Self::DESTRUCTIVE)
    }

    /// Returns `true` if the `DISABLED` bit is set.
    #[inline]
    pub const fn is_disabled(self) -> bool {
        self.contains(Self::DISABLED)
    }

    /// Returns `true` if the `HIDDEN` bit is set.
    #[inline]
    pub const fn is_hidden(self) -> bool {
        self.contains(Self::HIDDEN)
    }

    /// Returns `true` if the `KEEPS_MENU_PRESENTED` bit is set.
    #[inline]
    pub const fn keeps_menu_presented(self) -> bool {
        self.contains(Self::KEEPS_MENU_PRESENTED)
    }
}

impl BitOr for MenuActionAttributes {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for MenuActionAttributes {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Bitflags configuring a nested submenu (`UIMenuOptions` parity).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MenuSubmenuOptions(pub u32);

impl MenuSubmenuOptions {
    /// Empty submenu option mask.
    pub const NONE: Self = Self(0);
    /// Display submenu children inline separated from siblings (`UIMenuOptionsDisplayInline`).
    pub const DISPLAY_INLINE: Self = Self(1 << 0);
    /// Style submenu trigger as destructive (`UIMenuOptionsDestructive`).
    pub const DESTRUCTIVE: Self = Self(1 << 1);
    /// Radio-style single-selection submenu (`UIMenuOptionsSingleSelection`).
    pub const SINGLE_SELECTION: Self = Self(1 << 2);

    /// Mask of all valid submenu option bits.
    pub const ALL_BITS: u32 =
        Self::DISPLAY_INLINE.0 | Self::DESTRUCTIVE.0 | Self::SINGLE_SELECTION.0;

    /// Returns raw bitmask bits.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Constructs from raw bits, rejecting unknown upper bits.
    #[inline]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if (bits & !Self::ALL_BITS) == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }

    /// Returns `true` if all bits in `other` are set.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` when `DISPLAY_INLINE` is set.
    #[inline]
    pub const fn is_display_inline(self) -> bool {
        self.contains(Self::DISPLAY_INLINE)
    }

    /// Returns `true` when `DESTRUCTIVE` is set.
    #[inline]
    pub const fn is_destructive(self) -> bool {
        self.contains(Self::DESTRUCTIVE)
    }

    /// Returns `true` when `SINGLE_SELECTION` is set.
    #[inline]
    pub const fn is_single_selection(self) -> bool {
        self.contains(Self::SINGLE_SELECTION)
    }
}

impl BitOr for MenuSubmenuOptions {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for MenuSubmenuOptions {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Tri-state checkmark state for a [`MenuAction`] (`UIMenuElementState` / `NSControlStateValue`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(name = "NvMenuItemState", c_prefix = "NV_MENU_ITEM_STATE_")]
pub enum MenuItemState {
    /// Unchecked (`UIMenuElementStateOff`).
    #[default]
    Off = 0,
    /// Checked (`UIMenuElementStateOn`).
    On = 1,
    /// Indeterminate / mixed (`UIMenuElementStateMixed`).
    Mixed = 2,
}

/// Preferred layout size for menu elements (`UIMenuElementSize` parity).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(
    name = "NvContextMenuElementSize",
    c_prefix = "NV_CONTEXT_MENU_ELEMENT_SIZE_"
)]
pub enum MenuElementSize {
    /// Platform default element layout (`UIMenuElementSizeAutomatic` / standard rows).
    #[default]
    Default = 0,
    /// Compact horizontal icon strip (`UIMenuElementSizeSmall`).
    Small = 1,
    /// Medium tiled/labeled strip (`UIMenuElementSizeMedium`).
    Medium = 2,
    /// Standard full-width list rows (`UIMenuElementSizeLarge`).
    Large = 3,
}

/// Symbol/icon color rendering mode for a [`MenuAction`] or [`MenuSubmenu`] icon.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(
    name = "NvContextMenuIconRenderingMode",
    c_prefix = "NV_CONTEXT_MENU_ICON_RENDERING_"
)]
pub enum MenuIconRenderingMode {
    /// Platform default icon rendering.
    #[default]
    Automatic = 0,
    /// Single-color monochrome tint rendering.
    Monochrome = 1,
    /// Layered opacity hierarchy tinted by `icon_color` (`SF Symbols` hierarchical mode).
    Hierarchical = 2,
    /// Intrinsic multi-color palette rendering (`SF Symbols` multicolor mode).
    Multicolor = 3,
}

/// Owned leaf menu action entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MenuAction {
    /// Stable application-chosen identifier emitted in [`ContextMenuEvent::Action`].
    pub id: u32,
    /// Primary label displayed in the menu.
    pub title: String,
    /// Optional secondary subtitle displayed beneath `title`.
    pub subtitle: Option<String>,
    /// Optional SF Symbol or platform icon name.
    pub icon: Option<String>,
    /// Optional icon tint color as a packed engine `Rgba` word
    /// (`r | g << 8 | b << 16 | a << 24`).
    pub icon_color: Option<u32>,
    /// Icon symbol rendering mode.
    pub icon_rendering: MenuIconRenderingMode,
    /// Action attributes bitflags (`DESTRUCTIVE`, `DISABLED`, `HIDDEN`, `KEEPS_MENU_PRESENTED`).
    pub attributes: MenuActionAttributes,
    /// Tri-state checkmark state (`Off`, `On`, `Mixed`).
    pub state: MenuItemState,
}

impl MenuAction {
    /// Creates an enabled action with `id` and `title`.
    #[inline]
    #[must_use]
    pub fn new(id: u32, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            subtitle: None,
            icon: None,
            icon_color: None,
            icon_rendering: MenuIconRenderingMode::Automatic,
            attributes: MenuActionAttributes::NONE,
            state: MenuItemState::Off,
        }
    }

    /// Sets an optional secondary subtitle.
    #[inline]
    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets an optional SF Symbol / platform icon name.
    #[inline]
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets an optional icon tint color as a packed engine `Rgba` word
    /// (`r | g << 8 | b << 16 | a << 24`).
    #[inline]
    #[must_use]
    pub const fn icon_color(mut self, color: u32) -> Self {
        self.icon_color = Some(color);
        self
    }

    /// Sets the icon symbol rendering mode.
    #[inline]
    #[must_use]
    pub const fn icon_rendering(mut self, mode: MenuIconRenderingMode) -> Self {
        self.icon_rendering = mode;
        self
    }

    /// Sets action attributes bitflags.
    #[inline]
    #[must_use]
    pub const fn attributes(mut self, attributes: MenuActionAttributes) -> Self {
        self.attributes = attributes;
        self
    }

    /// Marks this action as destructive.
    #[inline]
    #[must_use]
    pub const fn destructive(mut self) -> Self {
        self.attributes =
            MenuActionAttributes(self.attributes.0 | MenuActionAttributes::DESTRUCTIVE.0);
        self
    }

    /// Marks this action as disabled.
    #[inline]
    #[must_use]
    pub const fn disabled(mut self) -> Self {
        self.attributes =
            MenuActionAttributes(self.attributes.0 | MenuActionAttributes::DISABLED.0);
        self
    }

    /// Marks this action as hidden.
    #[inline]
    #[must_use]
    pub const fn hidden(mut self) -> Self {
        self.attributes = MenuActionAttributes(self.attributes.0 | MenuActionAttributes::HIDDEN.0);
        self
    }

    /// Marks this action to keep the menu presented when activated.
    #[inline]
    #[must_use]
    pub const fn keeps_menu_presented(mut self) -> Self {
        self.attributes =
            MenuActionAttributes(self.attributes.0 | MenuActionAttributes::KEEPS_MENU_PRESENTED.0);
        self
    }

    /// Sets tri-state checkmark state (`Off`, `On`, `Mixed`).
    #[inline]
    #[must_use]
    pub const fn state(mut self, state: MenuItemState) -> Self {
        self.state = state;
        self
    }
}

/// Owned nested submenu entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MenuSubmenu {
    /// Submenu identifier.
    pub id: u32,
    /// Submenu title (or section header when `DISPLAY_INLINE` is set).
    pub title: String,
    /// Optional subtitle.
    pub subtitle: Option<String>,
    /// Optional SF Symbol / icon name.
    pub icon: Option<String>,
    /// Optional icon tint color as a packed engine `Rgba` word
    /// (`r | g << 8 | b << 16 | a << 24`).
    pub icon_color: Option<u32>,
    /// Icon symbol rendering mode.
    pub icon_rendering: MenuIconRenderingMode,
    /// Submenu options (`DISPLAY_INLINE`, `DESTRUCTIVE`, `SINGLE_SELECTION`).
    pub options: MenuSubmenuOptions,
    /// Preferred element size hint for children of this submenu.
    pub preferred_element_size: MenuElementSize,
    /// Child menu items.
    pub items: Vec<ContextMenuItem>,
}

impl MenuSubmenu {
    /// Creates a submenu with `id`, `title`, and `items`.
    #[inline]
    #[must_use]
    pub fn new(id: u32, title: impl Into<String>, items: Vec<ContextMenuItem>) -> Self {
        Self {
            id,
            title: title.into(),
            subtitle: None,
            icon: None,
            icon_color: None,
            icon_rendering: MenuIconRenderingMode::Automatic,
            options: MenuSubmenuOptions::NONE,
            preferred_element_size: MenuElementSize::Default,
            items,
        }
    }

    /// Sets an optional subtitle.
    #[inline]
    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets an optional SF Symbol / icon name.
    #[inline]
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets an optional icon tint color as a packed engine `Rgba` word
    /// (`r | g << 8 | b << 16 | a << 24`).
    #[inline]
    #[must_use]
    pub const fn icon_color(mut self, color: u32) -> Self {
        self.icon_color = Some(color);
        self
    }

    /// Sets the icon symbol rendering mode.
    #[inline]
    #[must_use]
    pub const fn icon_rendering(mut self, mode: MenuIconRenderingMode) -> Self {
        self.icon_rendering = mode;
        self
    }

    /// Sets submenu options bitflags.
    #[inline]
    #[must_use]
    pub const fn options(mut self, options: MenuSubmenuOptions) -> Self {
        self.options = options;
        self
    }

    /// Sets the preferred element size hint for children of this submenu.
    #[inline]
    #[must_use]
    pub const fn preferred_element_size(mut self, size: MenuElementSize) -> Self {
        self.preferred_element_size = size;
        self
    }

    /// Marks this submenu as inline (`UIMenuOptionsDisplayInline`).
    #[inline]
    #[must_use]
    pub const fn display_inline(mut self) -> Self {
        self.options = MenuSubmenuOptions(self.options.0 | MenuSubmenuOptions::DISPLAY_INLINE.0);
        self
    }

    /// Marks this submenu as destructive (`UIMenuOptionsDestructive`).
    #[inline]
    #[must_use]
    pub const fn destructive(mut self) -> Self {
        self.options = MenuSubmenuOptions(self.options.0 | MenuSubmenuOptions::DESTRUCTIVE.0);
        self
    }

    /// Marks this submenu as single-selection (`UIMenuOptionsSingleSelection`).
    #[inline]
    #[must_use]
    pub const fn single_selection(mut self) -> Self {
        self.options = MenuSubmenuOptions(self.options.0 | MenuSubmenuOptions::SINGLE_SELECTION.0);
        self
    }
}

/// One item in a context menu tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContextMenuItem {
    /// Invocable menu action.
    Action(MenuAction),
    /// Nested submenu or inline section.
    Submenu(MenuSubmenu),
    /// Visual separator line.
    Separator,
    /// Async placeholder resolved lazily via [`ContextMenuEvent::DeferredRequest`] and
    /// [`ContextMenuDeferred`].
    Deferred {
        /// Identifier emitted in [`ContextMenuEvent::DeferredRequest`].
        deferred_id: u32,
    },
}

impl From<MenuAction> for ContextMenuItem {
    #[inline]
    fn from(action: MenuAction) -> Self {
        Self::Action(action)
    }
}

impl From<MenuSubmenu> for ContextMenuItem {
    #[inline]
    fn from(submenu: MenuSubmenu) -> Self {
        Self::Submenu(submenu)
    }
}

/// Flat-word resource holding the full declarative context menu tree, optional preview
/// configuration, and optional [`MenuAccessory`] views (`nv.res.context_menu_spec`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContextMenuSpec {
    /// Optional top-level menu header title (empty = untitled).
    pub title: String,
    /// Ordered top-level menu items.
    pub items: Vec<ContextMenuItem>,
    /// Optional custom preview configuration (`UIContextMenuInteraction` / SwiftUI preview).
    pub preview: Option<PreviewConfig>,
    /// Optional companion [`MenuAccessory`] views anchored to the preview or menu surface.
    pub accessories: Vec<MenuAccessory>,
    /// Preferred element layout size hint for top-level menu items.
    pub preferred_element_size: MenuElementSize,
}

impl ContextMenuSpec {
    /// Creates a new [`ContextMenuSpec`] with `items` and no title, preview, or accessories.
    #[inline]
    #[must_use]
    pub fn new(items: Vec<ContextMenuItem>) -> Self {
        Self {
            title: String::new(),
            items,
            preview: None,
            accessories: Vec::new(),
            preferred_element_size: MenuElementSize::Default,
        }
    }

    /// Sets the menu header title.
    #[inline]
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Sets the preferred element size hint for top-level menu items.
    #[inline]
    #[must_use]
    pub const fn preferred_element_size(mut self, size: MenuElementSize) -> Self {
        self.preferred_element_size = size;
        self
    }

    /// Attaches a [`PreviewConfig`].
    #[inline]
    #[must_use]
    pub const fn preview(mut self, preview: PreviewConfig) -> Self {
        self.preview = Some(preview);
        self
    }

    /// Appends a [`MenuAccessory`] view.
    #[inline]
    #[must_use]
    pub fn accessory(mut self, accessory: MenuAccessory) -> Self {
        self.accessories.push(accessory);
        self
    }

    /// Sets the list of [`MenuAccessory`] views.
    #[inline]
    #[must_use]
    pub fn accessories(mut self, accessories: Vec<MenuAccessory>) -> Self {
        self.accessories = accessories;
        self
    }
}

/// Typed deferred context-menu placeholder identifier matching
/// [`ContextMenuItem::Deferred::deferred_id`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeferredMenuId(pub u32);

impl DeferredMenuId {
    /// Returns the raw `u32` deferred placeholder identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw `u32` deferred placeholder identifier.
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for DeferredMenuId {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

/// One resolved deferred placeholder entry inside [`ContextMenuDeferred`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeferredResolution {
    /// Deferred placeholder identifier matching [`ContextMenuItem::Deferred::deferred_id`].
    pub deferred_id: DeferredMenuId,
    /// Resolved menu items replacing the placeholder.
    pub items: Vec<ContextMenuItem>,
}

impl DeferredResolution {
    /// Creates a resolution entry for `deferred_id`.
    #[inline]
    #[must_use]
    pub fn new(deferred_id: u32, items: Vec<ContextMenuItem>) -> Self {
        Self {
            deferred_id: DeferredMenuId(deferred_id),
            items,
        }
    }
}

/// Flat-word resource carrying resolved elements for one or more [`ContextMenuItem::Deferred`]
/// placeholders (`nv.res.context_menu_deferred`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ContextMenuDeferred {
    /// Monotonic revision bumped by the app when new deferred items arrive.
    pub revision: u32,
    /// Resolved entries keyed by `deferred_id`.
    pub entries: Vec<DeferredResolution>,
}

impl ContextMenuDeferred {
    /// Creates a new [`ContextMenuDeferred`] payload.
    #[inline]
    #[must_use]
    pub fn new(revision: u32, entries: Vec<DeferredResolution>) -> Self {
        Self { revision, entries }
    }

    /// Convenience constructor resolving a single `deferred_id`.
    #[inline]
    #[must_use]
    pub fn single(revision: u32, deferred_id: u32, items: Vec<ContextMenuItem>) -> Self {
        Self {
            revision,
            entries: vec![DeferredResolution::new(deferred_id, items)],
        }
    }
}
