//! Owned context menu types, ABI events, action/submenu bitflags, tri-state item state,
//! and preview configuration for [`crate::ContextMenu`].

use core::ops::{BitOr, BitOrAssign};

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};
use nativeview_abi::{EventEnum, NvAbi, ReprEnum};

pub use crate::preview::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, MenuAccessory, PreviewCommitStyle,
    PreviewConfig,
};

nativeview_abi::nv_policy! {
    /// Flat-word wire layout of `nv.res.context_menu_spec` / `nv.res.context_menu_deferred`: the
    /// version, bounds, header size, header flags and element discriminants every hand-written
    /// host codec (C++, Swift, Java, Dart) decodes against.
    pub policy CONTEXT_MENU_WIRE_POLICY = "context-menu-wire" in PolicyHome::Module("context-menu"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/context-menu/cxx/include/nv/context_menu/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/context-menu/apple/Sources/NativeViewContextMenuApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Java,
            path: "packages/modules/context-menu/android/src/main/java/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/context-menu/dart/lib/",
        },
    ];
    /// Wire format version for [`ContextMenuSpec`] and [`ContextMenuDeferred`].
    pub const CONTEXT_MENU_WIRE_VERSION: u32 = 2;
    /// Maximum total elements (actions, submenus, separators, deferred placeholders) in one resource.
    pub const CONTEXT_MENU_MAX_ITEMS: usize = 512;
    /// Maximum submenu nesting depth permitted in a context menu tree.
    pub const CONTEXT_MENU_MAX_DEPTH: usize = 8;
    /// Maximum UTF-8 byte length permitted for any menu title, subtitle, or icon name.
    pub const CONTEXT_MENU_MAX_STR_BYTES: usize = 1024;
    /// Maximum deferred resolution entries in one [`ContextMenuDeferred`] resource.
    pub const CONTEXT_MENU_MAX_DEFERRED_ENTRIES: usize = 64;
    /// Maximum [`MenuAccessory`] entries attached to one [`ContextMenuSpec`].
    pub const CONTEXT_MENU_MAX_ACCESSORIES: usize = 4;
    /// Number of fixed `u32` words per encoded [`MenuAccessory`] record.
    pub const CONTEXT_MENU_ACCESSORY_WORDS: usize = 4;
    /// Number of fixed header `u32` words preceding the accessory table and title in [`ContextMenuSpec`].
    pub const CONTEXT_MENU_SPEC_HEADER_WORDS: usize = 8;
    /// Spec header flag bit 0: [`PreviewConfig`] is present.
    pub const CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW: u32 = 1 << 0;
    /// Spec header flag bit 1: one or more [`MenuAccessory`] records follow the header.
    pub const CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES: u32 = 1 << 1;
    /// Encoded element kind discriminant: leaf action.
    pub const CONTEXT_MENU_ELEMENT_ACTION: u32 = 0;
    /// Encoded element kind discriminant: nested submenu.
    pub const CONTEXT_MENU_ELEMENT_SUBMENU: u32 = 1;
    /// Encoded element kind discriminant: visual separator.
    pub const CONTEXT_MENU_ELEMENT_SEPARATOR: u32 = 2;
    /// Encoded element kind discriminant: async deferred placeholder.
    pub const CONTEXT_MENU_ELEMENT_DEFERRED: u32 = 3;
    /// Encoded action state word: [`MenuItemState::Off`].
    pub const CONTEXT_MENU_ITEM_STATE_OFF: u32 = 0;
    /// Encoded action state word: [`MenuItemState::On`].
    pub const CONTEXT_MENU_ITEM_STATE_ON: u32 = 1;
    /// Encoded action state word: [`MenuItemState::Mixed`] (the largest valid state).
    pub const CONTEXT_MENU_ITEM_STATE_MIXED: u32 = 2;
    /// Encoded [`AccessoryLocation::Preview`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_LOCATION_PREVIEW: u32 = 0;
    /// Encoded [`AccessoryLocation::Menu`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_LOCATION_MENU: u32 = 1;
    /// Encoded [`AccessoryEdge::Top`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_EDGE_TOP: u32 = 0;
    /// Encoded [`AccessoryEdge::Bottom`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_EDGE_BOTTOM: u32 = 1;
    /// Encoded [`AccessoryEdge::Leading`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_EDGE_LEADING: u32 = 2;
    /// Encoded [`AccessoryEdge::Trailing`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_EDGE_TRAILING: u32 = 3;
    /// Encoded [`AccessoryAlignment::Start`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_ALIGNMENT_START: u32 = 0;
    /// Encoded [`AccessoryAlignment::Center`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_ALIGNMENT_CENTER: u32 = 1;
    /// Encoded [`AccessoryAlignment::End`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_ALIGNMENT_END: u32 = 2;
}

