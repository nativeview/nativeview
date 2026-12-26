//! Compile-time multi-part `recipe!` definitions for core `nativeview-ui` controls.
//!
//! All utility strings are parsed at Rust compile time (`[INV:zero-runtime-class-parsing]`),
//! preserve layout-neutral focus outlines (`[INV:ui-focus-ring-outline]`), state-invariant border
//! widths (`[INV:ui-state-invariant-border-width]`), and Forced Colors reserved borders.

use nativeview_style::recipe;

#[cfg(feature = "button")]
recipe! {
    /// Multi-part slot recipe for [`crate::Button`].
    pub struct ButtonRecipe {
        slots: { root, label, icon, spinner },
        base: {
            root: "relative flex flex-row items-center justify-center min-w-0 rounded-md border cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:opacity-50 disabled:cursor-not-allowed",
            label: "font-semibold text-center shrink min-w-0",
            icon: "shrink-0",
            spinner: "shrink-0 font-semibold text-center",
        },
        variants: {
            variant: crate::ButtonVariant {
                Primary => {
                    root: "bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80",
                    label: "text-primary-foreground",
                    icon: "text-primary-foreground",
                    spinner: "text-primary-foreground",
                },
                Destructive => {
                    root: "bg-destructive border-destructive hc:border-2 hover:bg-destructive/90 active:bg-destructive/80",
                    label: "text-destructive-foreground",
                    icon: "text-destructive-foreground",
                    spinner: "text-destructive-foreground",
                },
                Secondary => {
                    root: "bg-secondary border-border hover:bg-accent active:bg-accent/80",
                    label: "text-secondary-foreground",
                    icon: "text-secondary-foreground",
                    spinner: "text-secondary-foreground",
                },
                Outline => {
                    root: "bg-surface border-border hc:border-2 hover:bg-accent active:bg-accent/80",
                    label: "text-foreground",
                    icon: "text-foreground",
                    spinner: "text-foreground",
                },
                Ghost => {
                    root: "bg-transparent border-transparent hover:bg-accent active:bg-accent/80",
                    label: "text-foreground",
                    icon: "text-foreground",
                    spinner: "text-foreground",
                },
                Glass => {
                    root: "bg-transparent border-transparent rounded-full hover:bg-accent/35 active:bg-accent/55",
                    label: "text-foreground",
                    icon: "text-foreground",
                    spinner: "text-foreground",
                },
            },
            size: crate::ButtonSize {
                Sm => {
                    root: "min-h-8 px-2 py-1",
                    label: "text-sm",
                    spinner: "text-sm",
                },
                Md => {
                    root: "min-h-9 px-4 py-2",
                    label: "text-base",
                    spinner: "text-base",
                },
                Lg => {
                    root: "min-h-11 px-6 py-3",
                    label: "text-lg",
                    spinner: "text-lg",
                },
            },
            loading: bool {
                true => {
                    root: "opacity-50 cursor-default",
                },
            },
            disabled: bool {
                true => {
                    root: "opacity-50 cursor-not-allowed",
                },
            },
            skin: crate::Skin {
                Shadcn => {},
                Editorial => {},
                Soft => {},
            },
            terminal: bool {
                false => {},
                true => {},
            },
        },
        compound_variants: [
            {
                when: { skin: Shadcn, terminal: false },
                styles: {
                    root: "rounded-md shadow-xs",
                },
            },
            {
                when: { skin: Editorial, terminal: false },
                styles: {
                    root: "rounded-xs",
                    label: "tracking-wide",
                },
            },
            {
                when: { skin: Soft, terminal: false },
                styles: {
                    root: "rounded-full",
                },
            },
        ],
        default_variants: {
            variant: Primary,
            size: Md,
            loading: false,
            disabled: false,
            skin: Precision,
            terminal: false,
        },
    }
}

