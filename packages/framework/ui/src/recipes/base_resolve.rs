//! Per-widget base recipe resolution applying [`PlatformLook::Terminal`] and [`StylePreset`]
//! adjustments on demand.
//!
//! Each function lives at the widget's resolution boundary so apps that never mount a widget (or
//! extend its recipe) allow LLVM LTO to dead-code-eliminate both the default recipe and any
//! look/preset overrides for that widget.

use nativeview_style::{tw, SlotRecipe};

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
use super::theme::RecipeBase;

#[cfg(feature = "button")]
pub(crate) fn button(base: RecipeBase, props: &ButtonRecipeProps) -> ButtonRecipeSlots {
    let mut slots = ButtonRecipe.resolve_slots(props);
    match base {
        RecipeBase::Shadcn => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-md shadow-xs"));
        }
        RecipeBase::Editorial => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xs"));
            slots.label = core::mem::take(&mut slots.label).merge(tw!("tracking-wide"));
        }
        RecipeBase::Soft => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-full"));
        }
        RecipeBase::Default | RecipeBase::Terminal => {}
    }
    slots
}

pub(crate) fn badge(base: RecipeBase, props: &BadgeRecipeProps) -> BadgeRecipeSlots {
    let mut slots = BadgeRecipe.resolve_slots(props);
    match base {
        RecipeBase::Terminal => {
            slots.root =
                core::mem::take(&mut slots.root).merge(tw!("py-0 border-0 rounded-none px-1"));
        }
        RecipeBase::Editorial => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-xs"));
        }
        RecipeBase::Default | RecipeBase::Shadcn | RecipeBase::Soft => {}
    }
    slots
}

pub(crate) fn card(base: RecipeBase, props: &CardRecipeProps) -> CardRecipeSlots {
    let mut slots = CardRecipe.resolve_slots(props);
    match base {
        RecipeBase::Shadcn => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-lg shadow-xs"));
        }
        RecipeBase::Editorial => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-sm"));
        }
        RecipeBase::Soft => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("rounded-2xl p-5"));
        }
        RecipeBase::Default | RecipeBase::Terminal => {}
    }
    slots
}

pub(crate) fn input(base: RecipeBase, props: &InputRecipeProps) -> InputRecipeSlots {
    let mut slots = InputRecipe.resolve_slots(props);
    match base {
        RecipeBase::Terminal => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.field = core::mem::take(&mut slots.field).merge(tw!(
                "min-h-0 py-0 px-2 border hc:border rounded-none leading-none \
                 focus:ring-1 focus:-outline-offset-1 focus-visible:ring-1 focus-visible:-outline-offset-1"
            ));
            if props.multiline {
                slots.field = core::mem::take(&mut slots.field).merge(tw!("min-h-12"));
            }
        }
        RecipeBase::Soft => {
            slots.field = core::mem::take(&mut slots.field).merge(tw!("rounded-xl"));
        }
        RecipeBase::Default | RecipeBase::Shadcn | RecipeBase::Editorial => {}
    }
    slots
}

#[cfg(feature = "overlays")]
pub(crate) fn select(base: RecipeBase, props: &SelectRecipeProps) -> SelectRecipeSlots {
    let mut slots = SelectRecipe.resolve_slots(props);
    match base {
        RecipeBase::Terminal => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!(
                "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
                 focus-visible:ring-1 focus-visible:-outline-offset-1 focus-visible:bg-accent"
            ));
            slots.value = core::mem::take(&mut slots.value).merge(tw!("leading-none"));
            slots.option_label = core::mem::take(&mut slots.option_label).merge(tw!("leading-none"));
            if props.open {
                slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("bg-accent"));
            }
            // `border` (1pt) + `px-[7px] py-[15px]` aligns the interior exactly to 1 column × 1 row
            // inside the 8×16 terminal box border with zero wasted blank rows or clipped options.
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
        }
        RecipeBase::Soft => {
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("rounded-xl"));
            slots.popover = core::mem::take(&mut slots.popover).merge(tw!("rounded-xl"));
        }
        RecipeBase::Default | RecipeBase::Shadcn | RecipeBase::Editorial => {}
    }
    slots
}

