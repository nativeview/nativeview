//! Built-in registry catalog of copy-in components and multi-component starter blocks for `nv add`.

use nativeview_style_syntax::closest_match;

use super::registry::{RegistryFile, RegistryItem, RegistryItemKind, REGISTRY_SCHEMA_VERSION};
use super::templates_blocks::{AUTH_CARD_BLOCK, SETTINGS_PANEL_BLOCK, SIDEBAR_SHELL_BLOCK};
use super::templates_core::{
    BADGE_TEMPLATE, BUTTON_TEMPLATE, CARD_TEMPLATE, CHECKBOX_TEMPLATE, GAUGE_TEMPLATE,
    INPUT_TEMPLATE, PROGRESS_TEMPLATE, SEPARATOR_TEMPLATE, SWITCH_TEMPLATE,
};
use super::templates_interactive::{
    ACCORDION_TEMPLATE, COLLAPSIBLE_TEMPLATE, NAVBAR_TEMPLATE, RADIO_GROUP_TEMPLATE,
    SLIDER_TEMPLATE, TABS_TEMPLATE, TOOLBAR_TEMPLATE,
};
use super::templates_overlay::{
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

const PRIM_DEPS: &[&str] = &["nativeview-primitives", "nativeview-style", "nativeview-view"];
const STYLE_DEPS: &[&str] = &["nativeview-style", "nativeview-view"];
const UI_INPUT_DEPS: &[&str] = &["nativeview-ui", "nativeview-style", "nativeview-view"];

/// All 27 built-in copy-in components (24) and starter blocks (3) shipped with `nv add`.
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
        crate_deps: STYLE_DEPS,
        source: SEPARATOR_TEMPLATE,
    },
    ComponentRecipe {
        name: "progress",
        kind: RegistryItemKind::Component,
        description: "Determinate progress bar with reactive width fill and ARIA progressbar role.",
        rel_path: "progress.rs",
        registry_deps: &[],
        crate_deps: STYLE_DEPS,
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
        crate_deps: PRIM_DEPS,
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
        crate_deps: STYLE_DEPS,
        source: NAVBAR_TEMPLATE,
    },
    ComponentRecipe {
        name: "toolbar",
        kind: RegistryItemKind::Component,
        description: "Horizontal action toolbar with ARIA toolbar role.",
        rel_path: "toolbar.rs",
        registry_deps: &[],
        crate_deps: STYLE_DEPS,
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
        crate_deps: PRIM_DEPS,
        source: TOOLTIP_TEMPLATE,
    },
    ComponentRecipe {
        name: "hover_card",
        kind: RegistryItemKind::Component,
        description: "Compound HoverCard over nativeview_primitives::hover_card.",
        rel_path: "hover_card.rs",
        registry_deps: &[],
        crate_deps: PRIM_DEPS,
        source: HOVER_CARD_TEMPLATE,
    },
    ComponentRecipe {
        name: "toast",
        kind: RegistryItemKind::Component,
        description: "Accessible ToastCard surface with polite live-region semantics.",
        rel_path: "toast.rs",
        registry_deps: &[],
        crate_deps: STYLE_DEPS,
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
