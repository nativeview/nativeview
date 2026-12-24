//! Per-widget base recipe resolution applying [`crate::PlatformLook::Terminal`] and [`Skin`]
//! adjustments on demand, cached per `(Skin, terminal, props)` so non-default skins (`Shadcn`,
//! `Editorial`, `Soft`) and `PlatformLook::Terminal` perform **0 heap allocations** in steady
//! state and preserve stable `StyleSpec::DynamicKeyed` IDs for `ThemeStyleCache`.
//!
//! Each function lives at the widget's resolution boundary so apps that never mount a widget (or
//! extend its recipe) allow LLVM LTO to dead-code-eliminate both the default recipe and any
//! look/skin overrides for that widget.

use std::cell::RefCell;

use nativeview_abi::hash::HashMap;
use nativeview_style::{tw, SlotRecipe};

use crate::theme::Skin;

#[cfg(feature = "button")]
use super::controls::{ButtonRecipe, ButtonRecipeProps, ButtonRecipeSlots};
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

const MAX_SLOT_CACHE_ENTRIES: usize = 1024;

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
    if !terminal && skin == Skin::Precision {
        return ButtonRecipe.resolve_slots(props);
    }
    let ButtonRecipeProps {
        variant,
        size,
        loading,
        disabled,
    } = *props;
    let bits = (variant as u64)
        | ((size as u64) << 4)
        | ((loading as u64) << 8)
        | ((disabled as u64) << 9);
    cached_slots!(BUTTON_CACHE, ButtonRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = ButtonRecipe.resolve_slots(props);
        if !terminal {
            match skin {
                Skin::Shadcn => {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-md shadow-xs"));
                }
                Skin::Editorial => {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xs"));
                    slots.label = core::mem::take(&mut slots.label).merge(tw!("tracking-wide"));
                }
                Skin::Soft => {
                    slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-full"));
                }
                Skin::Precision => {}
            }
        }
        slots
    })
}

pub(crate) fn badge(skin: Skin, terminal: bool, props: &BadgeRecipeProps) -> BadgeRecipeSlots {
    if !terminal && skin != Skin::Editorial {
        return BadgeRecipe.resolve_slots(props);
    }
    let BadgeRecipeProps { variant, subtle } = *props;
    let bits = (variant as u64) | ((subtle as u64) << 4);
    cached_slots!(BADGE_CACHE, BadgeRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = BadgeRecipe.resolve_slots(props);
        if terminal {
            slots.root =
                core::mem::take(&mut slots.root).merge(tw!("py-0 border-0 rounded-none px-1"));
        } else if skin == Skin::Editorial {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xs"));
        }
        slots
    })
}

pub(crate) fn card(skin: Skin, terminal: bool, props: &CardRecipeProps) -> CardRecipeSlots {
    if terminal || skin == Skin::Precision {
        return CardRecipe.resolve_slots(props);
    }
    let CardRecipeProps { variant } = *props;
    let bits = variant as u64;
    cached_slots!(CARD_CACHE, CardRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = CardRecipe.resolve_slots(props);
        match skin {
            Skin::Shadcn => {
                slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-lg shadow-xs"));
            }
            Skin::Editorial => {
                slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-sm"));
            }
            Skin::Soft => {
                slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-2xl p-5"));
            }
            Skin::Precision => {}
        }
        slots
    })
}

pub(crate) fn input(skin: Skin, terminal: bool, props: &InputRecipeProps) -> InputRecipeSlots {
    if !terminal && skin != Skin::Soft {
        return InputRecipe.resolve_slots(props);
    }
    let InputRecipeProps {
        invalid,
        disabled,
        read_only,
        multiline,
    } = *props;
    let bits = (invalid as u64)
        | ((disabled as u64) << 1)
        | ((read_only as u64) << 2)
        | ((multiline as u64) << 3);
    cached_slots!(INPUT_CACHE, InputRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = InputRecipe.resolve_slots(props);
        if terminal {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.field = core::mem::take(&mut slots.field).merge(tw!(
                "min-h-0 py-0 px-2 border hc:border rounded-none leading-none \
                 focus:ring-1 focus:ring-inset focus:ring-offset-0 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0"
            ));
            if props.multiline {
                slots.field = core::mem::take(&mut slots.field).merge(tw!("min-h-12"));
            }
        } else if skin == Skin::Soft {
            slots.field = core::mem::take(&mut slots.field).merge(tw!("rounded-xl"));
        }
        slots
    })
}

#[cfg(feature = "overlays")]
pub(crate) fn select(skin: Skin, terminal: bool, props: &SelectRecipeProps) -> SelectRecipeSlots {
    if !terminal && skin != Skin::Soft {
        return SelectRecipe.resolve_slots(props);
    }
    let SelectRecipeProps {
        open,
        invalid,
        disabled,
        placeholder,
        highlighted,
        selected,
        option_disabled,
    } = *props;
    let bits = (open as u64)
        | ((invalid as u64) << 1)
        | ((disabled as u64) << 2)
        | ((placeholder as u64) << 3)
        | ((highlighted as u64) << 4)
        | ((selected as u64) << 5)
        | ((option_disabled as u64) << 6);
    cached_slots!(SELECT_CACHE, SelectRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = SelectRecipe.resolve_slots(props);
        if terminal {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!(
                "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
                 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0 focus-visible:bg-accent"
            ));
            slots.value = core::mem::take(&mut slots.value).merge(tw!("leading-none"));
            slots.option_label = core::mem::take(&mut slots.option_label).merge(tw!("leading-none"));
            if props.open {
                slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("bg-accent"));
            }
            slots.popover = core::mem::take(&mut slots.popover).merge(tw!(
                "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
            ));
            slots.option = core::mem::take(&mut slots.option).merge(tw!(
                "min-h-0 py-0 px-2 border-0 rounded-none leading-none"
            ));
            if props.highlighted {
                slots.option = core::mem::take(&mut slots.option).merge(tw!("bg-accent border-0"));
                slots.option_label =
                    core::mem::take(&mut slots.option_label).merge(tw!("text-accent-foreground"));
                slots.indicator =
                    core::mem::take(&mut slots.indicator).merge(tw!("text-accent-foreground"));
            }
        } else if skin == Skin::Soft {
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("rounded-xl"));
            slots.popover = core::mem::take(&mut slots.popover).merge(tw!("rounded-xl"));
        }
        slots
    })
}