#[cfg(feature = "button")]
recipe! {
    /// Multi-part slot recipe for [`crate::IconButton`].
    pub struct IconButtonRecipe {
        slots: { root, icon, spinner },
        base: {
            root: "relative flex flex-row items-center justify-center shrink-0 p-1 rounded-md border cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:opacity-50 disabled:cursor-not-allowed",
            icon: "font-semibold text-center shrink-0",
            spinner: "shrink-0 font-semibold text-center",
        },
        variants: {
            variant: crate::ButtonVariant {
                Primary => {
                    root: "bg-primary border-primary hc:border-2 hover:bg-primary/90 active:bg-primary/80",
                    icon: "text-primary-foreground",
                    spinner: "text-primary-foreground",
                },
                Destructive => {
                    root: "bg-destructive border-destructive hc:border-2 hover:bg-destructive/90 active:bg-destructive/80",
                    icon: "text-destructive-foreground",
                    spinner: "text-destructive-foreground",
                },
                Secondary => {
                    root: "bg-secondary border-border hover:bg-accent active:bg-accent/80",
                    icon: "text-secondary-foreground",
                    spinner: "text-secondary-foreground",
                },
                Outline => {
                    root: "bg-surface border-border hc:border-2 hover:bg-accent active:bg-accent/80",
                    icon: "text-foreground",
                    spinner: "text-foreground",
                },
                Ghost => {
                    root: "bg-transparent border-transparent hover:bg-accent active:bg-accent/80",
                    icon: "text-foreground",
                    spinner: "text-foreground",
                },
                Glass => {
                    root: "bg-transparent border-transparent hc:border-2 hc:border-border rounded-full hover:bg-accent/35 active:bg-accent/55",
                    icon: "text-foreground",
                    spinner: "text-foreground",
                },
            },
            size: crate::ButtonSize {
                Sm => {
                    root: "min-w-7 min-h-7",
                    icon: "text-sm",
                    spinner: "text-sm",
                },
                Md => {
                    root: "min-w-9 min-h-9",
                    icon: "text-base",
                    spinner: "text-base",
                },
                Lg => {
                    root: "min-w-11 min-h-11",
                    icon: "text-lg",
                    spinner: "text-lg",
                },
            },
            loading: bool {
                true => {
                    root: "opacity-50 cursor-default",
                },
            },
            disabled: bool {
                true => {
                    root: "opacity-50 cursor-not-allowed",
                },
            },
            skin: crate::Skin {
                Shadcn => {},
                Editorial => {},
                Soft => {},
            },
            terminal: bool {
                false => {},
                true => {},
            },
        },
        compound_variants: [
            {
                when: { skin: Shadcn, terminal: false },
                styles: {
                    root: "rounded-md shadow-xs",
                },
            },
            {
                when: { skin: Editorial, terminal: false },
                styles: {
                    root: "rounded-xs",
                },
            },
            {
                when: { skin: Soft, terminal: false },
                styles: {
                    root: "rounded-full",
                },
            },
        ],
        default_variants: {
            variant: Ghost,
            size: Md,
            loading: false,
            disabled: false,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Badge`].
    pub struct BadgeRecipe {
        slots: { root, label },
        base: {
            root: "flex flex-row items-center justify-center max-w-full min-w-0 px-2 py-1 border rounded-full",
            label: "shrink min-w-0 text-xs font-semibold text-center",
        },
        variants: {
            variant: crate::BadgeVariant {
                Neutral => {
                    root: "bg-subtle border-border",
                    label: "text-muted-foreground",
                },
                Accent => {
                    root: "bg-primary border-primary",
                    label: "text-primary-foreground",
                },
                Success => {
                    root: "bg-success border-success",
                    label: "text-success-foreground",
                },
                Warning => {
                    root: "bg-warning border-warning",
                    label: "text-warning-foreground",
                },
                Danger => {
                    root: "bg-destructive border-destructive",
                    label: "text-destructive-foreground",
                },
                Hairline => {
                    root: "bg-subtle border-border rounded-sm",
                    label: "text-muted-foreground font-medium tracking-[0.8px]",
                },
            },
            subtle: bool {
                true => {
                    root: "rounded-sm border-border",
                    label: "font-medium tracking-[0.8px]",
                },
            },
            skin: crate::Skin {
                Editorial => {},
            },
            terminal: bool {
                true => {
                    root: "py-0 border-0 rounded-none px-1",
                },
            },
        },
        compound_variants: [
            {
                when: { variant: Accent, subtle: true },
                styles: {
                    root: "bg-accent border-border",
                    label: "text-accent-foreground",
                },
            },
            {
                when: { variant: Success, subtle: true },
                styles: {
                    root: "bg-success-subtle border-border",
                    label: "text-success-text",
                },
            },
            {
                when: { variant: Warning, subtle: true },
                styles: {
                    root: "bg-warning-subtle border-border",
                    label: "text-warning-text",
                },
            },
            {
                when: { variant: Danger, subtle: true },
                styles: {
                    root: "bg-destructive-subtle border-border",
                    label: "text-destructive-text",
                },
            },
            {
                when: { skin: Editorial, terminal: false },
                styles: {
                    root: "rounded-xs",
                },
            },
        ],
        default_variants: {
            variant: Neutral,
            subtle: false,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Card`] and its compound subcomponents
    /// ([`crate::CardHeader`], [`crate::CardTitle`], [`crate::CardDescription`],
    /// [`crate::CardContent`], [`crate::CardFooter`]).
    pub struct CardRecipe {
        slots: { root, header, title, description, content, footer },
        base: {
            root: "flex flex-col max-w-full min-w-0 break-words p-4 gap-2 rounded-lg",
            header: "flex flex-col gap-1 min-w-0",
            title: "text-lg font-semibold leading-none text-card-foreground",
            description: "text-sm text-muted-foreground",
            content: "flex flex-col gap-2 min-w-0",
            footer: "flex flex-row items-center gap-2 min-w-0 pt-2",
        },
        variants: {
            variant: crate::CardVariant {
                Elevated => {
                    root: "bg-card text-card-foreground border hc:border-2 border-border shadow-xs",
                },
                Outlined => {
                    root: "bg-surface text-surface-foreground border hc:border-2 border-border shadow-none",
                },
                Subtle => {
                    root: "bg-subtle text-subtle-foreground border-0 hc:border border-transparent hc:border-border shadow-none",
                },
            },
            skin: crate::Skin {
                Shadcn => {},
                Editorial => {},
                Soft => {},
            },
            terminal: bool {
                false => {},
                true => {},
            },
        },
        compound_variants: [
            {
                when: { skin: Shadcn, terminal: false },
                styles: {
                    root: "rounded-lg shadow-xs",
                },
            },
            {
                when: { skin: Editorial, terminal: false },
                styles: {
                    root: "rounded-sm",
                },
            },
            {
                when: { skin: Soft, terminal: false },
                styles: {
                    root: "rounded-2xl p-5",
                },
            },
        ],
        default_variants: {
            variant: Elevated,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for `Input`.
    pub struct InputRecipe {
        slots: { root, label, field, helper, error },
        base: {
            root: "flex flex-col gap-1 w-full min-w-0",
            label: "min-w-0 text-sm font-semibold text-start text-foreground",
            field: "w-full min-w-0 min-h-9 px-3 py-2 rounded-md border hc:border-2 border-input bg-surface text-foreground text-base font-normal text-start cursor-text hover:border-ring focus:ring-2 focus:ring-ring focus:ring-offset-2 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:opacity-55 disabled:cursor-not-allowed",
            helper: "min-w-0 text-xs font-normal text-start text-muted-foreground",
            error: "min-w-0 text-xs font-medium text-start text-destructive-text",
        },
        variants: {
            invalid: bool {
                true => {
                    field: "border-destructive-text hover:border-destructive-text focus:ring-destructive-text focus-visible:ring-destructive-text",
                },
            },
            disabled: bool {
                true => {
                    label: "opacity-60",
                    field: "bg-subtle opacity-55 cursor-not-allowed",
                },
            },
            read_only: bool {
                true => {
                    field: "bg-subtle",
                },
            },
            multiline: bool {
                true => {
                    field: "min-h-22",
                },
            },
            skin: crate::Skin {
                Soft => {},
            },
            terminal: bool {
                true => {
                    root: "gap-0",
                    field: "min-h-0 py-0 px-2 border hc:border rounded-none leading-none focus:ring-1 focus:ring-inset focus:ring-offset-0 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0",
                },
            },
        },
        compound_variants: [
            {
                when: { terminal: true, multiline: true },
                styles: {
                    field: "min-h-12",
                },
            },
            {
                when: { skin: Soft, terminal: false },
                styles: {
                    field: "rounded-xl",
                },
            },
        ],
        default_variants: {
            invalid: false,
            disabled: false,
            read_only: false,
            multiline: false,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for `Dialog`.
    pub struct DialogRecipe {
        slots: { root, trigger, header, title, description, content, footer, close },
        base: {
            root: "flex flex-col max-w-[520px] max-h-[90%] min-w-[260px] overflow-y-auto break-words p-6 gap-3 rounded-lg bg-popover text-popover-foreground border hc:border-2 border-border shadow-lg",
            trigger: "shrink-0 min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-center rounded-md bg-surface border border-border text-foreground text-base font-medium cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            header: "flex flex-col gap-1 min-w-0",
            title: "min-w-0 break-words text-lg font-bold text-start text-foreground",
            description: "min-w-0 break-words text-sm font-normal text-start text-muted-foreground",
            content: "flex flex-col gap-3 min-w-0",
            footer: "flex flex-row items-center justify-end gap-2 min-w-0 pt-2",
            close: "shrink-0 min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-center rounded-md bg-surface border border-border text-foreground text-base font-medium cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
        },
        variants: {
            compact: bool {
                true => {
                    root: "min-w-0 w-[92%]",
                },
            },
        },
        default_variants: {
            compact: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for `TabsRoot`, `TabList`, `TabTrigger`, and `TabPanel`.
    pub struct TabsRecipe {
        slots: { root, list, trigger, trigger_label, panel },
        base: {
            root: "flex flex-col gap-2 w-full",
            list: "flex flex-row flex-wrap w-full min-w-0 gap-1 p-1 rounded-md bg-subtle border border-border",
            trigger: "flex flex-row items-center justify-center min-w-0 min-h-8 px-3 py-2 rounded-sm border border-transparent bg-transparent cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            trigger_label: "shrink min-w-0 text-sm font-medium text-center text-muted-foreground",
            panel: "flex flex-col w-full min-w-0 p-3 gap-2 rounded-md bg-surface text-surface-foreground border border-border",
        },
        variants: {
            selected: bool {
                true => {
                    trigger: "bg-surface border-primary",
                    trigger_label: "font-semibold text-accent-foreground",
                },
            },
            disabled: bool {
                true => {
                    trigger: "opacity-45 cursor-not-allowed",
                },
            },
            vertical: bool {
                true => {
                    root: "flex-row",
                    list: "flex-col flex-nowrap w-auto",
                },
            },
            glass: bool {
                true => {
                    list: "bg-transparent border-transparent rounded-full",
                    trigger_label: "text-foreground",
                },
            },
        },
        default_variants: {
            selected: false,
            disabled: false,
            vertical: false,
            glass: false,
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

/// Concise alias for [`ButtonRecipeSlots`] used on [`crate::Button`] `slots:`.
#[cfg(feature = "button")]
pub type ButtonSlots = ButtonRecipeSlots;
/// Concise alias for [`IconButtonRecipeSlots`] used on [`crate::IconButton`] `slots:`.
#[cfg(feature = "button")]
pub type IconButtonSlots = IconButtonRecipeSlots;
/// Concise alias for [`BadgeRecipeSlots`] used on [`crate::Badge`] `slots:`.
pub type BadgeSlots = BadgeRecipeSlots;
/// Concise alias for [`CardRecipeSlots`] used on [`crate::Card`] `slots:`.
pub type CardSlots = CardRecipeSlots;
/// Concise alias for [`InputRecipeSlots`] used on `Input` `slots:`.
pub type InputSlots = InputRecipeSlots;
/// Concise alias for [`DialogRecipeSlots`] used on `Dialog` `slots:`.
pub type DialogSlots = DialogRecipeSlots;
/// Concise alias for [`TabsRecipeSlots`] used on `TabsRoot` `slots:`.
pub type TabsSlots = TabsRecipeSlots;
/// Concise alias for [`SwitchRecipeSlots`] used on `Switch` `slots:`.
pub type SwitchSlots = SwitchRecipeSlots;
/// Concise alias for [`CheckboxRecipeSlots`] used on `Checkbox` `slots:`.
pub type CheckboxSlots = CheckboxRecipeSlots;
