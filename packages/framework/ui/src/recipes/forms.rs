//! Compile-time multi-part `recipe!` definitions for input and feedback controls
//! (`Switch`, `Checkbox`, `Slider`, `RangeSlider`, `RadioGroup`, `Progress`, `Gauge`, and
//! `PinInput`).

use nativeview_style::recipe;

recipe! {
    /// Multi-part slot recipe for [`crate::Slider`] and [`crate::RangeSlider`].
    pub struct SliderRecipe {
        slots: { root, label, value, track, rail, fill, thumb, helper, error },
        base: {
            root: "flex flex-col gap-1 w-full min-w-0",
            label: "min-w-0 text-sm font-semibold text-start text-foreground",
            value: "shrink-0 text-sm font-medium text-right text-muted-foreground",
            track: "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            rail: "rounded-full bg-border",
            fill: "rounded-full bg-primary",
            thumb: "rounded-full bg-surface border-2 border-primary shadow-xs",
            helper: "shrink-0 min-w-0 text-xs font-normal text-start text-muted-foreground",
            error: "shrink-0 min-w-0 text-xs font-medium text-start text-destructive-text",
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
    /// Multi-part slot recipe for `RadioGroup`.
    pub struct RadioGroupRecipe {
        slots: { root, label, list, option, ring, dot, option_label, helper, error },
        base: {
            root: "flex flex-col gap-1 min-w-0",
            label: "min-w-0 text-sm font-semibold text-start text-foreground",
            list: "flex flex-col gap-1 min-w-0",
            option: "flex flex-row items-center min-w-0 min-h-7 gap-2 px-1 py-0.5 rounded-sm bg-transparent cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            ring: "min-w-5 min-h-5 shrink-0 flex flex-row items-center justify-center rounded-full border hc:border-2 bg-surface border-border-strong",
            dot: "min-w-2 min-h-2 shrink-0 rounded-full bg-primary-foreground",
            option_label: "shrink min-w-0 text-base font-normal text-start text-foreground",
            helper: "min-w-0 text-xs font-normal text-start text-muted-foreground",
            error: "min-w-0 text-xs font-medium text-start text-destructive-text",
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
    /// Slot recipe for `Progress`.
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
    /// Slot recipe for `Gauge`.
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

recipe! {
    /// Multi-part slot recipe for `PinInput` (and its `OtpInput` alias).
    pub struct PinInputRecipe {
        slots: { root, label, groups, group, slot, digit, placeholder, separator, focus_ring, helper, error },
        base: {
            root: "relative flex flex-col gap-1.5 items-start min-w-0",
            label: "min-w-0 text-sm font-semibold text-start text-foreground",
            groups: "flex flex-row items-center gap-3 min-w-0 cursor-text",
            group: "relative flex flex-row items-center min-w-0",
            slot: "relative flex flex-row items-center justify-center shrink-0 select-none",
            digit: "font-semibold text-center text-foreground tabular-nums select-none",
            placeholder: "font-medium text-center text-muted-foreground tabular-nums select-none",
            separator: "shrink-0 w-3 h-0.5 rounded-full bg-border-strong",
            focus_ring: "absolute inset-0 pointer-events-none ring-2 ring-primary",
            helper: "min-w-0 text-xs font-normal text-start text-muted-foreground",
            error: "min-w-0 text-xs font-medium text-start text-destructive-text",
        },
        variants: {
            variant: crate::PinInputVariant {
                Boxes => {
                    groups: "gap-2",
                    group: "gap-2",
                    slot: "rounded-xl bg-surface border hc:border-2 border-input shadow-xs",
                    focus_ring: "rounded-xl",
                },
                GroupedPills => {
                    groups: "gap-3",
                    group: "rounded-2xl bg-muted border hc:border-2 border-border px-2 py-1 gap-0.5",
                    slot: "rounded-xl bg-transparent border-0",
                    focus_ring: "rounded-2xl",
                },
            },
            size: crate::PinInputSize {
                Sm => {
                    slot: "min-w-9 min-h-10 px-1",
                    digit: "text-base",
                    placeholder: "text-base",
                },
                Md => {
                    slot: "min-w-11 min-h-12 px-1.5",
                    digit: "text-xl",
                    placeholder: "text-xl",
                },
                Lg => {
                    slot: "min-w-12 min-h-14 px-2",
                    digit: "text-2xl",
                    placeholder: "text-2xl",
                },
            },
            invalid: bool {
                true => {
                    focus_ring: "ring-destructive",
                },
            },
            success: bool {
                true => {
                    focus_ring: "ring-success",
                },
            },
            disabled: bool {
                true => {
                    label: "opacity-60",
                    groups: "opacity-55 cursor-not-allowed",
                },
            },
        },
        compound_variants: [
            {
                when: { variant: Boxes, invalid: true },
                styles: {
                    slot: "border-destructive",
                },
            },
            {
                when: { variant: GroupedPills, invalid: true },
                styles: {
                    group: "border-destructive",
                },
            },
            {
                when: { variant: Boxes, success: true },
                styles: {
                    slot: "bg-success-subtle border-success-border",
                },
            },
            {
                when: { variant: GroupedPills, success: true },
                styles: {
                    group: "bg-success-subtle border-success-border",
                },
            },
        ],
        default_variants: {
            variant: Boxes,
            size: Md,
            invalid: false,
            success: false,
            disabled: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for `Switch`.
    pub struct SwitchRecipe {
        slots: { root, track, thumb, label },
        base: {
            root: "flex flex-row items-center min-w-0 min-h-7 gap-2 px-1 py-0.5 rounded-sm bg-transparent cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            track: "w-11 min-h-6 p-[3px] shrink-0 flex flex-row items-center justify-start rounded-full border bg-border-strong border-border-strong",
            thumb: "w-[18px] min-h-[18px] rounded-full border-2 bg-surface border-surface",
            label: "shrink min-w-0 text-base font-normal text-start text-foreground",
        },
        variants: {
            checked: bool {
                true => {
                    track: "justify-end bg-primary border-primary",
                    thumb: "bg-primary-foreground border-primary-foreground",
                },
            },
            disabled: bool {
                true => {
                    root: "cursor-not-allowed",
                    track: "opacity-50",
                    label: "opacity-50",
                },
            },
        },
        default_variants: {
            checked: false,
            disabled: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for `Checkbox`.
    pub struct CheckboxRecipe {
        slots: { root, box_el, indicator, label },
        base: {
            root: "flex flex-row items-center min-w-0 min-h-7 gap-2 px-1 py-0.5 rounded-sm bg-transparent cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            box_el: "min-w-5 min-h-5 shrink-0 flex flex-row items-center justify-center rounded-sm border hc:border-2 bg-surface border-border-strong",
            indicator: "text-sm font-bold leading-none text-center text-primary-foreground",
            label: "shrink min-w-0 text-base font-normal text-start text-foreground",
        },
        variants: {
            checked: bool {
                true => {
                    box_el: "bg-primary border-primary",
                },
            },
            indeterminate: bool {
                true => {
                    box_el: "bg-primary border-primary",
                },
            },
            disabled: bool {
                true => {
                    root: "cursor-not-allowed",
                    box_el: "opacity-50",
                    label: "opacity-50",
                },
            },
        },
        default_variants: {
            checked: false,
            indeterminate: false,
            disabled: false,
        },
    }
}

/// Concise alias for [`SwitchRecipeSlots`] used on `Switch` `slots:`.
pub type SwitchSlots = SwitchRecipeSlots;
/// Concise alias for [`CheckboxRecipeSlots`] used on `Checkbox` `slots:`.
pub type CheckboxSlots = CheckboxRecipeSlots;
/// Concise alias for [`SliderRecipeSlots`] used on [`crate::Slider`] and [`crate::RangeSlider`] `slots:`.
pub type SliderSlots = SliderRecipeSlots;
/// Concise alias for [`RadioGroupRecipeSlots`] used on `RadioGroup` `slots:`.
pub type RadioGroupSlots = RadioGroupRecipeSlots;
/// Concise alias for [`ProgressRecipeSlots`] used on `Progress` `slots:`.
pub type ProgressSlots = ProgressRecipeSlots;
/// Concise alias for [`GaugeRecipeSlots`] used on `Gauge` `slots:`.
pub type GaugeSlots = GaugeRecipeSlots;
/// Concise alias for [`PinInputRecipeSlots`] used on `PinInput` `slots:`.
pub type PinInputSlots = PinInputRecipeSlots;

recipe! {
    /// Multi-part slot recipe for `PasswordInput`.
    pub struct PasswordInputRecipe {
        slots: { root, label, frame, field, toggle, helper, error },
        base: {
            root: "flex flex-col gap-1 w-full min-w-0",
            label: "min-w-0 text-sm font-semibold text-start text-foreground",
            frame: "flex flex-row items-center gap-1 w-full min-w-0 rounded-md border hc:border-2 border-input bg-surface px-2 py-1 focus-within:ring-2 focus-within:ring-ring",
            field: "flex-1 min-w-0 min-h-8 px-1 py-1 bg-transparent text-base text-foreground border-0",
            toggle: "relative shrink-0 min-h-7 px-2 py-1 rounded-sm border border-transparent bg-transparent text-xs font-medium text-muted-foreground cursor-pointer select-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1 disabled:opacity-50 disabled:cursor-not-allowed",
            helper: "min-w-0 text-xs font-normal text-start text-muted-foreground",
            error: "min-w-0 text-xs font-medium text-start text-destructive-text",
        },
        variants: {
            invalid: bool {
                true => {
                    frame: "border-destructive focus-within:ring-destructive-text",
                },
            },
            disabled: bool {
                true => {
                    label: "opacity-60",
                    frame: "opacity-50 cursor-not-allowed",
                },
            },
            read_only: bool {
                true => {
                    frame: "bg-subtle",
                },
            },
            revealed: bool {
                true => {
                    toggle: "text-foreground",
                },
            },
        },
        default_variants: {
            invalid: false,
            disabled: false,
            read_only: false,
            revealed: false,
        },
    }
}

/// Concise alias for [`PasswordInputRecipeSlots`] used on `PasswordInput` `slots:`.
pub type PasswordInputSlots = PasswordInputRecipeSlots;
