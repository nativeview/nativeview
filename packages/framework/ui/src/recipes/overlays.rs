//! Compile-time multi-part `recipe!` definitions for overlay, selection, and feedback controls
//! (`Select`, `Combobox`, `Sheet`, `BottomSheet`, `Popover`, `DropdownMenu`, `ContextMenu`,
//! `HoverCard`, `Tooltip`, and `Toast`).

use nativeview_style::recipe;

recipe! {
    /// Multi-part slot recipe for [`crate::Select`].
    pub struct SelectRecipe {
        slots: {
            root,
            label,
            trigger,
            value,
            chevron,
            popover,
            option,
            option_label,
            indicator,
            helper,
            error
        },
        base: {
            root: "flex flex-col gap-1 w-full min-w-0",
            label: "min-w-0 text-sm font-semibold text-start text-foreground",
            trigger: "w-full min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-between gap-2 rounded-md border hc:border-2 border-input bg-surface cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            value: "shrink min-w-0 break-words text-base font-normal text-start text-foreground",
            chevron: "shrink-0 leading-none text-sm font-semibold text-center text-muted-foreground",
            popover: "flex flex-col min-w-[180px] max-w-full max-h-[280px] overflow-y-auto p-1 gap-0.5 rounded-md bg-popover text-popover-foreground border hc:border-2 border-border shadow-md",
            option: "shrink-0 min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-between gap-2 rounded-sm border border-transparent bg-transparent cursor-pointer hover:bg-accent",
            option_label: "shrink min-w-0 break-words text-sm font-normal text-start text-foreground",
            indicator: "shrink-0 leading-none text-sm font-semibold text-center text-muted-foreground",
            helper: "min-w-0 text-xs font-normal text-start text-muted-foreground",
            error: "min-w-0 text-xs font-medium text-start text-destructive-text",
        },
        variants: {
            open: bool {
                true => {
                    trigger: "border-ring",
                },
            },
            invalid: bool {
                true => {
                    trigger: "border-destructive-text hover:border-destructive-text focus-visible:ring-destructive-text",
                },
            },
            disabled: bool {
                true => {
                    label: "opacity-60",
                    trigger: "bg-subtle opacity-55 cursor-not-allowed",
                },
            },
            placeholder: bool {
                true => {
                    value: "text-muted-foreground",
                },
            },
            highlighted: bool {
                true => {
                    option: "bg-accent border-ring",
                    option_label: "text-accent-foreground",
                },
            },
            selected: bool {
                true => {
                    option_label: "font-semibold",
                },
            },
            option_disabled: bool {
                true => {
                    option: "opacity-45 cursor-not-allowed",
                },
            },
            skin: crate::Skin {
                Soft => {},
            },
            terminal: bool {
                true => {
                    root: "gap-0",
                    trigger: "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0 focus-visible:bg-accent",
                    value: "leading-none",
                    option_label: "leading-none",
                    popover: "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none",
                    option: "min-h-0 py-0 px-2 border-0 rounded-none leading-none",
                },
            },
        },
        compound_variants: [
            {
                when: { terminal: true, open: true },
                styles: {
                    trigger: "bg-accent",
                },
            },
            {
                when: { terminal: true, highlighted: true },
                styles: {
                    option: "bg-accent border-0",
                    option_label: "text-accent-foreground",
                    indicator: "text-accent-foreground",
                },
            },
            {
                when: { skin: Soft, terminal: false },
                styles: {
                    trigger: "rounded-xl",
                    popover: "rounded-xl",
                },
            },
        ],
        default_variants: {
            open: false,
            invalid: false,
            disabled: false,
            placeholder: false,
            highlighted: false,
            selected: false,
            option_disabled: false,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Combobox`].
    pub struct ComboboxRecipe {
        slots: { root, label, tags, tag, tag_label, input, popover, option, option_label, empty },
        base: {
            root: "flex flex-col gap-1 w-full min-w-0",
            label: "min-w-0 text-sm font-semibold text-start text-foreground",
            tags: "flex flex-row flex-wrap gap-1 w-full min-w-0",
            tag: "flex flex-row items-center gap-1 px-2 py-0.5 rounded-sm bg-subtle border border-border cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            tag_label: "text-xs font-medium text-start text-foreground",
            input: "w-full min-w-0 min-h-9 px-3 py-2 rounded-md border hc:border-2 border-input bg-surface text-foreground text-base font-normal text-start cursor-text hover:border-ring focus:ring-2 focus:ring-ring focus:ring-offset-2 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            popover: "flex flex-col min-w-[180px] max-w-full max-h-[280px] overflow-y-auto p-1 gap-0.5 rounded-md bg-popover text-popover-foreground border hc:border-2 border-border shadow-md",
            option: "shrink-0 min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-between gap-2 rounded-sm border border-transparent bg-transparent cursor-pointer hover:bg-accent",
            option_label: "shrink min-w-0 break-words text-sm font-normal text-start text-foreground",
            empty: "min-w-0 px-3 py-2 text-sm font-normal text-start text-muted-foreground",
        },
        variants: {
            disabled: bool {
                true => {
                    label: "opacity-60",
                    tag: "opacity-50 cursor-not-allowed",
                    input: "bg-subtle opacity-55 cursor-not-allowed",
                },
            },
            highlighted: bool {
                true => {
                    option: "bg-accent border-ring",
                    option_label: "text-accent-foreground",
                },
            },
            selected: bool {
                true => {
                    option_label: "font-semibold",
                },
            },
            option_disabled: bool {
                true => {
                    option: "opacity-45 cursor-not-allowed",
                },
            },
            skin: crate::Skin {},
            terminal: bool {
                true => {
                    root: "gap-0",
                    input: "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none focus:ring-1 focus:ring-inset focus:ring-offset-0 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0",
                    popover: "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none",
                    option: "min-h-0 py-0 px-2 border-0 rounded-none leading-none",
                    empty: "py-0 px-2",
                },
            },
        },
        compound_variants: [
            {
                when: { terminal: true, highlighted: true },
                styles: {
                    option: "bg-accent border-0",
                    option_label: "text-accent-foreground",
                },
            },
        ],
        default_variants: {
            disabled: false,
            highlighted: false,
            selected: false,
            option_disabled: false,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Sheet`] across all four physical edges.
    pub struct SheetRecipe {
        slots: { root, handle, handle_bar, header, title, close, close_label, content },
        base: {
            root: "fixed flex bg-popover text-popover-foreground border hc:border-2 border-border shadow-lg",
            handle: "shrink-0 flex items-center justify-center rounded-sm cursor-grab hover:bg-accent active:cursor-grabbing focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            handle_bar: "rounded-full bg-border-strong opacity-65",
            header: "w-full shrink-0 flex flex-row flex-wrap items-center justify-between gap-1 px-4 py-3",
            title: "shrink min-w-0 break-words text-sm font-bold text-start text-foreground",
            close: "shrink-0 min-h-[30px] px-2 py-1 flex flex-row items-center justify-center rounded-md bg-subtle border border-border cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            close_label: "text-xs font-semibold text-center text-muted-foreground",
            content: "flex-1 shrink min-h-0 w-full flex flex-col",
        },
        variants: {
            side: nativeview_tables::tables::Side {
                Bottom => {
                    root: "flex-col bottom-0 left-0 right-0 w-full max-h-[92%]",
                    handle: "w-full pt-2 pb-1 flex-row",
                    handle_bar: "w-9 h-1",
                },
                Top => {
                    root: "flex-col top-0 left-0 right-0 w-full max-h-[92%]",
                    handle: "w-full pt-2 pb-1 flex-row",
                    handle_bar: "w-9 h-1",
                },
                Left => {
                    root: "flex-row top-0 bottom-0 left-0 max-w-[88%] h-full",
                    handle: "h-full px-1.5 flex-col",
                    handle_bar: "w-1 h-9",
                },
                Right => {
                    root: "flex-row top-0 bottom-0 right-0 max-w-[88%] h-full",
                    handle: "h-full px-1.5 flex-col",
                    handle_bar: "w-1 h-9",
                },
            },
            dragging: bool {
                true => {
                    handle: "cursor-grabbing",
                },
            },
            glass: bool {
                true => {
                    root: "bg-transparent border-transparent",
                },
            },
            native_chrome: bool {
                true => {
                    root: "border-0 border-t border-transparent shadow-none rounded-none",
                },
            },
        },
        default_variants: {
            side: Bottom,
            dragging: false,
            glass: false,
            native_chrome: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::SheetDock`] (Apple Mail-style docked sheet lip).
    pub struct SheetDockRecipe {
        slots: { root, grabber, grabber_bar, content },
        base: {
            root: "flex flex-col items-center bg-popover text-popover-foreground border-border select-none",
            grabber: "w-full shrink-0 flex flex-row items-center justify-center pt-2 pb-1",
            grabber_bar: "w-9 h-1 rounded-full bg-border-strong opacity-65",
            content: "w-full grow flex flex-row items-center justify-center gap-2 min-w-0",
        },
        variants: {
            floating: bool {
                true => {
                    root: "fixed bottom-0",
                },
            },
            wide: bool {
                true => {},
            },
            clickable: bool {
                true => {
                    root: "cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
                },
            },
            draggable: bool {
                true => {
                    root: "cursor-grab hover:bg-accent active:cursor-grabbing focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
                },
            },
            dragging: bool {
                true => {
                    root: "cursor-grabbing",
                },
            },
        },
        default_variants: {
            floating: false,
            wide: false,
            clickable: false,
            draggable: false,
            dragging: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::BottomSheet`].
    pub struct BottomSheetRecipe {
        slots: { root, handle, handle_bar, title, content },
        base: {
            root: "fixed bottom-0 left-0 right-0 w-full flex flex-col p-4 gap-3 rounded-lg bg-popover text-popover-foreground border hc:border-2 border-border shadow-md",
            handle: "w-full py-1 flex flex-row items-center justify-center rounded-sm cursor-grab hover:bg-accent active:cursor-grabbing focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            handle_bar: "w-[44px] h-1 rounded-full bg-border-strong",
            title: "min-w-0 break-words text-lg font-bold text-start text-foreground",
            content: "flex-1 shrink min-h-0 w-full overflow-y-scroll",
        },
        variants: {
            dragging: bool {
                true => {
                    handle: "cursor-grabbing",
                },
            },
            glass: bool {
                true => {
                    root: "bg-transparent border-transparent",
                },
            },
        },
        default_variants: {
            dragging: false,
            glass: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Popover`].
    pub struct PopoverRecipe {
        slots: { root, trigger, trigger_label, content },
        base: {
            root: "flex flex-col gap-1",
            trigger: "min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-center rounded-md bg-surface border border-border cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            trigger_label: "shrink min-w-0 text-base font-medium text-center text-foreground",
            content: "flex flex-col min-w-[180px] max-w-full max-h-[85%] overflow-y-auto break-words p-3 gap-2 rounded-md bg-popover text-popover-foreground border hc:border-2 border-border shadow-md",
        },
        variants: {
            open: bool {
                true => {
                    trigger: "border-ring",
                },
            },
            skin: crate::Skin {
                Soft => {},
            },
            terminal: bool {
                false => {},
                true => {},
            },
        },
        compound_variants: [
            {
                when: { skin: Soft, terminal: false },
                styles: {
                    content: "rounded-xl",
                },
            },
        ],
        default_variants: {
            open: false,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::DropdownMenu`].
    pub struct DropdownMenuRecipe {
        slots: { root, trigger, trigger_label, content, item, item_label },
        base: {
            root: "flex flex-col gap-1",
            trigger: "min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-center rounded-md bg-surface border border-border cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            trigger_label: "shrink min-w-0 text-base font-medium text-center text-foreground",
            content: "flex flex-col min-w-[180px] max-w-full max-h-[85%] overflow-y-auto break-words p-1 gap-0.5 rounded-md bg-popover text-popover-foreground border hc:border-2 border-border shadow-md",
            item: "shrink-0 min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-start rounded-sm border border-transparent bg-transparent cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            item_label: "shrink min-w-0 break-words text-sm font-normal text-start text-foreground",
        },
        variants: {
            open: bool {
                true => {
                    trigger: "border-ring",
                },
            },
            active: bool {
                true => {
                    item: "bg-accent border-ring",
                    item_label: "font-semibold",
                },
            },
            destructive: bool {
                true => {
                    item_label: "text-destructive-text",
                },
            },
            disabled: bool {
                true => {
                    item: "opacity-45 cursor-not-allowed",
                },
            },
            skin: crate::Skin {},
            terminal: bool {
                true => {
                    root: "gap-0",
                    trigger: "min-h-0 py-0 px-2 border-0 hc:border-0 rounded-none bg-subtle leading-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0 focus-visible:bg-accent",
                    content: "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none",
                    item: "min-h-0 py-0 px-2 border-0 rounded-none leading-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0 focus-visible:bg-accent",
                },
            },
        },
        compound_variants: [
            {
                when: { terminal: true, open: true },
                styles: {
                    trigger: "bg-accent",
                },
            },
            {
                when: { terminal: true, active: true },
                styles: {
                    item: "bg-accent border-0",
                },
            },
            {
                when: { terminal: true, active: true, destructive: false },
                styles: {
                    item_label: "text-accent-foreground",
                },
            },
        ],
        default_variants: {
            open: false,
            active: false,
            destructive: false,
            disabled: false,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::ContextMenu`].
    pub struct ContextMenuRecipe {
        slots: { root, trigger, content, item, item_label },
        base: {
            root: "min-w-0",
            trigger: "min-w-0",
            content: "flex flex-col min-w-[180px] max-w-full max-h-[85%] overflow-y-auto break-words p-1 gap-0.5 rounded-md bg-popover text-popover-foreground border hc:border-2 border-border shadow-md focus-visible:outline-none",
            item: "shrink-0 min-w-0 min-h-9 px-3 py-2 flex flex-row items-center justify-start rounded-sm border border-transparent bg-transparent cursor-pointer focus-visible:outline-none hover:bg-accent",
            item_label: "shrink min-w-0 break-words text-sm font-normal text-start text-foreground",
        },
        variants: {
            active: bool {
                true => {
                    item: "bg-accent border-ring",
                    item_label: "font-semibold",
                },
            },
            destructive: bool {
                true => {
                    item_label: "text-destructive-text",
                },
            },
            disabled: bool {
                true => {
                    item: "opacity-45 cursor-not-allowed",
                },
            },
            skin: crate::Skin {},
            terminal: bool {
                true => {
                    content: "px-[7px] py-[15px] gap-0 border hc:border border-border bg-popover rounded-none shadow-none",
                    item: "min-h-0 py-0 px-2 border-0 rounded-none leading-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-offset-0 focus-visible:bg-accent",
                },
            },
        },
        compound_variants: [
            {
                when: { terminal: true, active: true },
                styles: {
                    item: "bg-accent border-0",
                },
            },
            {
                when: { terminal: true, active: true, destructive: false },
                styles: {
                    item_label: "text-accent-foreground",
                },
            },
        ],
        default_variants: {
            active: false,
            destructive: false,
            disabled: false,
            skin: Precision,
            terminal: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::HoverCard`].
    pub struct HoverCardRecipe {
        slots: { root, trigger, content },
        base: {
            root: "flex flex-col gap-1",
            trigger: "min-w-0",
            content: "flex flex-col min-w-[200px] max-w-[360px] max-h-[85%] overflow-y-auto break-words p-3 gap-2 rounded-md bg-popover text-popover-foreground border hc:border-2 border-border shadow-md",
        },
        variants: {
            inline: bool {
                true => {
                    root: "gap-0",
                },
            },
            instant: bool {
                false => {
                    content: "duration-150 ease-out starting:opacity-0 starting:scale-95",
                },
                true => {
                    content: "transition-none",
                },
            },
        },
        default_variants: {
            inline: false,
            instant: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Tooltip`].
    pub struct TooltipRecipe {
        slots: { root, trigger, bubble, label },
        base: {
            root: "flex flex-col gap-1",
            trigger: "rounded-md",
            bubble: "max-w-[320px] break-words px-2 py-1 rounded-sm bg-foreground border border-transparent hc:border-border shadow-md",
            label: "min-w-0 break-words text-xs font-medium text-start text-surface",
        },
        variants: {
            wrapper_trigger: bool {
                true => {
                    trigger: "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
                },
            },
            instant: bool {
                false => {
                    bubble: "duration-150 ease-out starting:opacity-0 starting:scale-95",
                },
                true => {
                    bubble: "transition-none",
                },
            },
        },
        default_variants: {
            wrapper_trigger: false,
            instant: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::ToastViewport`] and toast notification items.
    pub struct ToastRecipe {
        slots: { viewport, item, body, title, description, dismiss, dismiss_label },
        base: {
            viewport: "fixed bottom-4 right-4 flex flex-col gap-2 break-words",
            item: "min-w-0 p-3 gap-2 flex flex-row flex-wrap items-center justify-between rounded-md bg-popover border-2 border-ring shadow-md",
            body: "flex flex-col flex-1 shrink min-w-0 gap-0.5",
            title: "min-w-0 break-words text-sm font-semibold text-start text-foreground",
            description: "min-w-0 break-words text-xs font-normal text-start text-muted-foreground",
            dismiss: "shrink-0 min-h-7 px-2 py-1 flex flex-row items-center justify-center rounded-sm bg-subtle border border-border cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            dismiss_label: "text-xs font-semibold text-center text-foreground",
        },
        variants: {
            variant: crate::ToastVariant {
                Info => {
                    item: "border-ring",
                },
                Success => {
                    item: "border-success-text",
                },
                Warning => {
                    item: "border-warning-text",
                },
                Danger => {
                    item: "border-destructive-text",
                },
            },
            stacked: bool {
                true => {
                    item: "flex-col items-stretch",
                },
            },
            compact: bool {
                true => {
                    viewport: "left-4",
                },
            },
        },
        default_variants: {
            variant: Info,
            stacked: false,
            compact: false,
        },
    }
}

/// Concise alias for [`SelectRecipeSlots`] used on [`crate::Select`] `slots:`.
pub type SelectSlots = SelectRecipeSlots;
/// Concise alias for [`ComboboxRecipeSlots`] used on [`crate::Combobox`] `slots:`.
pub type ComboboxSlots = ComboboxRecipeSlots;
/// Concise alias for [`SheetRecipeSlots`] used on [`crate::Sheet`] `slots:`.
pub type SheetSlots = SheetRecipeSlots;
/// Concise alias for [`SheetDockRecipeSlots`] used on [`crate::SheetDock`] `slots:`.
pub type SheetDockSlots = SheetDockRecipeSlots;
/// Concise alias for [`BottomSheetRecipeSlots`] used on [`crate::BottomSheet`] `slots:`.
pub type BottomSheetSlots = BottomSheetRecipeSlots;
/// Concise alias for [`PopoverRecipeSlots`] used on [`crate::Popover`] `slots:`.
pub type PopoverSlots = PopoverRecipeSlots;
/// Concise alias for [`DropdownMenuRecipeSlots`] used on [`crate::DropdownMenu`] `slots:`.
pub type DropdownMenuSlots = DropdownMenuRecipeSlots;
/// Concise alias for [`ContextMenuRecipeSlots`] used on [`crate::ContextMenu`] `slots:`.
pub type ContextMenuSlots = ContextMenuRecipeSlots;
/// Concise alias for [`HoverCardRecipeSlots`] used on [`crate::HoverCard`] `slots:`.
pub type HoverCardSlots = HoverCardRecipeSlots;
/// Concise alias for [`TooltipRecipeSlots`] used on [`crate::Tooltip`] `slots:`.
pub type TooltipSlots = TooltipRecipeSlots;
/// Concise alias for [`ToastRecipeSlots`] used on [`crate::ToastViewport`] `slots:`.
pub type ToastSlots = ToastRecipeSlots;
