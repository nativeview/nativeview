//! Single-source flat-word wire format policy (`CONTEXT_MENU_WIRE_POLICY`) for
//! `nv.res.context_menu_spec` and `nv.res.context_menu_deferred` (wire v3).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

use crate::preview::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition, PreviewCommitStyle,
    PreviewSize,
};
use crate::types::{MenuElementSize, MenuIconRenderingMode, MenuItemState};

nativeview_abi::nv_policy! {
    /// Flat-word wire layout of `nv.res.context_menu_spec` / `nv.res.context_menu_deferred`: the
    /// version, bounds, header size, header flags, and enum discriminants every hand-written host
    /// codec (C++, Swift, Java, Dart) decodes against.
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
    /// Wire format version for [`crate::ContextMenuSpec`] and [`crate::ContextMenuDeferred`].
    pub const CONTEXT_MENU_WIRE_VERSION: u32 = 3;
    /// Maximum total elements (actions, submenus, separators, deferred placeholders) in one resource.
    pub const CONTEXT_MENU_MAX_ITEMS: usize = 512;
    /// Maximum submenu nesting depth permitted in a context menu tree.
    pub const CONTEXT_MENU_MAX_DEPTH: usize = 8;
    /// Maximum UTF-8 byte length permitted for any menu title, subtitle, or icon name.
    pub const CONTEXT_MENU_MAX_STR_BYTES: usize = 1024;
    /// Maximum deferred resolution entries in one [`crate::ContextMenuDeferred`] resource.
    pub const CONTEXT_MENU_MAX_DEFERRED_ENTRIES: usize = 64;
    /// Maximum [`crate::MenuAccessory`] entries attached to one [`crate::ContextMenuSpec`].
    pub const CONTEXT_MENU_MAX_ACCESSORIES: usize = 4;
    /// Maximum allowed [`crate::MenuAccessory::transition_delay_ms`] in milliseconds (`1000`).
    pub const CONTEXT_MENU_MAX_TRANSITION_DELAY_MS: u32 = 1000;
    /// Number of fixed `u32` words per encoded [`crate::MenuAccessory`] record.
    pub const CONTEXT_MENU_ACCESSORY_WORDS: usize = 5;
    /// Number of fixed header `u32` words preceding the accessory table and title in [`crate::ContextMenuSpec`].
    pub const CONTEXT_MENU_SPEC_HEADER_WORDS: usize = 11;
    /// Spec header flag bit 0: [`crate::PreviewConfig`] is present.
    pub const CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW: u32 = 1 << 0;
    /// Spec header flag bit 1: one or more [`crate::MenuAccessory`] records follow the header.
    pub const CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES: u32 = 1 << 1;
    /// Spec header flag bit 2: [`crate::PreviewConfig::background_color`] is set (requires bit 0).
    pub const CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR: u32 = 1 << 2;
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
    /// Encoded [`MenuElementSize::Default`] discriminant.
    pub const CONTEXT_MENU_ELEMENT_SIZE_DEFAULT: u32 = 0;
    /// Encoded [`MenuElementSize::Small`] discriminant.
    pub const CONTEXT_MENU_ELEMENT_SIZE_SMALL: u32 = 1;
    /// Encoded [`MenuElementSize::Medium`] discriminant.
    pub const CONTEXT_MENU_ELEMENT_SIZE_MEDIUM: u32 = 2;
    /// Encoded [`MenuElementSize::Large`] discriminant.
    pub const CONTEXT_MENU_ELEMENT_SIZE_LARGE: u32 = 3;
    /// Encoded [`PreviewCommitStyle::Dismiss`] discriminant.
    pub const CONTEXT_MENU_PREVIEW_COMMIT_DISMISS: u32 = 0;
    /// Encoded [`PreviewCommitStyle::Pop`] discriminant.
    pub const CONTEXT_MENU_PREVIEW_COMMIT_POP: u32 = 1;
    /// Encoded [`PreviewSize::Inherit`] discriminant.
    pub const CONTEXT_MENU_PREVIEW_SIZE_INHERIT: u32 = 0;
    /// Encoded [`PreviewSize::Stretch`] discriminant.
    pub const CONTEXT_MENU_PREVIEW_SIZE_STRETCH: u32 = 1;
    /// Encoded [`MenuIconRenderingMode::Automatic`] discriminant.
    pub const CONTEXT_MENU_ICON_RENDERING_AUTOMATIC: u32 = 0;
    /// Encoded [`MenuIconRenderingMode::Monochrome`] discriminant.
    pub const CONTEXT_MENU_ICON_RENDERING_MONOCHROME: u32 = 1;
    /// Encoded [`MenuIconRenderingMode::Hierarchical`] discriminant.
    pub const CONTEXT_MENU_ICON_RENDERING_HIERARCHICAL: u32 = 2;
    /// Encoded [`MenuIconRenderingMode::Multicolor`] discriminant.
    pub const CONTEXT_MENU_ICON_RENDERING_MULTICOLOR: u32 = 3;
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
    /// Encoded [`AccessoryEdge::Auto`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_EDGE_AUTO: u32 = 4;
    /// Encoded [`AccessoryAlignment::Start`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_ALIGNMENT_START: u32 = 0;
    /// Encoded [`AccessoryAlignment::Center`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_ALIGNMENT_CENTER: u32 = 1;
    /// Encoded [`AccessoryAlignment::End`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_ALIGNMENT_END: u32 = 2;
    /// Encoded [`AccessoryAlignment::StretchTarget`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_TARGET: u32 = 3;
    /// Encoded [`AccessoryAlignment::StretchScreen`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_SCREEN: u32 = 4;
    /// Encoded [`AccessoryTransition::FadeScale`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_TRANSITION_FADE_SCALE: u32 = 0;
    /// Encoded [`AccessoryTransition::None`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_TRANSITION_NONE: u32 = 1;
    /// Encoded [`AccessoryTransition::Fade`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_TRANSITION_FADE: u32 = 2;
    /// Encoded [`AccessoryTransition::Slide`] discriminant.
    pub const CONTEXT_MENU_ACCESSORY_TRANSITION_SLIDE: u32 = 3;
}

