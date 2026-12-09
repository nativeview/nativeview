//! Compile-time multi-part `recipe!` definitions for input and feedback controls
//! (`Slider`, `RangeSlider`, `RadioGroup`, `Progress`, and `Gauge`).

use nativeview_style::recipe;

recipe! {
    /// Multi-part slot recipe for [`crate::Slider`] and [`crate::RangeSlider`].
    pub struct SliderRecipe {
        slots: { root, label, value, track, rail, fill, thumb, helper, error },
        base: {
            root: "flex flex-col gap-1 w-full min-w-0",
            label: "min-w-0 text-sm font-semibold text-left text-foreground",
            value: "shrink-0 text-sm font-medium text-right text-muted-foreground",
            track: "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            rail: "rounded-full bg-border",
            fill: "rounded-full bg-primary",
            thumb: "rounded-full bg-surface border-2 border-primary shadow-xs",
            helper: "shrink-0 min-w-0 text-xs font-normal text-left text-muted-foreground",
            error: "shrink-0 min-w-0 text-xs font-medium text-left text-destructive-text",
        },
        variants: {
            vertical: bool {
                true => {
                    root: "items-center w-auto",
                },
            },
            disabled: bool {
                true => {
                    label: "opacity-60",
                    value: "opacity-60",
                    track: "opacity-50 cursor-not-allowed",
                },
            },
        },
        default_variants: {
            vertical: false,
            disabled: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::RadioGroup`].
    pub struct RadioGroupRecipe {
        slots: { root, label, list, option, ring, dot, option_label, helper, error },
        base: {
            root: "flex flex-col gap-1 min-w-0",
            label: "min-w-0 text-sm font-semibold text-left text-foreground",
            list: "flex flex-col gap-1 min-w-0",
            option: "flex flex-row items-center min-w-0 min-h-7 gap-2 px-1 py-0.5 rounded-sm bg-transparent cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            ring: "min-w-5 min-h-5 shrink-0 flex flex-row items-center justify-center rounded-full border hc:border-2 bg-surface border-border-strong",
            dot: "min-w-2 min-h-2 shrink-0 rounded-full bg-primary-foreground",
            option_label: "shrink min-w-0 text-base font-normal text-left text-foreground",
            helper: "min-w-0 text-xs font-normal text-left text-muted-foreground",
            error: "min-w-0 text-xs font-medium text-left text-destructive-text",
        },
        variants: {
            horizontal: bool {
                true => {
                    list: "flex-row flex-wrap items-center gap-3",
                },
            },
            checked: bool {
                true => {
                    ring: "bg-primary border-primary",
                },
            },
            disabled: bool {
                true => {
                    label: "opacity-60",
                    option: "opacity-50 cursor-not-allowed",
                },
            },
        },
        default_variants: {
            horizontal: false,
            checked: false,
            disabled: false,
        },
    }
}

recipe! {
    /// Slot recipe for [`crate::Progress`].
    pub struct ProgressRecipe {
        slots: { root },
        base: {
            root: "w-full min-w-0 text-primary",
        },
        variants: {
            indeterminate: bool {
                true => {
                    root: "opacity-90",
                },
            },
        },
        default_variants: {
            indeterminate: false,
        },
    }
}

recipe! {
    /// Slot recipe for [`crate::Gauge`].
    pub struct GaugeRecipe {
        slots: { root },
        base: {
            root: "w-full min-w-0 min-h-3 text-foreground",
        },
        variants: {
            circular: bool {
                true => {
                    root: "w-auto min-w-11 min-h-11 shrink-0",
                },
            },
        },
        default_variants: {
            circular: false,
        },
    }
}

/// Concise alias for [`SliderRecipeSlots`] used on [`crate::Slider`] and [`crate::RangeSlider`] `slots:`.
pub type SliderSlots = SliderRecipeSlots;
/// Concise alias for [`RadioGroupRecipeSlots`] used on [`crate::RadioGroup`] `slots:`.
pub type RadioGroupSlots = RadioGroupRecipeSlots;
/// Concise alias for [`ProgressRecipeSlots`] used on [`crate::Progress`] `slots:`.
pub type ProgressSlots = ProgressRecipeSlots;
/// Concise alias for [`GaugeRecipeSlots`] used on [`crate::Gauge`] `slots:`.
pub type GaugeSlots = GaugeRecipeSlots;
