//! Thin per-widget base recipe dispatch after [`super::RecipeTheme`] injects `(skin, terminal)`.
//!
//! All skin and terminal styling lives as declarative `recipe!` data in [`super::controls`] and
//! [`super::overlays`] (zero hand-coded `tw!()` overrides in Rust), so copying a recipe or
//! component preserves exact pixel behavior across all 4 skins and `PlatformLook::Terminal`.
//!
//! Recipes whose per-slot variant Cartesian product fits within `recipe!`'s compile-time
//! specialization budget resolve directly with **0 heap allocations**. Recipes with large multi-axis
//! products (`ButtonRecipe`, `IconButtonRecipe`) cache their resolved slots in a bounded
//! thread-local table so steady-state resolution also allocates nothing.

use std::borrow::Cow;
#[cfg(feature = "button")]
use std::cell::RefCell;

#[cfg(feature = "button")]
use nativeview_abi::hash::HashMap;
use nativeview_style::SlotRecipe;

use crate::theme::Skin;

use super::controls::{
    BadgeRecipe, BadgeRecipeProps, BadgeRecipeSlots, CardRecipe, CardRecipeProps, CardRecipeSlots,
    DialogRecipeProps, InputRecipe, InputRecipeProps, InputRecipeSlots, TabsRecipeProps,
};
#[cfg(feature = "button")]
use super::controls::{
    ButtonRecipe, ButtonRecipeProps, ButtonRecipeSlots, IconButtonRecipe, IconButtonRecipeProps,
    IconButtonRecipeSlots,
};
use super::data::{
    AccordionRecipeProps, CollapsibleRecipeProps, DatePickerRecipeProps, SeparatorRecipeProps,
    TableRecipeProps,
};
use super::feedback::{
    AlertDialogRecipeProps, EmptyStateRecipeProps, HoldToConfirmRecipeProps, SkeletonRecipeProps,
    SpinnerRecipeProps, ToggleRecipeProps,
};
use super::forms::{
    CheckboxRecipeProps, GaugeRecipeProps, PasswordInputRecipeProps, PinInputRecipeProps,
    ProgressRecipeProps, RadioGroupRecipeProps, SliderRecipeProps, SwitchRecipeProps,
};
use super::navigation::{
    AppShellRecipeProps, BreadcrumbRecipeProps, NavbarRecipeProps, SidebarRecipeProps,
    SkipLinkRecipeProps, ToolbarRecipeProps,
};
#[cfg(feature = "overlays")]
use super::overlays::{
    ComboboxRecipe, ComboboxRecipeProps, ComboboxRecipeSlots, ContextMenuRecipe,
    ContextMenuRecipeProps, ContextMenuRecipeSlots, DropdownMenuRecipe, DropdownMenuRecipeProps,
    DropdownMenuRecipeSlots, HoverCardRecipeProps, PopoverRecipe, PopoverRecipeProps,
    PopoverRecipeSlots, SelectRecipe, SelectRecipeProps, SelectRecipeSlots, ToastRecipe,
    ToastRecipeProps, ToastRecipeSlots, TooltipRecipeProps,
};
#[cfg(feature = "overlays")]
use super::sheets::{BottomSheetRecipeProps, SheetDockRecipeProps, SheetRecipeProps};

/// Injects the active [`super::RecipeTheme`] `(skin, terminal)` into recipes declaring those axes.
pub(crate) trait TuneSkinLook: Clone {
    #[inline]
    fn tune_skin_look(&self, _skin: Skin, _terminal: bool) -> Cow<'_, Self> {
        Cow::Borrowed(self)
    }
}

