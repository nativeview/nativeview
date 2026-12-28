//! Compile-time multi-part `recipe!` definitions for feedback, confirmation, and toggle controls
//! (`Skeleton`, `Spinner`, `EmptyState`, `AlertDialog`, `Toggle`/`ToggleGroup`, and
//! `HoldToConfirm`).

use nativeview_style::recipe;

recipe! {
    /// Multi-part slot recipe for [`crate::Skeleton`].
    pub struct SkeletonRecipe {
        slots: { root, line },
        base: {
            root: "flex flex-col gap-2 min-w-0",
            line: "w-full min-h-4 bg-muted border border-transparent",
        },
        variants: {
            variant: crate::SkeletonVariant {
                Rect => {
                    line: "min-h-11 rounded-md",
                },
                Text => {
                    line: "min-h-4 rounded-sm",
                },
                Circle => {
                    root: "w-auto shrink-0",
                    line: "w-auto min-w-10 min-h-10 rounded-full",
                },
            },
            animated: bool {
                true => {
                    line: "animate-pulse motion-reduce:animate-none",
                },
                false => {
                    line: "animate-none",
                },
            },
        },
        default_variants: {
            variant: Rect,
            animated: true,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Spinner`].
    pub struct SpinnerRecipe {
        slots: { root, ring, label },
        base: {
            root: "flex flex-row items-center justify-center gap-2 shrink-0",
            ring: "shrink-0 rounded-full border-2 border-border border-t-primary",
            label: "text-sm font-medium text-muted-foreground",
        },
        variants: {
            size: crate::SpinnerSize {
                Sm => {
                    ring: "min-w-4 min-h-4",
                    label: "text-xs",
                },
                Md => {
                    ring: "min-w-5 min-h-5",
                    label: "text-sm",
                },
                Lg => {
                    ring: "min-w-7 min-h-7",
                    label: "text-base",
                },
            },
            reduced_motion: bool {
                false => {
                    ring: "animate-spin motion-reduce:animate-none",
                },
                true => {
                    ring: "animate-none border-primary opacity-80",
                },
            },
        },
        default_variants: {
            size: Md,
            reduced_motion: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::EmptyState`].
    pub struct EmptyStateRecipe {
        slots: { root, icon, title, description, actions },
        base: {
            root: "flex flex-col items-center justify-center w-full min-w-0 p-6 gap-3 rounded-lg bg-transparent text-center",
            icon: "flex flex-row items-center justify-center min-w-11 min-h-11 rounded-full bg-subtle border border-border text-muted-foreground shrink-0",
            title: "min-w-0 break-words text-lg font-semibold text-center text-foreground",
            description: "min-w-0 max-w-[420px] break-words text-sm font-normal text-center text-muted-foreground",
            actions: "flex flex-row flex-wrap items-center justify-center gap-2 pt-2",
        },
        variants: {
            compact: bool {
                true => {
                    root: "p-4 gap-2",
                    icon: "min-w-9 min-h-9",
                    title: "text-base",
                },
            },
            bordered: bool {
                true => {
                    root: "bg-surface border hc:border-2 border-border",
                },
            },
        },
        default_variants: {
            compact: false,
            bordered: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::AlertDialog`].
    pub struct AlertDialogRecipe {
        slots: { root, header, title, description, content, footer },
        base: {
            root: "flex flex-col max-w-[480px] max-h-[90%] min-w-[260px] overflow-y-auto break-words p-6 gap-3 rounded-lg bg-popover text-popover-foreground border hc:border-2 border-border shadow-lg",
            header: "flex flex-col gap-1 min-w-0",
            title: "min-w-0 break-words text-lg font-bold text-start text-foreground",
            description: "min-w-0 break-words text-sm font-normal text-start text-muted-foreground",
            content: "flex flex-col gap-2 min-w-0",
            footer: "flex flex-row flex-wrap items-center justify-end gap-2 min-w-0 pt-2",
        },
        variants: {
            compact: bool {
                true => {
                    root: "min-w-0 w-[92%]",
                },
            },
            destructive: bool {
                true => {
                    root: "border-destructive",
                },
            },
        },
        default_variants: {
            compact: false,
            destructive: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe shared by [`crate::Toggle`], [`crate::ToggleGroup`], and
    /// [`crate::ToggleGroupItem`].
    pub struct ToggleRecipe {
        slots: { root, group, label },
        base: {
            root: "relative flex flex-row items-center justify-center gap-1.5 min-w-0 rounded-md border hc:border-2 cursor-pointer select-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:opacity-50 disabled:cursor-not-allowed",
            group: "flex flex-row flex-wrap items-center gap-1 p-1 rounded-lg bg-subtle border border-border",
            label: "font-medium text-center shrink min-w-0",
        },
        variants: {
            variant: crate::ToggleVariant {
                Default => {
                    root: "bg-transparent border-transparent hover:bg-accent active:bg-accent/80",
                    label: "text-foreground",
                },
                Outline => {
                    root: "bg-surface border-border hover:bg-accent active:bg-accent/80",
                    label: "text-foreground",
                },
            },
            size: crate::ToggleSize {
                Sm => {
                    root: "min-h-8 px-2 py-1",
                    label: "text-sm",
                },
                Md => {
                    root: "min-h-9 px-3 py-1.5",
                    label: "text-sm",
                },
                Lg => {
                    root: "min-h-11 px-4 py-2",
                    label: "text-base",
                },
            },
            pressed: bool {
                true => {
                    root: "bg-primary border-primary hover:bg-primary/90 active:bg-primary/80",
                    label: "text-primary-foreground font-semibold",
                },
            },
            disabled: bool {
                true => {
                    root: "opacity-50 cursor-not-allowed",
                },
            },
            vertical: bool {
                true => {
                    group: "flex-col items-stretch",
                },
            },
        },
        default_variants: {
            variant: Default,
            size: Md,
            pressed: false,
            disabled: false,
            vertical: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::HoldToConfirm`].
    pub struct HoldToConfirmRecipe {
        slots: { root, fill, label },
        base: {
            root: "relative overflow-hidden flex flex-row items-center justify-center min-w-0 rounded-md border hc:border-2 cursor-pointer select-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:opacity-50 disabled:cursor-not-allowed",
            fill: "absolute pointer-events-none border-e-2 border-e-transparent",
            label: "relative font-semibold text-center shrink min-w-0",
        },
        variants: {
            variant: crate::HoldToConfirmVariant {
                Destructive => {
                    root: "bg-surface border-destructive hover:bg-accent",
                    fill: "bg-destructive",
                    label: "text-destructive-text",
                },
                Primary => {
                    root: "bg-surface border-primary hover:bg-accent",
                    fill: "bg-primary",
                    label: "text-primary",
                },
                Secondary => {
                    root: "bg-secondary border-border hover:bg-accent",
                    fill: "bg-primary",
                    label: "text-secondary-foreground",
                },
                Outline => {
                    root: "bg-surface border-border hover:bg-accent",
                    fill: "bg-primary",
                    label: "text-foreground",
                },
            },
            size: crate::HoldToConfirmSize {
                Sm => {
                    root: "min-h-8 px-3 py-1",
                    label: "text-sm",
                },
                Md => {
                    root: "min-h-9 px-4 py-2",
                    label: "text-base",
                },
                Lg => {
                    root: "min-h-11 px-6 py-3",
                    label: "text-lg",
                },
            },
            holding: bool {
                true => {},
            },
            confirmed: bool {
                true => {
                    label: "text-primary-foreground",
                },
            },
            disabled: bool {
                true => {
                    root: "opacity-50 cursor-not-allowed",
                },
            },
        },
        compound_variants: [
            {
                when: { variant: Destructive, confirmed: true },
                styles: {
                    root: "bg-destructive border-destructive",
                    label: "text-destructive-foreground",
                },
            },
            {
                when: { variant: Primary, confirmed: true },
                styles: {
                    root: "bg-primary border-primary",
                    label: "text-primary-foreground",
                },
            },
            {
                when: { variant: Secondary, confirmed: true },
                styles: {
                    root: "bg-primary border-primary",
                    label: "text-primary-foreground",
                },
            },
            {
                when: { variant: Outline, confirmed: true },
                styles: {
                    root: "bg-primary border-primary",
                    label: "text-primary-foreground",
                },
            },
        ],
        default_variants: {
            variant: Destructive,
            size: Md,
            holding: false,
            confirmed: false,
            disabled: false,
        },
    }
}

/// Concise alias for [`SkeletonRecipeSlots`] used on [`crate::Skeleton`] `slots:`.
pub type SkeletonSlots = SkeletonRecipeSlots;
/// Concise alias for [`SpinnerRecipeSlots`] used on [`crate::Spinner`] `slots:`.
pub type SpinnerSlots = SpinnerRecipeSlots;
/// Concise alias for [`EmptyStateRecipeSlots`] used on [`crate::EmptyState`] `slots:`.
pub type EmptyStateSlots = EmptyStateRecipeSlots;
/// Concise alias for [`AlertDialogRecipeSlots`] used on [`crate::AlertDialog`] `slots:`.
pub type AlertDialogSlots = AlertDialogRecipeSlots;
/// Concise alias for [`ToggleRecipeSlots`] used on [`crate::Toggle`] / [`crate::ToggleGroup`] `slots:`.
pub type ToggleSlots = ToggleRecipeSlots;
/// Concise alias for [`HoldToConfirmRecipeSlots`] used on [`crate::HoldToConfirm`] `slots:`.
pub type HoldToConfirmSlots = HoldToConfirmRecipeSlots;