const _: () = {
    assert!(CONTEXT_MENU_ITEM_STATE_OFF == MenuItemState::Off as u32);
    assert!(CONTEXT_MENU_ITEM_STATE_ON == MenuItemState::On as u32);
    assert!(CONTEXT_MENU_ITEM_STATE_MIXED == MenuItemState::Mixed as u32);
    assert!(CONTEXT_MENU_ACCESSORY_LOCATION_PREVIEW == AccessoryLocation::Preview as u32);
    assert!(CONTEXT_MENU_ACCESSORY_LOCATION_MENU == AccessoryLocation::Menu as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_TOP == AccessoryEdge::Top as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_BOTTOM == AccessoryEdge::Bottom as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_LEADING == AccessoryEdge::Leading as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_TRAILING == AccessoryEdge::Trailing as u32);
    assert!(CONTEXT_MENU_ACCESSORY_ALIGNMENT_START == AccessoryAlignment::Start as u32);
    assert!(CONTEXT_MENU_ACCESSORY_ALIGNMENT_CENTER == AccessoryAlignment::Center as u32);
    assert!(CONTEXT_MENU_ACCESSORY_ALIGNMENT_END == AccessoryAlignment::End as u32);
};

/// Mask of all valid spec header flag bits.
pub(crate) const SPEC_FLAGS_ALL: u32 =
    CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW | CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES;

/// Events emitted by the [`crate::ContextMenu`] table (`nv.context_menu`).
///
/// Inline payload word `payload[0]` carries:
/// - `item_id` for [`ContextMenuEvent::Action`]
/// - `deferred_id` for [`ContextMenuEvent::DeferredRequest`]
/// - `0` for lifecycle and preview-commit events
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvContextMenuEvent", c_prefix = "NV_CONTEXT_MENU_EVENT_")]
pub enum ContextMenuEvent {
    /// User activated a menu action (`payload[0] = item_id`).
    Action = 0,
    /// Context menu is about to open.
    WillOpen = 1,
    /// Context menu finished opening.
    DidOpen = 2,
    /// Context menu is about to close.
    WillClose = 3,
    /// Context menu finished closing.
    DidClose = 4,
    /// Host requests dynamic items for a deferred placeholder (`payload[0] = deferred_id`).
    DeferredRequest = 5,
    /// User committed (tapped) the lifted preview.
    PreviewCommit = 6,
}

/// Decoded typed event payload for [`ContextMenuEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextMenuEventData {
    /// User selected action `item_id`.
    Action {
        /// Identifier of the activated [`MenuAction`].
        item_id: u32,
    },
    /// Menu is about to open.
    WillOpen,
    /// Menu finished opening.
    DidOpen,
    /// Menu is about to close.
    WillClose,
    /// Menu finished closing.
    DidClose,
    /// Host requests resolved elements for `deferred_id`.
    DeferredRequest {
        /// Identifier of the [`ContextMenuItem::Deferred`] placeholder.
        deferred_id: u32,
    },
    /// User tapped the lifted preview.
    PreviewCommit,
}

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
    /// Submenu options (`DISPLAY_INLINE`, `DESTRUCTIVE`, `SINGLE_SELECTION`).
    pub options: MenuSubmenuOptions,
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
            options: MenuSubmenuOptions::NONE,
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

    /// Sets submenu options bitflags.
    #[inline]
    #[must_use]
    pub const fn options(mut self, options: MenuSubmenuOptions) -> Self {
        self.options = options;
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
        }
    }

    /// Sets the menu header title.
    #[inline]
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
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

/// One resolved deferred placeholder entry inside [`ContextMenuDeferred`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeferredResolution {
    /// Deferred placeholder identifier matching [`ContextMenuItem::Deferred::deferred_id`].
    pub deferred_id: u32,
    /// Resolved menu items replacing the placeholder.
    pub items: Vec<ContextMenuItem>,
}

impl DeferredResolution {
    /// Creates a resolution entry for `deferred_id`.
    #[inline]
    #[must_use]
    pub fn new(deferred_id: u32, items: Vec<ContextMenuItem>) -> Self {
        Self { deferred_id, items }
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
            entries: vec![DeferredResolution { deferred_id, items }],
        }
    }
}
