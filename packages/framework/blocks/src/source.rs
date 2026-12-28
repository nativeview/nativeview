//! Compile-time source catalog exposing every compiled block, hook, theme pack, and motion/visual
//! effect in `nativeview-blocks` directly to `nv add` via `include_str!` (zero duplicated template
//! strings).

/// Complete catalog descriptor for one copyable item from `nativeview-blocks`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockSource {
    /// Canonical kebab-case item name (e.g. `"auth-card"`, `"use-debounce"`).
    pub name: &'static str,
    /// Item category (`"block"`, `"hook"`, `"theme"`, or `"effect"`).
    pub kind: &'static str,
    /// Concise one-line description for `nv add --list`.
    pub description: &'static str,
    /// Destination path relative to the target UI directory (e.g. `"blocks/auth_card.rs"`).
    pub rel_path: &'static str,
    /// Transitive built-in registry dependencies installed before this item.
    pub registry_deps: &'static [&'static str],
    /// Exact Rust source included directly from this compiled crate.
    pub content: &'static str,
}

/// All 20 compiled starter blocks (9), hooks (2), OKLCH theme packs (3), and motion/visual
/// effects (6).
pub const BLOCK_SOURCES: &[BlockSource] = &[
    // Starter blocks (9)
    BlockSource {
        name: "auth-card",
        kind: "block",
        description: "Sign-in card block composing card, input, and button.",
        rel_path: "blocks/auth_card.rs",
        registry_deps: &["card", "input", "button"],
        content: include_str!("blocks/auth_card.rs"),
    },
    BlockSource {
        name: "sidebar-shell",
        kind: "block",
        description: "Responsive sidebar + main workspace layout block composing SidebarLayout and Sidebar.",
        rel_path: "blocks/sidebar_shell.rs",
        registry_deps: &["sidebar"],
        content: include_str!("blocks/sidebar_shell.rs"),
    },
    BlockSource {
        name: "settings-panel",
        kind: "block",
        description: "Preferences settings card block composing card, switch, and button.",
        rel_path: "blocks/settings_panel.rs",
        registry_deps: &["card", "switch", "button"],
        content: include_str!("blocks/settings_panel.rs"),
    },
    BlockSource {
        name: "dashboard-shell",
        kind: "block",
        description: "KPI dashboard workspace block composing sidebar-shell, card, and badge.",
        rel_path: "blocks/dashboard_shell.rs",
        registry_deps: &["sidebar-shell", "card", "badge"],
        content: include_str!("blocks/dashboard_shell.rs"),
    },
    BlockSource {
        name: "data-table-view",
        kind: "block",
        description: "Searchable data-table view block composing card, input, badge, and button.",
        rel_path: "blocks/data_table_view.rs",
        registry_deps: &["card", "input", "badge", "button"],
        content: include_str!("blocks/data_table_view.rs"),
    },
    BlockSource {
        name: "ai-chat-thread",
        kind: "block",
        description: "AI-agent chat thread block with transcript, status badge, and composer.",
        rel_path: "blocks/ai_chat_thread.rs",
        registry_deps: &["card", "badge", "input", "button"],
        content: include_str!("blocks/ai_chat_thread.rs"),
    },
    BlockSource {
        name: "file-dropzone",
        kind: "block",
        description: "File upload dropzone block over nativeview_primitives::dropzone.",
        rel_path: "blocks/file_dropzone.rs",
        registry_deps: &["card", "badge", "button"],
        content: include_str!("blocks/file_dropzone.rs"),
    },
    BlockSource {
        name: "command-dialog",
        kind: "block",
        description: "Cmd+K command palette dialog block composing dialog, input, badge, and button.",
        rel_path: "blocks/command_dialog.rs",
        registry_deps: &["dialog", "input", "badge", "button"],
        content: include_str!("blocks/command_dialog.rs"),
    },
    BlockSource {
        name: "pricing-card",
        kind: "block",
        description: "Conversion-focused pricing card block composing card, animated-tabs-pill, number-ticker, collapsible, badge, and button.",
        rel_path: "blocks/pricing_card.rs",
        registry_deps: &[
            "card",
            "badge",
            "button",
            "collapsible",
            "animated-tabs-pill",
            "number-ticker",
        ],
        content: include_str!("blocks/pricing_card.rs"),
    },
    // Reactive hooks (2)
    BlockSource {
        name: "use-debounce",
        kind: "hook",
        description: "Monotonic debounce state helper for text search and filters.",
        rel_path: "hooks/use_debounce.rs",
        registry_deps: &[],
        content: include_str!("hooks/use_debounce.rs"),
    },
    BlockSource {
        name: "use-media-query",
        kind: "hook",
        description: "Responsive viewport breakpoint matcher hook.",
        rel_path: "hooks/use_media_query.rs",
        registry_deps: &[],
        content: include_str!("hooks/use_media_query.rs"),
    },
    // Installable OKLCH theme packs (3)
    BlockSource {
        name: "theme-shadcn-zinc",
        kind: "theme",
        description: "Shadcn Neutral Zinc OKLCH theme pack and UiProvider wrapper.",
        rel_path: "themes/shadcn_zinc.rs",
        registry_deps: &[],
        content: include_str!("themes/shadcn_zinc.rs"),
    },
    BlockSource {
        name: "theme-rose",
        kind: "theme",
        description: "OKLCH Rose accent theme pack and UiProvider wrapper.",
        rel_path: "themes/rose.rs",
        registry_deps: &[],
        content: include_str!("themes/rose.rs"),
    },
    BlockSource {
        name: "theme-emerald",
        kind: "theme",
        description: "OKLCH Emerald accent theme pack and UiProvider wrapper.",
        rel_path: "themes/emerald.rs",
        registry_deps: &[],
        content: include_str!("themes/emerald.rs"),
    },
    // Motion & visual effects (6)
    BlockSource {
        name: "number-ticker",
        kind: "effect",
        description: "Spring-driven numeric counter over nativeview-motion with timer loop.",
        rel_path: "effects/number_ticker.rs",
        registry_deps: &[],
        content: include_str!("effects/number_ticker.rs"),
    },
    BlockSource {
        name: "animated-tabs-pill",
        kind: "effect",
        description: "Sliding-pill tabs indicator over TabsRoot, Badge, and nativeview-motion.",
        rel_path: "effects/animated_tabs_pill.rs",
        registry_deps: &["tabs", "badge"],
        content: include_str!("effects/animated_tabs_pill.rs"),
    },
    BlockSource {
        name: "marquee",
        kind: "effect",
        description: "Measured dual-track continuous horizontal marquee strip with RTL, reverse, pause-on-hover, and reduced-motion support.",
        rel_path: "effects/marquee.rs",
        registry_deps: &[],
        content: include_str!("effects/marquee.rs"),
    },
    BlockSource {
        name: "bento-grid",
        kind: "effect",
        description: "Asymmetric multi-column Bento grid layout composing card.",
        rel_path: "effects/bento_grid.rs",
        registry_deps: &["card"],
        content: include_str!("effects/bento_grid.rs"),
    },
    BlockSource {
        name: "shimmer-button",
        kind: "effect",
        description: "High-contrast CTA shimmer button composing button.",
        rel_path: "effects/shimmer_button.rs",
        registry_deps: &["button"],
        content: include_str!("effects/shimmer_button.rs"),
    },
    BlockSource {
        name: "spotlight-card",
        kind: "effect",
        description: "Pointer-tracked spotlight card container composing card.",
        rel_path: "effects/spotlight_card.rs",
        registry_deps: &["card"],
        content: include_str!("effects/spotlight_card.rs"),
    },
];
