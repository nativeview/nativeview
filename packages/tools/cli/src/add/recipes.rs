//! Built-in registry catalog of copy-in components and multi-component starter blocks for `nv add`.

use nativeview_style_syntax::closest_match;

use super::registry::{RegistryFile, RegistryItem, RegistryItemKind, REGISTRY_SCHEMA_VERSION};
use super::templates::blocks::{
    AI_CHAT_THREAD_BLOCK, AUTH_CARD_BLOCK, DASHBOARD_SHELL_BLOCK, SETTINGS_PANEL_BLOCK,
    SIDEBAR_SHELL_BLOCK,
};
use super::templates::blocks_ext::{
    COMMAND_DIALOG_BLOCK, DATA_TABLE_VIEW_BLOCK, FILE_DROPZONE_BLOCK,
};
use super::templates::controls::{
    BADGE_TEMPLATE, BUTTON_TEMPLATE, CARD_TEMPLATE, CHECKBOX_TEMPLATE, GAUGE_TEMPLATE,
    INPUT_TEMPLATE, PROGRESS_TEMPLATE, SEPARATOR_TEMPLATE, SWITCH_TEMPLATE,
};
use super::templates::hooks_themes::{
    THEME_EMERALD_TEMPLATE, THEME_ROSE_TEMPLATE, THEME_SHADCN_ZINC_TEMPLATE, USE_DEBOUNCE_HOOK,
    USE_MEDIA_QUERY_HOOK,
};
use super::templates::interactive::{
    ACCORDION_TEMPLATE, COLLAPSIBLE_TEMPLATE, NAVBAR_TEMPLATE, RADIO_GROUP_TEMPLATE,
    SLIDER_TEMPLATE, TABS_TEMPLATE, TOOLBAR_TEMPLATE,
};
use super::templates::motion::{
    ANIMATED_TABS_PILL_EFFECT, BENTO_GRID_EFFECT, MARQUEE_EFFECT, NUMBER_TICKER_EFFECT,
    SHIMMER_BUTTON_EFFECT, SPOTLIGHT_CARD_EFFECT,
};
use super::templates::overlay::{
    DIALOG_TEMPLATE, DROPDOWN_MENU_TEMPLATE, HOVER_CARD_TEMPLATE, POPOVER_TEMPLATE,
    SELECT_TEMPLATE, SHEET_TEMPLATE, TOAST_TEMPLATE, TOOLTIP_TEMPLATE,
};

/// Static metadata for one built-in copy-in component or block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentRecipe {
    /// Canonical lowercase item name (e.g. `"button"`, `"auth-card"`).
    pub name: &'static str,
    /// Item kind (`Component` or `Block`).
    pub kind: RegistryItemKind,
    /// Concise one-line description displayed by `nv add --list`.
    pub description: &'static str,
    /// Relative path inside the target UI directory (e.g. `"button.rs"` or `"blocks/auth_card.rs"`).
    pub rel_path: &'static str,
    /// Transitive built-in registry dependencies installed before this item.
    pub registry_deps: &'static [&'static str],
    /// Cargo crates imported by this template.
    pub crate_deps: &'static [&'static str],
    /// Complete Rust source written to `<dir>/<rel_path>`.
    pub source: &'static str,
}

impl ComponentRecipe {
    /// Converts this static recipe entry into a versioned [`RegistryItem`].
    #[must_use]
    pub fn to_registry_item(self) -> RegistryItem {
        RegistryItem {
            schema_version: REGISTRY_SCHEMA_VERSION,
            name: self.name.to_owned(),
            kind: self.kind,
            description: self.description.to_owned(),
            registry_dependencies: self
                .registry_deps
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            crate_dependencies: self.crate_deps.iter().map(|s| (*s).to_owned()).collect(),
            files: vec![RegistryFile {
                path: self.rel_path.to_owned(),
                content: self.source.to_owned(),
            }],
        }
    }
}

