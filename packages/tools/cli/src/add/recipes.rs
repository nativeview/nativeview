//! Built-in registry catalog of copy-in components and starter blocks for `nv add`.
//!
//! Zero embedded component template strings:
//! - Components are read directly from [`nativeview_ui::source::COMPONENT_SOURCES`] and rewritten
//!   for user crates by [`super::transform::render_ui_component_file`].
//! - Blocks, hooks, themes, and 120 Hz motion effects are read directly from the compiled
//!   workspace crate [`nativeview_blocks::source::BLOCK_SOURCES`].

use std::sync::LazyLock;

use nativeview_blocks::source::{BlockSource, BlockSourceKind, BLOCK_SOURCES};
use nativeview_style_syntax::closest_match;
use nativeview_ui::source::{ComponentSource, COMPONENT_SOURCES};

use super::registry::{RegistryFile, RegistryItem, RegistryItemKind, REGISTRY_SCHEMA_VERSION};
use super::transform::render_ui_component_file;

/// Backing source for a built-in [`ComponentRecipe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecipeSource {
    /// Real compiled component source from `nativeview-ui`.
    Ui(&'static ComponentSource),
    /// Real compiled block, hook, theme, or effect source from `nativeview-blocks`.
    Block(&'static BlockSource),
}

/// Static metadata for one built-in copy-in component, hook, theme, block, or effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentRecipe {
    /// Canonical lowercase item name (e.g. `"button"`, `"auth-card"`).
    pub name: &'static str,
    /// Item kind (`Component`, `Block`, `Hook`, `Theme`, or `Effect`).
    pub kind: RegistryItemKind,
    /// Concise one-line description displayed by `nv add --list`.
    pub description: &'static str,
    /// Transitive built-in registry dependencies installed before this item.
    pub registry_deps: &'static [&'static str],
    /// Cargo crates imported by the copied files.
    pub crate_deps: &'static [&'static str],
    /// Backing compiled source descriptor.
    pub source: RecipeSource,
}

impl ComponentRecipe {
    /// Converts this recipe entry into a versioned [`RegistryItem`], rendering any `nativeview-ui`
    /// component source cleanly for external user crates.
    #[must_use]
    pub fn to_registry_item(self) -> RegistryItem {
        let files = match self.source {
            RecipeSource::Ui(comp) => comp
                .files
                .iter()
                .map(|f| RegistryFile {
                    path: f.rel_path.to_owned(),
                    content: render_ui_component_file(comp, f),
                })
                .collect(),
            RecipeSource::Block(block) => vec![RegistryFile {
                path: block.rel_path.to_owned(),
                content: block.content.to_owned(),
            }],
        };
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
            files,
        }
    }
}

const UI_BASE_DEPS: &[&str] = &[
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-tables",
    "nativeview-ui",
    "nativeview-view",
];
const UI_ABI_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-tables",
    "nativeview-ui",
    "nativeview-view",
];
const UI_PRIM_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-interop",
    "nativeview-primitives",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-tables",
    "nativeview-ui",
    "nativeview-view",
];
const UI_MOTION_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-motion",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-tables",
    "nativeview-ui",
    "nativeview-view",
];

fn ui_crate_deps(name: &str) -> &'static [&'static str] {
    match name {
        "accordion" => UI_MOTION_DEPS,
        "sheet" | "hover_card" | "tooltip" | "toast" => UI_PRIM_DEPS,
        "button" | "switch" | "slider" | "tabs" | "dialog" | "popover" | "select"
        | "dropdown_menu" | "navbar" | "toolbar" | "radio_group" => UI_ABI_DEPS,
        _ => UI_BASE_DEPS,
    }
}

fn map_block_kind(kind: BlockSourceKind) -> RegistryItemKind {
    match kind {
        BlockSourceKind::Block => RegistryItemKind::Block,
        BlockSourceKind::Hook => RegistryItemKind::Hook,
        BlockSourceKind::Theme => RegistryItemKind::Theme,
        BlockSourceKind::Effect => RegistryItemKind::Effect,
    }
}

/// All 43 built-in copy-in components (24 from `nativeview-ui`), hooks (2), theme packs (3),
/// starter blocks (8), and 120 Hz motion/visual effects (6 from `nativeview-blocks`).
pub static BUILTIN_RECIPES: LazyLock<Vec<ComponentRecipe>> = LazyLock::new(|| {
    let mut recipes = Vec::with_capacity(COMPONENT_SOURCES.len() + BLOCK_SOURCES.len());
    for comp in COMPONENT_SOURCES {
        recipes.push(ComponentRecipe {
            name: comp.name,
            kind: RegistryItemKind::Component,
            description: comp.description,
            registry_deps: &[],
            crate_deps: ui_crate_deps(comp.name),
            source: RecipeSource::Ui(comp),
        });
    }
    for block in BLOCK_SOURCES {
        recipes.push(ComponentRecipe {
            name: block.name,
            kind: map_block_kind(block.kind),
            description: block.description,
            registry_deps: block.registry_deps,
            crate_deps: block.crate_deps,
            source: RecipeSource::Block(block),
        });
    }
    recipes
});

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