const _: () = {
    assert!(CONTEXT_MENU_ITEM_STATE_OFF == MenuItemState::Off as u32);
    assert!(CONTEXT_MENU_ITEM_STATE_ON == MenuItemState::On as u32);
    assert!(CONTEXT_MENU_ITEM_STATE_MIXED == MenuItemState::Mixed as u32);
    assert!(CONTEXT_MENU_ELEMENT_SIZE_DEFAULT == MenuElementSize::Default as u32);
    assert!(CONTEXT_MENU_ELEMENT_SIZE_SMALL == MenuElementSize::Small as u32);
    assert!(CONTEXT_MENU_ELEMENT_SIZE_MEDIUM == MenuElementSize::Medium as u32);
    assert!(CONTEXT_MENU_ELEMENT_SIZE_LARGE == MenuElementSize::Large as u32);
    assert!(CONTEXT_MENU_PREVIEW_COMMIT_DISMISS == PreviewCommitStyle::Dismiss as u32);
    assert!(CONTEXT_MENU_PREVIEW_COMMIT_POP == PreviewCommitStyle::Pop as u32);
    assert!(CONTEXT_MENU_PREVIEW_SIZE_INHERIT == PreviewSize::Inherit as u32);
    assert!(CONTEXT_MENU_PREVIEW_SIZE_STRETCH == PreviewSize::Stretch as u32);
    assert!(CONTEXT_MENU_ICON_RENDERING_AUTOMATIC == MenuIconRenderingMode::Automatic as u32);
    assert!(CONTEXT_MENU_ICON_RENDERING_MONOCHROME == MenuIconRenderingMode::Monochrome as u32);
    assert!(CONTEXT_MENU_ICON_RENDERING_HIERARCHICAL == MenuIconRenderingMode::Hierarchical as u32);
    assert!(CONTEXT_MENU_ICON_RENDERING_MULTICOLOR == MenuIconRenderingMode::Multicolor as u32);
    assert!(CONTEXT_MENU_ACCESSORY_LOCATION_PREVIEW == AccessoryLocation::Preview as u32);
    assert!(CONTEXT_MENU_ACCESSORY_LOCATION_MENU == AccessoryLocation::Menu as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_TOP == AccessoryEdge::Top as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_BOTTOM == AccessoryEdge::Bottom as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_LEADING == AccessoryEdge::Leading as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_TRAILING == AccessoryEdge::Trailing as u32);
    assert!(CONTEXT_MENU_ACCESSORY_EDGE_AUTO == AccessoryEdge::Auto as u32);
    assert!(CONTEXT_MENU_ACCESSORY_ALIGNMENT_START == AccessoryAlignment::Start as u32);
    assert!(CONTEXT_MENU_ACCESSORY_ALIGNMENT_CENTER == AccessoryAlignment::Center as u32);
    assert!(CONTEXT_MENU_ACCESSORY_ALIGNMENT_END == AccessoryAlignment::End as u32);
    assert!(
        CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_TARGET
            == AccessoryAlignment::StretchTarget as u32
    );
    assert!(
        CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_SCREEN
            == AccessoryAlignment::StretchScreen as u32
    );
    assert!(CONTEXT_MENU_ACCESSORY_TRANSITION_FADE_SCALE == AccessoryTransition::FadeScale as u32);
    assert!(CONTEXT_MENU_ACCESSORY_TRANSITION_NONE == AccessoryTransition::None as u32);
    assert!(CONTEXT_MENU_ACCESSORY_TRANSITION_FADE == AccessoryTransition::Fade as u32);
    assert!(CONTEXT_MENU_ACCESSORY_TRANSITION_SLIDE == AccessoryTransition::Slide as u32);
};

/// Mask of all valid spec header flag bits.
pub(crate) const SPEC_FLAGS_ALL: u32 = CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW
    | CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES
    | CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR;
