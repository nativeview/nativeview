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

recipe! {
    /// Multi-part slot recipe for [`crate::SidebarLayout`], [`crate::Sidebar`], and compound
    /// sidebar navigation slots.
    pub struct SidebarRecipe {
        slots: {
            root,
            panel,
            header,
            body,
            footer,
            group,
            group_label,
            item,
            item_icon,
            item_label,
            item_badge,
            chevron,
            sublist,
            active_indicator,
            hover_indicator,
            content
        },
        base: {
            root: "flex flex-row w-full h-full min-h-0 bg-surface text-foreground",
            panel: "flex flex-col shrink-0 h-full min-h-0 bg-sunken",
            header: "flex flex-col shrink-0 w-full gap-2 px-2 pt-3 pb-2",
            body: "flex flex-col flex-1 w-full min-h-0 overflow-y-auto px-2 py-1.5 gap-0.5",
            footer: "flex flex-col shrink-0 w-full gap-1 px-2 py-2",
            group: "flex flex-col gap-0.5 py-1",
            group_label: "px-2.5 py-1 text-xs font-medium text-muted-foreground tracking-wide select-none",
            item: "relative flex flex-row items-center gap-2.5 w-full min-h-8 px-2.5 py-1.5 rounded-lg border border-transparent text-sm cursor-pointer select-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1 disabled:opacity-50 disabled:cursor-not-allowed",
            item_icon: "w-4 h-4 shrink-0 flex items-center justify-center text-muted-foreground",
            item_label: "flex-1 min-w-0 truncate whitespace-nowrap font-medium text-muted-foreground",
            item_badge: "shrink-0 text-xs tabular-nums text-muted-foreground",
            chevron: "shrink-0 flex items-center justify-center text-xs text-muted-foreground select-none",
            sublist: "flex flex-col gap-0.5 mt-0.5",
            active_indicator: "rounded-lg bg-card border border-border shadow-xs",
            hover_indicator: "rounded-lg bg-foreground/5 border border-transparent",
            content: "flex flex-col flex-1 min-w-0 min-h-0 bg-surface",
        },
        variants: {
            indicator: crate::SidebarIndicatorStyle {
                Elevated => {
                    active_indicator: "rounded-lg bg-card border border-border shadow-xs",
                },
                Subtle => {
                    active_indicator: "rounded-lg bg-accent border border-transparent",
                },
                AccentBar => {
                    active_indicator: "rounded-full bg-primary border-0",
                },
                None => {
                    active_indicator: "opacity-0",
                },
            },
            rail: bool {
                true => {
                    header: "px-2",
                    body: "px-2",
                    footer: "px-2",
                    item: "justify-center px-0 min-h-9",
                },
            },
            active: bool {
                true => {
                    item_label: "font-semibold text-foreground",
                    item_icon: "text-foreground",
                    item_badge: "font-medium text-foreground",
                },
            },
            disabled: bool {
                true => {
                    item: "opacity-50 cursor-not-allowed",
                },
            },
        },
        default_variants: {
            indicator: Elevated,
            rail: false,
            active: false,
            disabled: false,
        },
    }
}

/// Concise alias for [`NavbarRecipeSlots`] used on [`crate::Navbar`] `slots:`.
pub type NavbarSlots = NavbarRecipeSlots;
/// Concise alias for [`ToolbarRecipeSlots`] used on [`crate::Toolbar`] `slots:`.
pub type ToolbarSlots = ToolbarRecipeSlots;
/// Concise alias for [`AppShellRecipeSlots`] used on [`crate::AppShell`] `slots:`.
pub type AppShellSlots = AppShellRecipeSlots;
/// Concise alias for [`SidebarRecipeSlots`] used on [`crate::SidebarLayout`] / [`crate::Sidebar`] `slots:`.
pub type SidebarSlots = SidebarRecipeSlots;

recipe! {
    /// Multi-part slot recipe for [`crate::Breadcrumb`].
    pub struct BreadcrumbRecipe {
        slots: { root, list, item, link, current, separator, ellipsis },
        base: {
            root: "flex flex-row items-center min-w-0",
            list: "flex flex-row flex-wrap items-center gap-1.5 min-w-0",
            item: "flex flex-row items-center gap-1.5 min-w-0",
            link: "min-w-0 text-sm font-medium text-muted-foreground cursor-pointer rounded-sm px-1 py-0.5 hover:text-foreground hover:underline focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1",
            current: "min-w-0 text-sm font-semibold text-foreground px-1 py-0.5",
            separator: "shrink-0 text-sm text-muted-foreground select-none",
            ellipsis: "shrink-0 flex flex-row items-center justify-center min-w-7 min-h-7 px-1.5 rounded-sm border border-transparent bg-transparent text-sm font-medium text-muted-foreground cursor-pointer hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1",
        },
        variants: {
            scrollable: bool {
                true => {
                    root: "w-full",
                    list: "flex-nowrap w-full py-1 px-1",
                    item: "shrink-0 whitespace-nowrap",
                    link: "shrink-0 whitespace-nowrap",
                    current: "shrink-0 whitespace-nowrap",
                },
            },
        },
        default_variants: {
            scrollable: false,
        },
    }
}

recipe! {
    /// Slot recipe for [`crate::SkipLink`].
    pub struct SkipLinkRecipe {
        slots: { root },
        base: {
            root: "flex flex-row items-center justify-center rounded-md bg-primary text-primary-foreground text-sm font-semibold cursor-pointer focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
        },
        variants: {
            focused: bool {
                false => {
                    root: "p-0 border-0 pointer-events-none",
                },
                true => {
                    root: "px-4 py-2 border-2 border-ring shadow-md",
                },
            },
        },
        default_variants: {
            focused: false,
        },
    }
}

/// Concise alias for [`BreadcrumbRecipeSlots`] used on [`crate::Breadcrumb`] `slots:`.
pub type BreadcrumbSlots = BreadcrumbRecipeSlots;
/// Concise alias for [`SkipLinkRecipeSlots`] used on [`crate::SkipLink`] `slots:`.
pub type SkipLinkSlots = SkipLinkRecipeSlots;