const PRIM_DEPS: &[&str] = &[
    "nativeview-primitives",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-view",
];
const PRIM_NO_REACTIVE_DEPS: &[&str] = &[
    "nativeview-primitives",
    "nativeview-style",
    "nativeview-view",
];
const STYLE_DEPS: &[&str] = &["nativeview-style", "nativeview-view"];
const STYLE_TABLES_DEPS: &[&str] = &["nativeview-style", "nativeview-tables", "nativeview-view"];
const UI_INPUT_DEPS: &[&str] = &[
    "nativeview-ui",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-view",
];
const REACTIVE_DEPS: &[&str] = &["nativeview-reactive"];
const MEDIA_HOOK_DEPS: &[&str] = &["nativeview-interop", "nativeview-reactive"];
const THEME_PACK_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-interop",
    "nativeview-ui",
    "nativeview-view",
];
const MOTION_TICKER_DEPS: &[&str] = &[
    "nativeview-motion",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-view",
];
const MOTION_TABS_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-motion",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-tables",
    "nativeview-view",
];
const MARQUEE_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-view",
];
const SHIMMER_SPOTLIGHT_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-tables",
    "nativeview-view",
];

/// All 43 built-in copy-in components (24), hooks (2), theme packs (3), starter blocks (8),
/// and 120 Hz motion/visual effects (6) shipped with `nv add`.
pub const BUILTIN_RECIPES: &[ComponentRecipe] = &[
    // Core & form controls (9)
    ComponentRecipe {
        name: "button",
        kind: RegistryItemKind::Component,
        description: "Push button over nativeview_primitives::Pressable with variant and size slots.",
        rel_path: "button.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: BUTTON_TEMPLATE,
    },
    ComponentRecipe {
        name: "badge",
        kind: RegistryItemKind::Component,
        description: "Status and label badge with semantic tone variants.",
        rel_path: "badge.rs",
        registry_deps: &[],
        crate_deps: STYLE_DEPS,
        source: BADGE_TEMPLATE,
    },
    ComponentRecipe {
        name: "card",
        kind: RegistryItemKind::Component,
        description: "Compound Card (Card, CardHeader, CardTitle, CardDescription, CardContent, CardFooter).",
        rel_path: "card.rs",
        registry_deps: &[],
        crate_deps: STYLE_DEPS,
        source: CARD_TEMPLATE,
    },
    ComponentRecipe {
        name: "input",
        kind: RegistryItemKind::Component,
        description: "Text field recipe over nativeview_ui::NativeTextInput with invalid-state ring.",
        rel_path: "input.rs",
        registry_deps: &[],
        crate_deps: UI_INPUT_DEPS,
        source: INPUT_TEMPLATE,
    },
    ComponentRecipe {
        name: "separator",
        kind: RegistryItemKind::Component,
        description: "Horizontal or vertical visual divider with ARIA separator semantics.",
        rel_path: "separator.rs",
        registry_deps: &[],
        crate_deps: STYLE_TABLES_DEPS,
        source: SEPARATOR_TEMPLATE,
    },
    ComponentRecipe {
        name: "progress",
        kind: RegistryItemKind::Component,
        description: "Determinate progress bar with reactive width fill and ARIA progressbar role.",
        rel_path: "progress.rs",
        registry_deps: &[],
        crate_deps: STYLE_TABLES_DEPS,
        source: PROGRESS_TEMPLATE,
    },
    ComponentRecipe {
        name: "gauge",
        kind: RegistryItemKind::Component,
        description: "Compact radial percentage gauge display.",
        rel_path: "gauge.rs",
        registry_deps: &[],
        crate_deps: STYLE_DEPS,
        source: GAUGE_TEMPLATE,
    },
    ComponentRecipe {
        name: "checkbox",
        kind: RegistryItemKind::Component,
        description: "Tri-state Checkbox over nativeview_primitives::checkbox.",
        rel_path: "checkbox.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: CHECKBOX_TEMPLATE,
    },
    ComponentRecipe {
        name: "switch",
        kind: RegistryItemKind::Component,
        description: "Boolean toggle Switch over nativeview_primitives::switch.",
        rel_path: "switch.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: SWITCH_TEMPLATE,
    },
    // Interactive & navigation controls (7)
    ComponentRecipe {
        name: "radio_group",
        kind: RegistryItemKind::Component,
        description: "Compound RadioGroup / RadioGroupItem over nativeview_primitives::radio_group.",
        rel_path: "radio_group.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: RADIO_GROUP_TEMPLATE,
    },
    ComponentRecipe {
        name: "slider",
        kind: RegistryItemKind::Component,
        description: "Range Slider over nativeview_primitives::slider.",
        rel_path: "slider.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: SLIDER_TEMPLATE,
    },
    ComponentRecipe {
        name: "collapsible",
        kind: RegistryItemKind::Component,
        description: "Compound Collapsible over nativeview_primitives::collapsible.",
        rel_path: "collapsible.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: COLLAPSIBLE_TEMPLATE,
    },
    ComponentRecipe {
        name: "accordion",
        kind: RegistryItemKind::Component,
        description: "Compound Accordion over nativeview_primitives::accordion.",
        rel_path: "accordion.rs",
        registry_deps: &[],
        crate_deps: PRIM_NO_REACTIVE_DEPS,
        source: ACCORDION_TEMPLATE,
    },
    ComponentRecipe {
        name: "tabs",
        kind: RegistryItemKind::Component,
        description: "Compound Tabs (Tabs, TabsList, TabsTrigger, TabsContent) over nativeview_primitives::tabs.",
        rel_path: "tabs.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: TABS_TEMPLATE,
    },
    ComponentRecipe {
        name: "navbar",
        kind: RegistryItemKind::Component,
        description: "Top navigation bar container with ARIA navigation landmark.",
        rel_path: "navbar.rs",
        registry_deps: &[],
        crate_deps: STYLE_TABLES_DEPS,
        source: NAVBAR_TEMPLATE,
    },
    ComponentRecipe {
        name: "toolbar",
        kind: RegistryItemKind::Component,
        description: "Horizontal action toolbar with ARIA toolbar role.",
        rel_path: "toolbar.rs",
        registry_deps: &[],
        crate_deps: STYLE_TABLES_DEPS,
        source: TOOLBAR_TEMPLATE,
    },
    // Overlay controls (8)
    ComponentRecipe {
        name: "dialog",
        kind: RegistryItemKind::Component,
        description: "Compound modal Dialog (Dialog, DialogTrigger, DialogContent, DialogHeader, DialogTitle, DialogFooter) over nativeview_primitives::dialog.",
        rel_path: "dialog.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: DIALOG_TEMPLATE,
    },
    ComponentRecipe {
        name: "popover",
        kind: RegistryItemKind::Component,
        description: "Compound Popover with custom trigger body over nativeview_primitives::popover.",
        rel_path: "popover.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: POPOVER_TEMPLATE,
    },
    ComponentRecipe {
        name: "sheet",
        kind: RegistryItemKind::Component,
        description: "Compound edge-anchored Sheet over nativeview_primitives::sheet.",
        rel_path: "sheet.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: SHEET_TEMPLATE,
    },
    ComponentRecipe {
        name: "select",
        kind: RegistryItemKind::Component,
        description: "Compound Select (Select, SelectTrigger, SelectValue, SelectContent, SelectItem) with PresentationPolicy.",
        rel_path: "select.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: SELECT_TEMPLATE,
    },
    ComponentRecipe {
        name: "dropdown_menu",
        kind: RegistryItemKind::Component,
        description: "Compound DropdownMenu over nativeview_primitives::menu.",
        rel_path: "dropdown_menu.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: DROPDOWN_MENU_TEMPLATE,
    },
    ComponentRecipe {
        name: "tooltip",
        kind: RegistryItemKind::Component,
        description: "Compound Tooltip over nativeview_primitives::tooltip.",
        rel_path: "tooltip.rs",
        registry_deps: &[],
        crate_deps: PRIM_NO_REACTIVE_DEPS,
        source: TOOLTIP_TEMPLATE,
    },
    ComponentRecipe {
        name: "hover_card",
        kind: RegistryItemKind::Component,
        description: "Compound HoverCard over nativeview_primitives::hover_card.",
        rel_path: "hover_card.rs",
        registry_deps: &[],
        crate_deps: PRIM_NO_REACTIVE_DEPS,
        source: HOVER_CARD_TEMPLATE,
    },
    ComponentRecipe {
        name: "toast",
        kind: RegistryItemKind::Component,
        description: "Accessible ToastCard surface with polite live-region semantics.",
        rel_path: "toast.rs",
        registry_deps: &[],
        crate_deps: STYLE_TABLES_DEPS,
        source: TOAST_TEMPLATE,
    },
    // Multi-component starter blocks (3)
    ComponentRecipe {
        name: "auth-card",
        kind: RegistryItemKind::Block,
        description: "Sign-in card block composing card, input, and button.",
        rel_path: "blocks/auth_card.rs",
        registry_deps: &["card", "input", "button"],
        crate_deps: UI_INPUT_DEPS,
        source: AUTH_CARD_BLOCK,
    },
    ComponentRecipe {
        name: "sidebar-shell",
        kind: RegistryItemKind::Block,
        description: "Responsive sidebar + main workspace layout block composing separator.",
        rel_path: "blocks/sidebar_shell.rs",
        registry_deps: &["separator"],
        crate_deps: STYLE_DEPS,
        source: SIDEBAR_SHELL_BLOCK,
    },
    ComponentRecipe {
        name: "settings-panel",
        kind: RegistryItemKind::Block,
        description: "Preferences settings card block composing card, switch, and button.",
        rel_path: "blocks/settings_panel.rs",
        registry_deps: &["card", "switch", "button"],
        crate_deps: PRIM_DEPS,
        source: SETTINGS_PANEL_BLOCK,
    },
    ComponentRecipe {
        name: "dashboard-shell",
        kind: RegistryItemKind::Block,
        description: "KPI dashboard workspace block composing sidebar-shell, card, and badge.",
        rel_path: "blocks/dashboard_shell.rs",
        registry_deps: &["sidebar-shell", "card", "badge"],
        crate_deps: STYLE_DEPS,
        source: DASHBOARD_SHELL_BLOCK,
    },
    ComponentRecipe {
        name: "data-table-view",
        kind: RegistryItemKind::Block,
        description: "Searchable data-table view block composing card, input, badge, and button.",
        rel_path: "blocks/data_table_view.rs",
        registry_deps: &["card", "input", "badge", "button"],
        crate_deps: UI_INPUT_DEPS,
        source: DATA_TABLE_VIEW_BLOCK,
    },
    ComponentRecipe {
        name: "ai-chat-thread",
        kind: RegistryItemKind::Block,
        description: "AI-agent chat thread block with transcript, status badge, and composer.",
        rel_path: "blocks/ai_chat_thread.rs",
        registry_deps: &["card", "badge", "input", "button"],
        crate_deps: UI_INPUT_DEPS,
        source: AI_CHAT_THREAD_BLOCK,
    },
    ComponentRecipe {
        name: "file-dropzone",
        kind: RegistryItemKind::Block,
        description: "File upload dropzone block over nativeview_primitives::dropzone.",
        rel_path: "blocks/file_dropzone.rs",
        registry_deps: &["card", "badge", "button"],
        crate_deps: PRIM_DEPS,
        source: FILE_DROPZONE_BLOCK,
    },
    ComponentRecipe {
        name: "command-dialog",
        kind: RegistryItemKind::Block,
        description: "Cmd+K command palette dialog block composing dialog, input, and badge.",
        rel_path: "blocks/command_dialog.rs",
        registry_deps: &["dialog", "input", "badge"],
        crate_deps: UI_INPUT_DEPS,
        source: COMMAND_DIALOG_BLOCK,
    },
    // Reactive hooks (2)
    ComponentRecipe {
        name: "use-debounce",
        kind: RegistryItemKind::Hook,
        description: "Monotonic debounce state helper for text search and filters.",
        rel_path: "hooks/use_debounce.rs",
        registry_deps: &[],
        crate_deps: REACTIVE_DEPS,
        source: USE_DEBOUNCE_HOOK,
    },
    ComponentRecipe {
        name: "use-media-query",
        kind: RegistryItemKind::Hook,
        description: "Responsive viewport breakpoint matcher hook.",
        rel_path: "hooks/use_media_query.rs",
        registry_deps: &[],
        crate_deps: MEDIA_HOOK_DEPS,
        source: USE_MEDIA_QUERY_HOOK,
    },
    // Installable OKLCH theme packs (3)
    ComponentRecipe {
        name: "theme-shadcn-zinc",
        kind: RegistryItemKind::Theme,
        description: "Shadcn Neutral Zinc OKLCH theme pack and UiProvider wrapper.",
        rel_path: "themes/shadcn_zinc.rs",
        registry_deps: &[],
        crate_deps: THEME_PACK_DEPS,
        source: THEME_SHADCN_ZINC_TEMPLATE,
    },
    ComponentRecipe {
        name: "theme-rose",
        kind: RegistryItemKind::Theme,
        description: "OKLCH Rose accent theme pack and UiProvider wrapper.",
        rel_path: "themes/rose.rs",
        registry_deps: &[],
        crate_deps: THEME_PACK_DEPS,
        source: THEME_ROSE_TEMPLATE,
    },
    ComponentRecipe {
        name: "theme-emerald",
        kind: RegistryItemKind::Theme,
        description: "OKLCH Emerald accent theme pack and UiProvider wrapper.",
        rel_path: "themes/emerald.rs",
        registry_deps: &[],
        crate_deps: THEME_PACK_DEPS,
        source: THEME_EMERALD_TEMPLATE,
    },
    // Curated 120 Hz motion & visual effects pack (6)
    ComponentRecipe {
        name: "number-ticker",
        kind: RegistryItemKind::Effect,
        description: "120 Hz spring-driven numeric counter over nativeview-motion.",
        rel_path: "effects/number_ticker.rs",
        registry_deps: &[],
        crate_deps: MOTION_TICKER_DEPS,
        source: NUMBER_TICKER_EFFECT,
    },
    ComponentRecipe {
        name: "animated-tabs-pill",
        kind: RegistryItemKind::Effect,
        description: "Sliding-pill tabs indicator over copy-in tabs and nativeview-motion.",
        rel_path: "effects/animated_tabs_pill.rs",
        registry_deps: &["tabs"],
        crate_deps: MOTION_TABS_DEPS,
        source: ANIMATED_TABS_PILL_EFFECT,
    },
    ComponentRecipe {
        name: "marquee",
        kind: RegistryItemKind::Effect,
        description: "Continuous horizontal marquee strip with pause-on-hover.",
        rel_path: "effects/marquee.rs",
        registry_deps: &[],
        crate_deps: MARQUEE_DEPS,
        source: MARQUEE_EFFECT,
    },
    ComponentRecipe {
        name: "bento-grid",
        kind: RegistryItemKind::Effect,
        description: "Asymmetric multi-column Bento grid layout composing card.",
        rel_path: "effects/bento_grid.rs",
        registry_deps: &["card"],
        crate_deps: STYLE_TABLES_DEPS,
        source: BENTO_GRID_EFFECT,
    },
    ComponentRecipe {
        name: "shimmer-button",
        kind: RegistryItemKind::Effect,
        description: "High-contrast CTA shimmer button composing button.",
        rel_path: "effects/shimmer_button.rs",
        registry_deps: &["button"],
        crate_deps: SHIMMER_SPOTLIGHT_DEPS,
        source: SHIMMER_BUTTON_EFFECT,
    },
    ComponentRecipe {
        name: "spotlight-card",
        kind: RegistryItemKind::Effect,
        description: "Pointer-tracked spotlight card container composing card.",
        rel_path: "effects/spotlight_card.rs",
        registry_deps: &["card"],
        crate_deps: SHIMMER_SPOTLIGHT_DEPS,
        source: SPOTLIGHT_CARD_EFFECT,
    },
];

