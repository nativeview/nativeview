//! Registry of built-in copy-in component recipes for `nv add`.

use nativeview_style_syntax::closest_match;

use super::templates_core::{
    BADGE_TEMPLATE, BUTTON_TEMPLATE, CARD_TEMPLATE, INPUT_TEMPLATE, SWITCH_TEMPLATE,
};
use super::templates_overlay::{
    CHECKBOX_TEMPLATE, DIALOG_TEMPLATE, SELECT_TEMPLATE, TABS_TEMPLATE,
};

/// Metadata and Rust source template for one built-in copy-in component recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentRecipe {
    /// Canonical lowercase module/component name (for example `"button"`).
    pub name: &'static str,
    /// Concise one-line description displayed by `nv add --list`.
    pub description: &'static str,
    /// Self-contained Rust module source written to `<dir>/<name>.rs`.
    pub source: &'static str,
}

/// All built-in copy-in component recipes shipped with `nv add`.
pub const BUILTIN_RECIPES: &[ComponentRecipe] = &[
    ComponentRecipe {
        name: "button",
        description: "Push button recipe wrapping nativeview_ui::Pressable with variant, size, and loading slots.",
        source: BUTTON_TEMPLATE,
    },
    ComponentRecipe {
        name: "badge",
        description: "Status and label badge recipe with semantic tone and subtle surface variants.",
        source: BADGE_TEMPLATE,
    },
    ComponentRecipe {
        name: "card",
        description: "Structured card container recipe with root, header, title, description, body, and footer slots.",
        source: CARD_TEMPLATE,
    },
    ComponentRecipe {
        name: "input",
        description: "Text field recipe wrapping nativeview_ui::Input with size and invalid-state variants.",
        source: INPUT_TEMPLATE,
    },
    ComponentRecipe {
        name: "dialog",
        description: "Modal dialog recipe wrapping nativeview_ui::Dialog with surface, header, body, and footer slots.",
        source: DIALOG_TEMPLATE,
    },
    ComponentRecipe {
        name: "tabs",
        description: "Tabbed interface recipe wrapping nativeview_ui::TabsRoot, TabList, TabTrigger, and TabPanel.",
        source: TABS_TEMPLATE,
    },
    ComponentRecipe {
        name: "switch",
        description: "Boolean toggle switch recipe wrapping nativeview_ui::Switch with size variants.",
        source: SWITCH_TEMPLATE,
    },
    ComponentRecipe {
        name: "checkbox",
        description: "Checkable control recipe wrapping nativeview_ui::Checkbox with size and invalid-state variants.",
        source: CHECKBOX_TEMPLATE,
    },
    ComponentRecipe {
        name: "select",
        description: "Dropdown select recipe wrapping nativeview_ui::Select with trigger and container slots.",
        source: SELECT_TEMPLATE,
    },
];

/// Looks up a built-in component recipe by name (case-insensitive ASCII).
pub fn find_recipe(name: &str) -> Option<&'static ComponentRecipe> {
    BUILTIN_RECIPES
        .iter()
        .find(|r| r.name.eq_ignore_ascii_case(name))
}

/// Returns the canonical names of all built-in recipes.
pub fn recipe_names() -> Vec<&'static str> {
    BUILTIN_RECIPES.iter().map(|r| r.name).collect()
}

/// Returns the closest built-in recipe name for a misspelled input using bounded edit distance.
pub fn suggest_recipe(input: &str) -> Option<&'static str> {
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