#[cfg(feature = "overlays")]
pub(crate) fn popover(base: RecipeBase, props: &PopoverRecipeProps) -> PopoverRecipeSlots {
    let mut slots = PopoverRecipe.resolve_slots(props);
    match base {
        RecipeBase::Soft => {
            slots.content = core::mem::take(&mut slots.content).merge(tw!("rounded-xl"));
        }
        RecipeBase::Default
        | RecipeBase::Terminal
        | RecipeBase::Shadcn
        | RecipeBase::Editorial => {}
    }
    slots
}

#[cfg(feature = "overlays")]
pub(crate) fn combobox(base: RecipeBase, props: &ComboboxRecipeProps) -> ComboboxRecipeSlots {
    let mut slots = ComboboxRecipe.resolve_slots(props);
    match base {
        RecipeBase::Terminal => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.input = core::mem::take(&mut slots.input).merge(tw!(
                "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
                 focus:ring-1 focus:-outline-offset-1 focus-visible:ring-1 focus-visible:-outline-offset-1"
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
        }
        RecipeBase::Default | RecipeBase::Shadcn | RecipeBase::Editorial | RecipeBase::Soft => {}
    }
    slots
}

#[cfg(feature = "overlays")]
pub(crate) fn dropdown_menu(
    base: RecipeBase,
    props: &DropdownMenuRecipeProps,
) -> DropdownMenuRecipeSlots {
    let mut slots = DropdownMenuRecipe.resolve_slots(props);
    match base {
        RecipeBase::Terminal => {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("gap-0"));
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!(
                "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none \
                 focus-visible:ring-1 focus-visible:-outline-offset-1 focus-visible:bg-accent"
            ));
            if props.open {
                slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("bg-accent"));
            }
            slots.content = core::mem::take(&mut slots.content).merge(tw!(
                "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
            ));
            slots.item = core::mem::take(&mut slots.item).merge(tw!(
                "min-h-0 py-0 px-2 border-0 rounded-none leading-none \
                 focus-visible:ring-1 focus-visible:-outline-offset-1 focus-visible:bg-accent"
            ));
            if props.active {
                slots.item = core::mem::take(&mut slots.item).merge(tw!("bg-accent border-0"));
                if !props.destructive {
                    slots.item_label = core::mem::take(&mut slots.item_label)
                        .merge(tw!("text-accent-foreground"));
                }
            }
        }
        RecipeBase::Default | RecipeBase::Shadcn | RecipeBase::Editorial | RecipeBase::Soft => {}
    }
    slots
}

#[cfg(feature = "overlays")]
pub(crate) fn context_menu(
    base: RecipeBase,
    props: &ContextMenuRecipeProps,
) -> ContextMenuRecipeSlots {
    let mut slots = ContextMenuRecipe.resolve_slots(props);
    match base {
        RecipeBase::Terminal => {
            slots.content = core::mem::take(&mut slots.content).merge(tw!(
                "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none"
            ));
            slots.item = core::mem::take(&mut slots.item).merge(tw!(
                "min-h-0 py-0 px-2 border-0 rounded-none leading-none \
                 focus-visible:ring-1 focus-visible:-outline-offset-1 focus-visible:bg-accent"
            ));
            if props.active {
                slots.item = core::mem::take(&mut slots.item).merge(tw!("bg-accent border-0"));
                if !props.destructive {
                    slots.item_label = core::mem::take(&mut slots.item_label)
                        .merge(tw!("text-accent-foreground"));
                }
            }
        }
        RecipeBase::Default | RecipeBase::Shadcn | RecipeBase::Editorial | RecipeBase::Soft => {}
    }
    slots
}
