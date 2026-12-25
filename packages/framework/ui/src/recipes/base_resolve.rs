//! Thin per-widget base recipe dispatch injecting the active [`Skin`] and `terminal` flag into
//! each recipe's declarative `recipe!` axes.
//!
//! All skin and terminal styling lives as declarative `recipe!` data in [`super::controls`] and
//! [`super::overlays`] (zero hand-coded `tw!()` overrides in Rust), so copying a recipe or
//! component preserves exact pixel behavior across all 4 skins and `PlatformLook::Terminal`.
//!
//! Recipes whose per-slot variant Cartesian product fits within `recipe!`'s compile-time
//! specialization budget resolve directly with **0 heap allocations**. Recipes with large multi-axis
//! products (`ButtonRecipe`, `IconButtonRecipe`) cache their resolved slots in a bounded
//! thread-local table so steady-state resolution also allocates nothing.

#[cfg(feature = "button")]
use std::cell::RefCell;

#[cfg(feature = "button")]
use nativeview_abi::hash::HashMap;
use nativeview_style::SlotRecipe;

use crate::theme::Skin;

#[cfg(feature = "button")]
use super::controls::{
    ButtonRecipe, ButtonRecipeProps, ButtonRecipeSlots, IconButtonRecipe, IconButtonRecipeProps,
    IconButtonRecipeSlots,
};
use super::controls::{
    BadgeRecipe, BadgeRecipeProps, BadgeRecipeSlots, CardRecipe, CardRecipeProps, CardRecipeSlots,
    InputRecipe, InputRecipeProps, InputRecipeSlots,
};
#[cfg(feature = "overlays")]
use super::overlays::{
    ComboboxRecipe, ComboboxRecipeProps, ComboboxRecipeSlots, ContextMenuRecipe,
    ContextMenuRecipeProps, ContextMenuRecipeSlots, DropdownMenuRecipe, DropdownMenuRecipeProps,
    DropdownMenuRecipeSlots, PopoverRecipe, PopoverRecipeProps, PopoverRecipeSlots, SelectRecipe,
    SelectRecipeProps, SelectRecipeSlots,
};

#[cfg(feature = "button")]
const MAX_SLOT_CACHE_ENTRIES: usize = 1024;

#[cfg(feature = "button")]
macro_rules! cached_slots {
    ($cache_name:ident, $ty:ty, $key:expr, $build:expr) => {{
        thread_local! {
            static $cache_name: RefCell<HashMap<u64, $ty>> = RefCell::new(HashMap::default());
        }
        let key: u64 = $key;
        $cache_name.with(|cell| {
            if let Some(hit) = cell.borrow().get(&key) {
                return hit.clone();
            }
            let built = $build;
            let mut map = cell.borrow_mut();
            if map.len() >= MAX_SLOT_CACHE_ENTRIES {
                map.clear();
            }
            map.insert(key, built.clone());
            built
        })
    }};
}

#[cfg(feature = "button")]
#[inline]
const fn skin_key(skin: Skin, terminal: bool, bits: u64) -> u64 {
    ((skin as u64) << 56) | ((terminal as u64) << 55) | bits
}

#[cfg(feature = "button")]
pub(crate) fn button(
    skin: Skin,
    terminal: bool,
    props: &ButtonRecipeProps,
) -> ButtonRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    let bits = (tuned.variant as u64)
        | ((tuned.size as u64) << 4)
        | ((tuned.loading as u64) << 8)
        | ((tuned.disabled as u64) << 9);
    cached_slots!(
        BUTTON_CACHE,
        ButtonRecipeSlots,
        skin_key(skin, terminal, bits),
        ButtonRecipe.resolve_slots(&tuned)
    )
}

#[cfg(feature = "button")]
pub(crate) fn icon_button(
    skin: Skin,
    terminal: bool,
    props: &IconButtonRecipeProps,
) -> IconButtonRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    let bits = (tuned.variant as u64)
        | ((tuned.size as u64) << 4)
        | ((tuned.loading as u64) << 8)
        | ((tuned.disabled as u64) << 9);
    cached_slots!(
        ICON_BUTTON_CACHE,
        IconButtonRecipeSlots,
        skin_key(skin, terminal, bits),
        IconButtonRecipe.resolve_slots(&tuned)
    )
}

#[inline]
pub(crate) fn badge(skin: Skin, terminal: bool, props: &BadgeRecipeProps) -> BadgeRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    BadgeRecipe.resolve_slots(&tuned)
}

#[inline]
pub(crate) fn card(skin: Skin, terminal: bool, props: &CardRecipeProps) -> CardRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    CardRecipe.resolve_slots(&tuned)
}

#[inline]
pub(crate) fn input(skin: Skin, terminal: bool, props: &InputRecipeProps) -> InputRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    InputRecipe.resolve_slots(&tuned)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn select(skin: Skin, terminal: bool, props: &SelectRecipeProps) -> SelectRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    SelectRecipe.resolve_slots(&tuned)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn popover(
    skin: Skin,
    terminal: bool,
    props: &PopoverRecipeProps,
) -> PopoverRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    PopoverRecipe.resolve_slots(&tuned)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn combobox(
    skin: Skin,
    terminal: bool,
    props: &ComboboxRecipeProps,
) -> ComboboxRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    ComboboxRecipe.resolve_slots(&tuned)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn dropdown_menu(
    skin: Skin,
    terminal: bool,
    props: &DropdownMenuRecipeProps,
) -> DropdownMenuRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    DropdownMenuRecipe.resolve_slots(&tuned)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn context_menu(
    skin: Skin,
    terminal: bool,
    props: &ContextMenuRecipeProps,
) -> ContextMenuRecipeSlots {
    let mut tuned = props.clone();
    tuned.skin = skin;
    tuned.terminal = terminal;
    ContextMenuRecipe.resolve_slots(&tuned)
}