macro_rules! impl_tune_skin_look {
    ($($(#[$meta:meta])* $ty:ty),* $(,)?) => {
        $(
            $(#[$meta])*
            impl TuneSkinLook for $ty {
                #[inline]
                fn tune_skin_look(&self, skin: Skin, terminal: bool) -> Cow<'_, Self> {
                    if self.skin == skin && self.terminal == terminal {
                        Cow::Borrowed(self)
                    } else {
                        let mut tuned = self.clone();
                        tuned.skin = skin;
                        tuned.terminal = terminal;
                        Cow::Owned(tuned)
                    }
                }
            }
        )*
    };
}

macro_rules! impl_noop_skin_look {
    ($($(#[$meta:meta])* $ty:ty),* $(,)?) => {
        $(
            $(#[$meta])*
            impl TuneSkinLook for $ty {}
        )*
    };
}

impl_tune_skin_look!(
    #[cfg(feature = "button")]
    ButtonRecipeProps,
    #[cfg(feature = "button")]
    IconButtonRecipeProps,
    BadgeRecipeProps,
    CardRecipeProps,
    InputRecipeProps,
    #[cfg(feature = "overlays")]
    SelectRecipeProps,
    #[cfg(feature = "overlays")]
    ComboboxRecipeProps,
    #[cfg(feature = "overlays")]
    PopoverRecipeProps,
    #[cfg(feature = "overlays")]
    DropdownMenuRecipeProps,
    #[cfg(feature = "overlays")]
    ContextMenuRecipeProps,
    #[cfg(feature = "overlays")]
    ToastRecipeProps,
);

impl_noop_skin_look!(
    DialogRecipeProps,
    TabsRecipeProps,
    SwitchRecipeProps,
    CheckboxRecipeProps,
    SliderRecipeProps,
    RadioGroupRecipeProps,
    ProgressRecipeProps,
    GaugeRecipeProps,
    PasswordInputRecipeProps,
    PinInputRecipeProps,
    SkeletonRecipeProps,
    SpinnerRecipeProps,
    EmptyStateRecipeProps,
    AlertDialogRecipeProps,
    ToggleRecipeProps,
    HoldToConfirmRecipeProps,
    BreadcrumbRecipeProps,
    SkipLinkRecipeProps,
    AccordionRecipeProps,
    CollapsibleRecipeProps,
    TableRecipeProps,
    DatePickerRecipeProps,
    SeparatorRecipeProps,
    NavbarRecipeProps,
    ToolbarRecipeProps,
    AppShellRecipeProps,
    SidebarRecipeProps,
    #[cfg(feature = "overlays")]
    SheetRecipeProps,
    #[cfg(feature = "overlays")]
    SheetDockRecipeProps,
    #[cfg(feature = "overlays")]
    BottomSheetRecipeProps,
    #[cfg(feature = "overlays")]
    HoverCardRecipeProps,
    #[cfg(feature = "overlays")]
    TooltipRecipeProps,
);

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
pub(crate) fn button(props: &ButtonRecipeProps) -> ButtonRecipeSlots {
    let bits = (props.variant as u64)
        | ((props.size as u64) << 4)
        | ((props.loading as u64) << 8)
        | ((props.disabled as u64) << 9);
    cached_slots!(
        BUTTON_CACHE,
        ButtonRecipeSlots,
        skin_key(props.skin, props.terminal, bits),
        ButtonRecipe.resolve_slots(props)
    )
}

#[cfg(feature = "button")]
pub(crate) fn icon_button(props: &IconButtonRecipeProps) -> IconButtonRecipeSlots {
    let bits = (props.variant as u64)
        | ((props.size as u64) << 4)
        | ((props.loading as u64) << 8)
        | ((props.disabled as u64) << 9);
    cached_slots!(
        ICON_BUTTON_CACHE,
        IconButtonRecipeSlots,
        skin_key(props.skin, props.terminal, bits),
        IconButtonRecipe.resolve_slots(props)
    )
}

#[inline]
pub(crate) fn badge(props: &BadgeRecipeProps) -> BadgeRecipeSlots {
    BadgeRecipe.resolve_slots(props)
}

#[inline]
pub(crate) fn card(props: &CardRecipeProps) -> CardRecipeSlots {
    CardRecipe.resolve_slots(props)
}

#[inline]
pub(crate) fn input(props: &InputRecipeProps) -> InputRecipeSlots {
    InputRecipe.resolve_slots(props)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn select(props: &SelectRecipeProps) -> SelectRecipeSlots {
    SelectRecipe.resolve_slots(props)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn popover(props: &PopoverRecipeProps) -> PopoverRecipeSlots {
    PopoverRecipe.resolve_slots(props)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn combobox(props: &ComboboxRecipeProps) -> ComboboxRecipeSlots {
    ComboboxRecipe.resolve_slots(props)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn dropdown_menu(props: &DropdownMenuRecipeProps) -> DropdownMenuRecipeSlots {
    DropdownMenuRecipe.resolve_slots(props)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn context_menu(props: &ContextMenuRecipeProps) -> ContextMenuRecipeSlots {
    ContextMenuRecipe.resolve_slots(props)
}

#[cfg(feature = "overlays")]
#[inline]
pub(crate) fn toast(props: &ToastRecipeProps) -> ToastRecipeSlots {
    ToastRecipe.resolve_slots(props)
}
