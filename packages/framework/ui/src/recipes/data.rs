//! Compile-time multi-part `recipe!` definitions for disclosure, data, date, and divider controls
//! (`Accordion` / `Disclosure`, `Collapsible`, `Table`, `DatePicker`, and `Separator`).

use nativeview_style::recipe;

recipe! {
    /// Multi-part slot recipe for `Accordion` and `Disclosure`.
    pub struct AccordionRecipe {
        slots: { root, item, trigger, trigger_label, chevron, content, body_text },
        base: {
            root: "flex flex-col gap-1 w-full",
            item: "flex flex-col w-full min-w-0 p-1 rounded-lg bg-surface border hc:border-2 border-border",
            trigger: "flex flex-row min-w-0 min-h-9 gap-2 items-center justify-between px-3 py-2 rounded-md border border-transparent bg-transparent cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            trigger_label: "shrink min-w-0 text-base font-semibold text-start text-foreground",
            chevron: "shrink-0 text-xs font-semibold text-center text-muted-foreground",
            content: "flex flex-col px-3 py-2 gap-1",
            body_text: "min-w-0 text-sm font-normal text-start text-muted-foreground",
        },
        variants: {
            disabled: bool {
                true => {
                    item: "opacity-55",
                    trigger: "cursor-not-allowed",
                },
            },
        },
        default_variants: {
            disabled: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Collapsible`].
    pub struct CollapsibleRecipe {
        slots: { root, trigger, trigger_inner, chevron, content },
        base: {
            root: "flex flex-col w-full min-w-0",
            trigger: "flex flex-row w-full min-h-9 px-2 py-1 gap-2 items-center justify-between rounded-sm bg-surface cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            trigger_inner: "flex flex-row flex-1 shrink min-w-0 items-center",
            chevron: "shrink-0 text-xs font-semibold text-center text-muted-foreground",
            content: "flex flex-col p-2 gap-1",
        },
        variants: {
            disabled: bool {
                true => {
                    trigger: "opacity-50 cursor-not-allowed",
                },
            },
        },
        default_variants: {
            disabled: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Table`] and its compound sections/rows/cells.
    pub struct TableRecipe {
        slots: { wrapper, table, caption, head, body, foot, row, header_cell, cell },
        base: {
            wrapper: "w-full min-w-0 rounded-md bg-surface border hc:border-2 border-border",
            table: "w-full",
            caption: "px-3 py-2 bg-subtle text-muted-foreground text-xs font-medium text-start",
            head: "bg-subtle",
            body: "min-w-0",
            foot: "bg-subtle font-semibold",
            row: "flex flex-row border border-transparent",
            header_cell: "px-3 py-2 text-sm font-semibold text-foreground",
            cell: "px-3 py-2 text-sm font-normal text-foreground",
        },
        variants: {
            dense: bool {
                true => {
                    caption: "py-1",
                    header_cell: "px-2.5 py-1",
                    cell: "px-2.5 py-1",
                },
            },
            striped: bool {
                true => {
                    row: "bg-background",
                },
            },
            selected: bool {
                true => {
                    row: "bg-accent",
                },
            },
            interactive: bool {
                true => {
                    row: "cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring",
                },
            },
        },
        default_variants: {
            dense: false,
            striped: false,
            selected: false,
            interactive: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for `DatePicker` and `DateRangePicker`.
    pub struct DatePickerRecipe {
        slots: { root, label, trigger, value, dialog },
        base: {
            root: "flex flex-col gap-1 w-full min-w-0",
            label: "min-w-0 text-sm font-semibold text-start text-foreground",
            trigger: "w-full min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-between gap-2 rounded-md border hc:border-2 border-input bg-surface cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            value: "shrink min-w-0 break-words text-base font-normal text-start text-foreground",
            dialog: "flex flex-col p-3 gap-2 rounded-lg bg-popover text-popover-foreground border hc:border-2 border-border shadow-md",
        },
        variants: {
            open: bool {
                true => {
                    trigger: "border-ring",
                },
            },
            disabled: bool {
                true => {
                    label: "opacity-60",
                    trigger: "bg-subtle opacity-55 cursor-not-allowed",
                },
            },
        },
        default_variants: {
            open: false,
            disabled: false,
        },
    }
}

recipe! {
    /// Slot recipe for [`crate::Separator`].
    pub struct SeparatorRecipe {
        slots: { root },
        base: {
            root: "w-full h-[1px] bg-border",
        },
        variants: {
            vertical: bool {
                true => {
                    root: "w-[1px] h-auto self-stretch",
                },
            },
        },
        default_variants: {
            vertical: false,
        },
    }
}

/// Concise alias for [`AccordionRecipeSlots`] used on `Accordion` and `Disclosure` `slots:`.
pub type AccordionSlots = AccordionRecipeSlots;
/// Concise alias for [`CollapsibleRecipeSlots`] used on [`crate::Collapsible`] `slots:`.
pub type CollapsibleSlots = CollapsibleRecipeSlots;
/// Concise alias for [`TableRecipeSlots`] used on [`crate::Table`] `slots:`.
pub type TableSlots = TableRecipeSlots;
/// Concise alias for [`DatePickerRecipeSlots`] used on `DatePicker` and `DateRangePicker` `slots:`.
pub type DatePickerSlots = DatePickerRecipeSlots;
/// Concise alias for [`SeparatorRecipeSlots`] used on [`crate::Separator`] `slots:`.
pub type SeparatorSlots = SeparatorRecipeSlots;

#[cfg(test)]
mod tests {
    use nativeview_style::{SlotRecipe, StyleEnv};

    use super::{AccordionRecipe, AccordionRecipeProps};
    use crate::theme::{PlatformLook, Polarity, Radius, Skin, Theme};

    #[test]
    fn accordion_item_and_trigger_radii_are_concentric() {
        let slots = AccordionRecipe.resolve_slots(&AccordionRecipeProps::default());
        let env = StyleEnv::default();

        for (label, theme, tol) in [
            ("precision", Theme::LIGHT, 0.0),
            (
                "apple",
                Theme::LIGHT.with_platform_look(PlatformLook::Apple),
                0.0,
            ),
            (
                "fluent",
                Theme::LIGHT.with_platform_look(PlatformLook::Fluent),
                0.0,
            ),
            (
                "material",
                Theme::LIGHT.with_platform_look(PlatformLook::Material),
                0.0,
            ),
            (
                "adwaita",
                Theme::LIGHT.with_platform_look(PlatformLook::Adwaita),
                0.0,
            ),
            ("soft", Theme::preset(Polarity::Light, Skin::Soft), 0.5),
            (
                "terminal",
                Theme::DARK.with_platform_look(PlatformLook::Terminal),
                0.0,
            ),
        ] {
            let tv = theme.to_theme_values();
            let item = slots.item.resolve(&tv, &env);
            let trigger = slots.trigger.resolve(&tv, &env);
            let expected = Radius::inner(item.style().border_radius, item.layout().padding.top);
            assert!(
                (trigger.style().border_radius - expected).abs() <= tol,
                "{label}: trigger radius {} != expected concentric {} (outer={}, pad={})",
                trigger.style().border_radius,
                expected,
                item.style().border_radius,
                item.layout().padding.top,
            );
        }
    }
}
