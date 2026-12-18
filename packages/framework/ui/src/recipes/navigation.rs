//! Compile-time multi-part `recipe!` definitions for navigation and shell controls
//! (`Navbar`, `Toolbar` / `ToolbarGroup`, `AppShell`, and `SplitPane`).

use nativeview_style::recipe;

recipe! {
    /// Multi-part slot recipe for [`crate::Navbar`].
    pub struct NavbarRecipe {
        slots: { root, row, leading, center, trailing },
        base: {
            root: "flex flex-row w-full items-center px-3 py-1 bg-surface border border-transparent",
            row: "flex flex-row w-full items-center justify-between gap-2",
            leading: "flex flex-row items-center gap-2 shrink-0",
            center: "flex flex-row flex-1 shrink min-w-0 items-center gap-1",
            trailing: "flex flex-row items-center gap-2 shrink-0",
        },
        variants: {
            bordered: bool {
                true => {
                    root: "border-border",
                },
            },
            elevated: bool {
                true => {
                    root: "bg-card shadow-xs",
                },
            },
        },
        default_variants: {
            bordered: true,
            elevated: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::Toolbar`] and [`crate::ToolbarGroup`].
    pub struct ToolbarRecipe {
        slots: { root, group },
        base: {
            root: "flex flex-row items-center px-2 py-1 gap-1 rounded-md border",
            group: "flex flex-row items-center gap-1",
        },
        variants: {
            variant: crate::ToolbarVariant {
                Surface => {
                    root: "bg-surface border-border",
                },
                Subtle => {
                    root: "bg-subtle border-border",
                },
                Transparent => {
                    root: "bg-transparent border-transparent",
                },
                Glass => {
                    root: "bg-transparent border-transparent rounded-full",
                },
            },
            vertical: bool {
                true => {
                    root: "flex-col",
                    group: "flex-col",
                },
            },
            compact: bool {
                true => {
                    root: "px-1 py-0.5 gap-0.5",
                },
            },
            wrap: bool {
                true => {
                    root: "flex-wrap",
                },
            },
        },
        default_variants: {
            variant: Surface,
            vertical: false,
            compact: false,
            wrap: false,
        },
    }
}

recipe! {
    /// Multi-part slot recipe for [`crate::AppShell`].
    pub struct AppShellRecipe {
        slots: { root, top, body, bottom },
        base: {
            root: "flex flex-col w-full h-full bg-background text-foreground",
            top: "w-full shrink-0 flex flex-col",
            body: "flex flex-col flex-1 shrink w-full min-h-0",
            bottom: "w-full shrink-0 flex flex-col",
        },
        variants: {},
        default_variants: {},
    }
}

/// Concise alias for [`NavbarRecipeSlots`] used on [`crate::Navbar`] `slots:`.
pub type NavbarSlots = NavbarRecipeSlots;
/// Concise alias for [`ToolbarRecipeSlots`] used on [`crate::Toolbar`] `slots:`.
pub type ToolbarSlots = ToolbarRecipeSlots;
/// Concise alias for [`AppShellRecipeSlots`] used on [`crate::AppShell`] `slots:`.
pub type AppShellSlots = AppShellRecipeSlots;