#[cfg(feature = "overlays")]
pub(crate) fn popover(
    skin: Skin,
    terminal: bool,
    props: &PopoverRecipeProps,
) -> PopoverRecipeSlots {
    if terminal || skin != Skin::Soft {
        return PopoverRecipe.resolve_slots(props);
    }
    let PopoverRecipeProps { open } = *props;
    let bits = open as u64;
    cached_slots!(POPOVER_CACHE, PopoverRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = PopoverRecipe.resolve_slots(props);
        slots.content = core::mem::take(&mut slots.content).merge(tw!("rounded-xl"));
        slots
    })
}

#[cfg(feature = "overlays")]
pub(crate) fn combobox(
    skin: Skin,
    terminal: bool,
    props: &ComboboxRecipeProps,
) -> ComboboxRecipeSlots {
    if !terminal {
        return ComboboxRecipe.resolve_slots(props);
    }
    let ComboboxRecipeProps {
        disabled,
        highlighted,
        selected,
        option_disabled,
    } = *props;
    let bits = (disabled as u64)
        | ((highlighted as u64) << 1)
        | ((selected as u64) << 2)
        | ((option_disabled as u64) << 3);
    cached_slots!(COMBOBOX_CACHE, ComboboxRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = ComboboxRecipe.resolve_slots(props);
        slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
        slots.input = core::mem::take(&mut slots.input).merge(tw!(
            "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
             focus:ring-1 focus:ring-inset focus:ring-offset-0 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0"
        ));
        slots.popover = core::mem::take(&mut slots.popover).merge(tw!(
            "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
        ));
        slots.option = core::mem::take(&mut slots.option).merge(tw!(
            "min-h-0 py-0 px-2 border-0 rounded-none leading-none"
        ));
        slots.empty = core::mem::take(&mut slots.empty).merge(tw!("py-0 px-2"));
        if props.highlighted {
            slots.option = core::mem::take(&mut slots.option).merge(tw!("bg-accent border-0"));
            slots.option_label =
                core::mem::take(&mut slots.option_label).merge(tw!("text-accent-foreground"));
        }
        slots
    })
}

#[cfg(feature = "overlays")]
pub(crate) fn dropdown_menu(
    skin: Skin,
    terminal: bool,
    props: &DropdownMenuRecipeProps,
) -> DropdownMenuRecipeSlots {
    if !terminal {
        return DropdownMenuRecipe.resolve_slots(props);
    }
    let DropdownMenuRecipeProps {
        open,
        active,
        destructive,
        disabled,
    } = *props;
    let bits = (open as u64)
        | ((active as u64) << 1)
        | ((destructive as u64) << 2)
        | ((disabled as u64) << 3);
    cached_slots!(DROPDOWN_CACHE, DropdownMenuRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = DropdownMenuRecipe.resolve_slots(props);
        slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
        slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!(
            "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
             focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0 focus-visible:bg-accent"
        ));
        if props.open {
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("bg-accent"));
        }
        slots.content = core::mem::take(&mut slots.content).merge(tw!(
            "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
        ));
        slots.item = core::mem::take(&mut slots.item).merge(tw!(
            "min-h-0 py-0 px-2 border-0 rounded-none leading-none \
             focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0 focus-visible:bg-accent"
        ));
        if props.active {
            slots.item = core::mem::take(&mut slots.item).merge(tw!("bg-accent border-0"));
            if !props.destructive {
                slots.item_label = core::mem::take(&mut slots.item_label)
                    .merge(tw!("text-accent-foreground"));
            }
        }
        slots
    })
}

#[cfg(feature = "overlays")]
pub(crate) fn context_menu(
    skin: Skin,
    terminal: bool,
    props: &ContextMenuRecipeProps,
) -> ContextMenuRecipeSlots {
    if !terminal {
        return ContextMenuRecipe.resolve_slots(props);
    }
    let ContextMenuRecipeProps {
        active,
        destructive,
        disabled,
    } = *props;
    let bits = (active as u64) | ((destructive as u64) << 1) | ((disabled as u64) << 2);
    cached_slots!(CONTEXT_MENU_CACHE, ContextMenuRecipeSlots, skin_key(skin, terminal, bits), {
        let mut slots = ContextMenuRecipe.resolve_slots(props);
        slots.content = core::mem::take(&mut slots.content).merge(tw!(
            "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
        ));
        slots.item = core::mem::take(&mut slots.item).merge(tw!(
            "min-h-0 py-0 px-2 border-0 rounded-none leading-none \
             focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0 focus-visible:bg-accent"
        ));
        if props.active {
            slots.item = core::mem::take(&mut slots.item).merge(tw!("bg-accent border-0"));
            if !props.destructive {
                slots.item_label = core::mem::take(&mut slots.item_label)
                    .merge(tw!("text-accent-foreground"));
            }
        }
        slots
    })
}
