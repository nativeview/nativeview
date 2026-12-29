//! Compile-time multi-part `recipe!` definitions for sheet overlay controls
//! (`Sheet`, `SheetDock`, and `BottomSheet`).

use nativeview_style::recipe;

recipe! {
    /// Multi-part slot recipe for [`crate::Sheet`] across all four physical edges.
    pub struct SheetRecipe {
        slots: { root, handle, handle_bar, header, title, close, close_label, content, footer },
        base: {
            root: "fixed flex bg-popover text-popover-foreground border hc:border-2 border-border shadow-lg",
            handle: "shrink-0 flex items-center justify-center rounded-concentric-[4px] cursor-grab hover:bg-accent active:cursor-grabbing focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            handle_bar: "rounded-full bg-border-strong opacity-65",
            header: "w-full shrink-0 flex flex-row flex-wrap items-center justify-between gap-1 px-4 py-3",
            title: "shrink min-w-0 break-words text-sm font-bold text-start text-foreground",
            close: "shrink-0 min-h-[30px] px-2 py-1 flex flex-row items-center justify-center rounded-concentric-[6px] bg-subtle border border-border cursor-pointer hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
            close_label: "text-xs font-semibold text-center text-muted-foreground",
            content: "flex-1 shrink min-h-0 w-full flex flex-col overflow-y-auto",
            footer: "w-full shrink-0 min-w-0 flex flex-row items-center gap-2",
        },
        variants: {
            side: nativeview_tables::tables::Side {
                Bottom => {
                    root: "flex-col max-h-[92%]",
                    handle: "w-full pt-2 pb-1 flex-row",
                    handle_bar: "w-9 h-1",
                },
                Top => {
                    root: "flex-col max-h-[92%]",
                    handle: "w-full pt-2 pb-1 flex-row",
                    handle_bar: "w-9 h-1",
                },
                Left => {
                    root: "flex-row max-w-[88%]",
                    handle: "h-full px-1.5 flex-col",
                    handle_bar: "w-1 h-9",
                },
                Right => {
                    root: "flex-row max-w-[88%]",
                    handle: "h-full px-1.5 flex-col",
                    handle_bar: "w-1 h-9",
                },
            },
            floating: bool {},
            dragging: bool {
                true => {
                    handle: "cursor-grabbing",
                },
            },
            glass: bool {
                true => {
                    root: "bg-transparent border-transparent hc:bg-popover hc:border-2 hc:border-border",
                },
            },
            glass_fallback: bool {
                true => {
                    root: "bg-popover/75 border-border/70 backdrop-blur-lg hc:bg-popover hc:border-2 hc:border-border",
                },
            },
            native_chrome: bool {
                true => {
                    root: "border-0 border-t border-transparent shadow-none rounded-none",
                },
            },
        },
        compound_variants: [
            { when: { side: Bottom, floating: false }, styles: { root: "bottom-0 left-0 right-0 w-full" } },
            { when: { side: Top, floating: false }, styles: { root: "top-0 left-0 right-0 w-full" } },
            { when: { side: Left, floating: false }, styles: { root: "top-0 bottom-0 left-0 h-full" } },
            { when: { side: Right, floating: false }, styles: { root: "top-0 bottom-0 right-0 h-full" } },
        ],
        default_variants: {
            side: Bottom,
            floating: false,
            dragging: false,
            glass: false,
            glass_fallback: false,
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
                    root: "bg-transparent border-transparent hc:bg-popover hc:border-2 hc:border-border",
                },
            },
            glass_fallback: bool {
                true => {
                    root: "bg-popover/75 border-border/70 backdrop-blur-lg hc:bg-popover hc:border-2 hc:border-border",
                },
            },
        },
        default_variants: {
            dragging: false,
            glass: false,
            glass_fallback: false,
        },
    }
}

/// Concise alias for [`SheetRecipeSlots`] used on [`crate::Sheet`] `slots:`.
pub type SheetSlots = SheetRecipeSlots;
/// Concise alias for [`SheetDockRecipeSlots`] used on [`crate::SheetDock`] `slots:`.
pub type SheetDockSlots = SheetDockRecipeSlots;
/// Concise alias for [`BottomSheetRecipeSlots`] used on [`crate::BottomSheet`] `slots:`.
pub type BottomSheetSlots = BottomSheetRecipeSlots;