/// Looks up a built-in component recipe by name (case-insensitive ASCII, normalizing `-`/`_`).
pub fn find_recipe(name: &str) -> Option<&'static ComponentRecipe> {
    let norm = name.trim().replace('-', "_");
    BUILTIN_RECIPES.iter().find(|r| {
        r.name.eq_ignore_ascii_case(name.trim())
            || r.name.replace('-', "_").eq_ignore_ascii_case(&norm)
    })
}

/// Looks up a built-in item and converts it into a [`RegistryItem`].
pub fn find_builtin_item(name: &str) -> Option<RegistryItem> {
    find_recipe(name).map(|r| r.to_registry_item())
}

/// Returns the canonical names of all built-in recipes.
pub fn recipe_names() -> Vec<&'static str> {
    BUILTIN_RECIPES.iter().map(|r| r.name).collect()
}

/// Returns the closest built-in item name for a misspelled input using bounded edit distance.
pub fn suggest_item(input: &str) -> Option<&'static str> {
    let trimmed = input.trim();
    if !trimmed.is_ascii() || trimmed.len() > 64 {
        return None;
    }
    let mut lower = [0u8; 64];
    for (dst, &src) in lower.iter_mut().zip(trimmed.as_bytes()) {
        *dst = src.to_ascii_lowercase();
    }
    let query = std::str::from_utf8(&lower[..trimmed.len()]).ok()?;
    let names = recipe_names();
    closest_match(query, &names)
}
