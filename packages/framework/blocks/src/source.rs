//! Compile-time source catalog exposing every compiled block, hook, theme pack, and motion/visual
//! effect in `nativeview-blocks` directly to `nv add` via `include_str!` (zero duplicated template
//! strings).

/// Category of an item in [`BLOCK_SOURCES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockSourceKind {
    /// Multi-component page or layout block (`blocks/*.rs`).
    Block,
    /// Composable reactive hook (`hooks/*.rs`).
    Hook,
    /// OKLCH theme pack (`themes/*.rs`).
    Theme,
    /// 120 Hz motion or visual effect (`effects/*.rs`).
    Effect,
}

/// Complete catalog descriptor for one copyable item from `nativeview-blocks`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockSource {
    /// Canonical kebab-case item name (e.g. `"auth-card"`, `"use-debounce"`).
    pub name: &'static str,
    /// Item category.
    pub kind: BlockSourceKind,
    /// Concise one-line description for `nv add --list`.
    pub description: &'static str,
    /// Destination path relative to the target UI directory (e.g. `"blocks/auth_card.rs"`).
    pub rel_path: &'static str,
    /// Transitive built-in registry dependencies installed before this item.
    pub registry_deps: &'static [&'static str],
    /// Cargo crates imported by this source file.
    pub crate_deps: &'static [&'static str],
    /// Exact Rust source included directly from this compiled crate.
    pub content: &'static str,
}

const UI_BLOCK_DEPS: &[&str] = &[
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-ui",
    "nativeview-view",
];
const UI_STYLE_DEPS: &[&str] = &["nativeview-style", "nativeview-ui", "nativeview-view"];
const DROPZONE_DEPS: &[&str] = &[
    "nativeview-primitives",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-ui",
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
    "nativeview-ui",
    "nativeview-view",
];
const MARQUEE_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-view",
];
const BENTO_DEPS: &[&str] = &[
    "nativeview-style",
    "nativeview-tables",
    "nativeview-ui",
    "nativeview-view",
];
const SHIMMER_SPOTLIGHT_DEPS: &[&str] = &[
    "nativeview-abi",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-tables",
    "nativeview-ui",
    "nativeview-view",
];

/// All 19 compiled starter blocks (8), hooks (2), OKLCH theme packs (3), and 120 Hz motion/visual
/// effects (6).
pub const BLOCK_SOURCES: &[BlockSource] = &[
    // Starter blocks (8)
    BlockSource {
        name: "auth-card",
        kind: BlockSourceKind::Block,
        description: "Sign-in card block composing card, input, and button.",
        rel_path: "blocks/auth_card.rs",
        registry_deps: &["card", "input", "button"],
        crate_deps: UI_BLOCK_DEPS,
        content: include_str!("blocks/auth_card.rs"),
    },
    BlockSource {
        name: "sidebar-shell",
        kind: BlockSourceKind::Block,
        description: "Responsive sidebar + main workspace layout block composing separator.",
        rel_path: "blocks/sidebar_shell.rs",
        registry_deps: &["separator"],
        crate_deps: UI_STYLE_DEPS,
        content: include_str!("blocks/sidebar_shell.rs"),
    },
    BlockSource {
        name: "settings-panel",
        kind: BlockSourceKind::Block,
        description: "Preferences settings card block composing card, switch, and button.",
        rel_path: "blocks/settings_panel.rs",
        registry_deps: &["card", "switch", "button"],
        crate_deps: UI_BLOCK_DEPS,
        content: include_str!("blocks/settings_panel.rs"),
    },
    BlockSource {
        name: "dashboard-shell",
        kind: BlockSourceKind::Block,
        description: "KPI dashboard workspace block composing sidebar-shell, card, and badge.",
        rel_path: "blocks/dashboard_shell.rs",
        registry_deps: &["sidebar-shell", "card", "badge"],
        crate_deps: UI_STYLE_DEPS,
        content: include_str!("blocks/dashboard_shell.rs"),
    },
    BlockSource {
        name: "data-table-view",
        kind: BlockSourceKind::Block,
        description: "Searchable data-table view block composing card, input, badge, and button.",
        rel_path: "blocks/data_table_view.rs",
        registry_deps: &["card", "input", "badge", "button"],
        crate_deps: UI_BLOCK_DEPS,
        content: include_str!("blocks/data_table_view.rs"),
    },
    BlockSource {
        name: "ai-chat-thread",
        kind: BlockSourceKind::Block,
        description: "AI-agent chat thread block with transcript, status badge, and composer.",
        rel_path: "blocks/ai_chat_thread.rs",
        registry_deps: &["card", "badge", "input", "button"],
        crate_deps: UI_BLOCK_DEPS,
        content: include_str!("blocks/ai_chat_thread.rs"),
    },
    BlockSource {
        name: "file-dropzone",
        kind: BlockSourceKind::Block,
        description: "File upload dropzone block over nativeview_primitives::dropzone.",
        rel_path: "blocks/file_dropzone.rs",
        registry_deps: &["card", "badge", "button"],
        crate_deps: DROPZONE_DEPS,
        content: include_str!("blocks/file_dropzone.rs"),
    },
    BlockSource {
        name: "command-dialog",
        kind: BlockSourceKind::Block,
        description: "Cmd+K command palette dialog block composing dialog, input, and badge.",
        rel_path: "blocks/command_dialog.rs",
        registry_deps: &["dialog", "input", "badge"],
        crate_deps: UI_BLOCK_DEPS,
        content: include_str!("blocks/command_dialog.rs"),
    },
    // Reactive hooks (2)
    BlockSource {
        name: "use-debounce",
        kind: BlockSourceKind::Hook,
        description: "Monotonic debounce state helper for text search and filters.",
        rel_path: "hooks/use_debounce.rs",
        registry_deps: &[],
        crate_deps: REACTIVE_DEPS,
        content: include_str!("hooks/use_debounce.rs"),
    },
    BlockSource {
        name: "use-media-query",
        kind: BlockSourceKind::Hook,
        description: "Responsive viewport breakpoint matcher hook.",
        rel_path: "hooks/use_media_query.rs",
        registry_deps: &[],
        crate_deps: MEDIA_HOOK_DEPS,
        content: include_str!("hooks/use_media_query.rs"),
    },
    // Installable OKLCH theme packs (3)
    BlockSource {
        name: "theme-shadcn-zinc",
        kind: BlockSourceKind::Theme,
        description: "Shadcn Neutral Zinc OKLCH theme pack and UiProvider wrapper.",
        rel_path: "themes/shadcn_zinc.rs",
        registry_deps: &[],
        crate_deps: THEME_PACK_DEPS,
        content: include_str!("themes/shadcn_zinc.rs"),
    },
    BlockSource {
        name: "theme-rose",
        kind: BlockSourceKind::Theme,
        description: "OKLCH Rose accent theme pack and UiProvider wrapper.",
        rel_path: "themes/rose.rs",
        registry_deps: &[],
        crate_deps: THEME_PACK_DEPS,
        content: include_str!("themes/rose.rs"),
    },
    BlockSource {
        name: "theme-emerald",
        kind: BlockSourceKind::Theme,
        description: "OKLCH Emerald accent theme pack and UiProvider wrapper.",
        rel_path: "themes/emerald.rs",
        registry_deps: &[],
        crate_deps: THEME_PACK_DEPS,
        content: include_str!("themes/emerald.rs"),
    },
    // Curated 120 Hz motion & visual effects (6)
    BlockSource {
        name: "number-ticker",
        kind: BlockSourceKind::Effect,
        description: "120 Hz spring-driven numeric counter over nativeview-motion.",
        rel_path: "effects/number_ticker.rs",
        registry_deps: &[],
        crate_deps: MOTION_TICKER_DEPS,
        content: include_str!("effects/number_ticker.rs"),
    },
    BlockSource {
        name: "animated-tabs-pill",
        kind: BlockSourceKind::Effect,
        description: "Sliding-pill tabs indicator over TabsRoot and nativeview-motion.",
        rel_path: "effects/animated_tabs_pill.rs",
        registry_deps: &["tabs"],
        crate_deps: MOTION_TABS_DEPS,
        content: include_str!("effects/animated_tabs_pill.rs"),
    },
    BlockSource {
        name: "marquee",
        kind: BlockSourceKind::Effect,
        description: "Continuous horizontal marquee strip with pause-on-hover.",
        rel_path: "effects/marquee.rs",
        registry_deps: &[],
        crate_deps: MARQUEE_DEPS,
        content: include_str!("effects/marquee.rs"),
    },
    BlockSource {
        name: "bento-grid",
        kind: BlockSourceKind::Effect,
        description: "Asymmetric multi-column Bento grid layout composing card.",
        rel_path: "effects/bento_grid.rs",
        registry_deps: &["card"],
        crate_deps: BENTO_DEPS,
        content: include_str!("effects/bento_grid.rs"),
    },
    BlockSource {
        name: "shimmer-button",
        kind: BlockSourceKind::Effect,
        description: "High-contrast CTA shimmer button composing button.",
        rel_path: "effects/shimmer_button.rs",
        registry_deps: &["button"],
        crate_deps: SHIMMER_SPOTLIGHT_DEPS,
        content: include_str!("effects/shimmer_button.rs"),
    },
    BlockSource {
        name: "spotlight-card",
        kind: BlockSourceKind::Effect,
        description: "Pointer-tracked spotlight card container composing card.",
        rel_path: "effects/spotlight_card.rs",
        registry_deps: &["card"],
        crate_deps: SHIMMER_SPOTLIGHT_DEPS,
        content: include_str!("effects/spotlight_card.rs"),
    },
];

/// Looks up a block/hook/theme/effect source entry by name (ASCII case-insensitive, normalizing
/// `-` and `_`).
#[must_use]
pub fn find_block_source(name: &str) -> Option<&'static BlockSource> {
    let norm = name.trim().replace('-', "_");
    BLOCK_SOURCES.iter().find(|b| {
        b.name.eq_ignore_ascii_case(name.trim())
            || b.name.replace('-', "_").eq_ignore_ascii_case(&norm)
    })
}
