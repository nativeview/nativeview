//! Compile-time source catalog exposing `nativeview-ui`'s real component and recipe source files
//! to `nv add` and Studio copy-from-library workflows without duplicating a single template string.
//!
//! Enabled strictly via the opt-in `source-catalog` feature (default off so apps pay zero bytes).

/// One source file belonging to a copyable `nativeview-ui` component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceFile {
    /// Path relative to the component target inside the user's UI directory (e.g. `"button.rs"` or
    /// `"sheet/parts.rs"`).
    pub rel_path: &'static str,
    /// Original Rust source path inside `packages/framework/ui/src/`.
    pub origin_path: &'static str,
    /// Exact Rust source contents included directly from this crate.
    pub content: &'static str,
}

/// Current `nativeview-ui` crate version recorded in copied-item origin metadata.
pub const UI_CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// One recipe source file inside `packages/framework/ui/src/recipes/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecipeSourceFile {
    /// Original Rust source path inside `packages/framework/ui/src/`.
    pub origin_path: &'static str,
    /// Exact Rust source contents included directly from this crate.
    pub content: &'static str,
}

/// Complete catalog descriptor for one copyable `nativeview-ui` component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentSource {
    /// Canonical lowercase item name (e.g. `"button"`, `"dropdown_menu"`).
    pub name: &'static str,
    /// Concise one-line description for `nv add --list`.
    pub description: &'static str,
    /// Associated `recipe!` struct name in `nativeview_ui::recipes` (if any), embedded as a
    /// `recipe! { pub struct <Name> for nativeview_ui::recipes::<Name> { ... } }` override.
    pub recipe_name: Option<&'static str>,
    /// Optional single-item filter when the origin file defines more than one component (e.g.
    /// `"Checkbox"` or `"Switch"` from `components/inputs/forms.rs`).
    pub item_filter: Option<&'static str>,
    /// When `Some(reason)`, Studio copy-on-first-edit refuses automatic copying of this component
    /// (while `nv add` and recipe-level class overrides remain available).
    pub non_copyable_reason: Option<&'static str>,
    /// Source files copied into the target UI directory.
    pub files: &'static [SourceFile],
}

/// All recipe module source files in `nativeview-ui` with their crate-relative origin paths.
pub const RECIPE_SOURCES: &[RecipeSourceFile] = &[
    RecipeSourceFile {
        origin_path: "recipes/controls.rs",
        content: include_str!("recipes/controls.rs"),
    },
    RecipeSourceFile {
        origin_path: "recipes/data.rs",
        content: include_str!("recipes/data.rs"),
    },
    RecipeSourceFile {
        origin_path: "recipes/feedback.rs",
        content: include_str!("recipes/feedback.rs"),
    },
    RecipeSourceFile {
        origin_path: "recipes/forms.rs",
        content: include_str!("recipes/forms.rs"),
    },
    RecipeSourceFile {
        origin_path: "recipes/navigation.rs",
        content: include_str!("recipes/navigation.rs"),
    },
    RecipeSourceFile {
        origin_path: "recipes/overlays.rs",
        content: include_str!("recipes/overlays.rs"),
    },
    RecipeSourceFile {
        origin_path: "recipes/sheets.rs",
        content: include_str!("recipes/sheets.rs"),
    },
];

/// All recipe module source files in `nativeview-ui`.
pub const RECIPE_FILES: &[&str] = &[
    RECIPE_SOURCES[0].content,
    RECIPE_SOURCES[1].content,
    RECIPE_SOURCES[2].content,
    RECIPE_SOURCES[3].content,
    RECIPE_SOURCES[4].content,
    RECIPE_SOURCES[5].content,
    RECIPE_SOURCES[6].content,
];

/// Every copyable component shipped by `nativeview-ui`, backed directly by the real compiled
/// `.rs` files in `packages/framework/ui/src/components/`.
pub const COMPONENT_SOURCES: &[ComponentSource] = &[
    ComponentSource {
        name: "button",
        description: "Styled Button over nativeview-ui::Pressable with ButtonRecipe variants and native leaf switching.",
        recipe_name: Some("ButtonRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "button.rs",
            origin_path: "components/inputs/actions/button.rs",
            content: include_str!("components/inputs/actions/button.rs"),
        }],
    },
    ComponentSource {
        name: "badge",
        description: "Status and label Badge with semantic tone and subtle hairline variants.",
        recipe_name: Some("BadgeRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "badge.rs",
            origin_path: "components/inputs/actions/badge.rs",
            content: include_str!("components/inputs/actions/badge.rs"),
        }],
    },
    ComponentSource {
        name: "card",
        description: "Compound Card (Card, CardHeader, CardTitle, CardDescription, CardContent, CardFooter).",
        recipe_name: Some("CardRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "card.rs",
            origin_path: "components/layout/card.rs",
            content: include_str!("components/layout/card.rs"),
        }],
    },
    ComponentSource {
        name: "input",
        description: "Accessible themed text Input with label, helper/error text, and invalid-state ring.",
        recipe_name: Some("InputRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "input.rs",
            origin_path: "components/inputs/input.rs",
            content: include_str!("components/inputs/input.rs"),
        }],
    },
    ComponentSource {
        name: "pin_input",
        description: "Styled PIN / OTP input (PinInput / OtpInput) with Boxes and GroupedPills variants, rolling digits, and gliding focus ring.",
        recipe_name: Some("PinInputRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "pin_input.rs",
            origin_path: "components/inputs/pin_input/mod.rs",
            content: include_str!("components/inputs/pin_input/mod.rs"),
        }],
    },
    ComponentSource {
        name: "separator",
        description: "Horizontal or vertical visual Separator with ARIA separator semantics.",
        recipe_name: Some("SeparatorRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "separator.rs",
            origin_path: "components/layout/separator.rs",
            content: include_str!("components/layout/separator.rs"),
        }],
    },
    ComponentSource {
        name: "progress",
        description: "Determinate, indeterminate, or timer Progress indicator (nv.progress).",
        recipe_name: Some("ProgressRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "progress.rs",
            origin_path: "components/primitives/progress.rs",
            content: include_str!("components/primitives/progress.rs"),
        }],
    },
    ComponentSource {
        name: "gauge",
        description: "Bounded circular or linear Gauge display (nv.gauge).",
        recipe_name: Some("GaugeRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "gauge.rs",
            origin_path: "components/primitives/gauge.rs",
            content: include_str!("components/primitives/gauge.rs"),
        }],
    },
    ComponentSource {
        name: "checkbox",
        description: "Tri-state Checkbox with Space-only toggle, form binding, and native leaf presentation.",
        recipe_name: Some("CheckboxRecipe"),
        item_filter: Some("Checkbox"),
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "checkbox.rs",
            origin_path: "components/inputs/forms.rs",
            content: include_str!("components/inputs/forms.rs"),
        }],
    },
    ComponentSource {
        name: "switch",
        description: "Accessible toggle Switch with haptics, tint, form binding, and native leaf presentation.",
        recipe_name: Some("SwitchRecipe"),
        item_filter: Some("Switch"),
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "switch.rs",
            origin_path: "components/inputs/forms.rs",
            content: include_str!("components/inputs/forms.rs"),
        }],
    },
    ComponentSource {
        name: "radio_group",
        description: "Accessible RadioGroup with roving arrow navigation and form binding.",
        recipe_name: Some("RadioGroupRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "radio_group.rs",
            origin_path: "components/inputs/radio.rs",
            content: include_str!("components/inputs/radio.rs"),
        }],
    },
    ComponentSource {
        name: "slider",
        description: "Accessible Slider with pointer capture, fluid stretch, tick snapping, and keyboard map.",
        recipe_name: Some("SliderRecipe"),
        item_filter: None,
        non_copyable_reason: Some(
            "Slider is a multi-file interactive gesture/fluid engine and cannot be auto-copied on first edit; edit SliderRecipe classes for styling overrides or run `nv add slider` explicitly",
        ),
        files: &[
            SourceFile {
                rel_path: "slider/mod.rs",
                origin_path: "components/inputs/slider/mod.rs",
                content: include_str!("components/inputs/slider/mod.rs"),
            },
            SourceFile {
                rel_path: "slider/fluid.rs",
                origin_path: "components/inputs/slider/fluid.rs",
                content: include_str!("components/inputs/slider/fluid.rs"),
            },
            SourceFile {
                rel_path: "slider/state.rs",
                origin_path: "components/inputs/slider/state.rs",
                content: include_str!("components/inputs/slider/state.rs"),
            },
        ],
    },
    ComponentSource {
        name: "range_slider",
        description: "Accessible dual-thumb RangeSlider with pointer capture, stacked-thumb tie-breaking, and form fields.",
        recipe_name: Some("SliderRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "range_slider.rs",
            origin_path: "components/inputs/range_slider.rs",
            content: include_str!("components/inputs/range_slider.rs"),
        }],
    },
    ComponentSource {
        name: "collapsible",
        description: "Accessible Collapsible disclosure container with animated reveal.",
        recipe_name: Some("CollapsibleRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "collapsible.rs",
            origin_path: "components/layout/collapsible.rs",
            content: include_str!("components/layout/collapsible.rs"),
        }],
    },
    ComponentSource {
        name: "accordion",
        description: "Spring-driven Disclosure and Accordion / AccordionItem components.",
        recipe_name: Some("AccordionRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "accordion.rs",
            origin_path: "components/layout/disclosure.rs",
            content: include_str!("components/layout/disclosure.rs"),
        }],
    },
    ComponentSource {
        name: "tabs",
        description: "Compound Tabs (TabsRoot, TabList, TabTrigger, TabPanel) sharing nativeview_ui::parts::TabsContext.",
        recipe_name: Some("TabsRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[
            SourceFile { rel_path: "tabs/mod.rs", origin_path: "components/layout/tabs/mod.rs", content: include_str!("components/layout/tabs/mod.rs") },
            SourceFile { rel_path: "tabs/trigger.rs", origin_path: "components/layout/tabs/trigger.rs", content: include_str!("components/layout/tabs/trigger.rs") },
            SourceFile { rel_path: "tabs/panel.rs", origin_path: "components/layout/tabs/panel.rs", content: include_str!("components/layout/tabs/panel.rs") },
        ],
    },
    ComponentSource {
        name: "navbar",
        description: "Top navigation bar landmark with safe-area awareness and leading/trailing slots.",
        recipe_name: Some("NavbarRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "navbar.rs",
            origin_path: "components/layout/navbar.rs",
            content: include_str!("components/layout/navbar.rs"),
        }],
    },
    ComponentSource {
        name: "toolbar",
        description: "Horizontal or vertical action Toolbar and ToolbarGroup with roving focus.",
        recipe_name: Some("ToolbarRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "toolbar.rs",
            origin_path: "components/layout/toolbar.rs",
            content: include_str!("components/layout/toolbar.rs"),
        }],
    },
    ComponentSource {
        name: "dialog",
        description: "Modal Dialog and Modal with focus trap, shortcut barrier, and native <dialog> top-layer.",
        recipe_name: Some("DialogRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "dialog.rs",
            origin_path: "components/overlays/dialog.rs",
            content: include_str!("components/overlays/dialog.rs"),
        }],
    },
    ComponentSource {
        name: "popover",
        description: "Anchored top-layer Popover with viewport clamping and Escape dismissal.",
        recipe_name: Some("PopoverRecipe"),
        item_filter: Some("Popover"),
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "popover.rs",
            origin_path: "components/overlays/mod.rs",
            content: include_str!("components/overlays/mod.rs"),
        }],
    },
    ComponentSource {
        name: "sheet",
        description: "Edge-anchored Sheet with spring physics, drag-to-dismiss, detents, and SheetDock.",
        recipe_name: Some("SheetRecipe"),
        item_filter: None,
        non_copyable_reason: Some(
            "Sheet is a multi-file spring/docking overlay engine and cannot be auto-copied on first edit; edit SheetRecipe classes for styling overrides or run `nv add sheet` explicitly",
        ),
        files: &[
            SourceFile {
                rel_path: "sheet/mod.rs",
                origin_path: "components/overlays/sheet/mod.rs",
                content: include_str!("components/overlays/sheet/mod.rs"),
            },
            SourceFile {
                rel_path: "sheet/chrome.rs",
                origin_path: "components/overlays/sheet/chrome.rs",
                content: include_str!("components/overlays/sheet/chrome.rs"),
            },
            SourceFile {
                rel_path: "sheet/dock/mod.rs",
                origin_path: "components/overlays/sheet/dock/mod.rs",
                content: include_str!("components/overlays/sheet/dock/mod.rs"),
            },
            SourceFile {
                rel_path: "sheet/dock/metrics.rs",
                origin_path: "components/overlays/sheet/dock/metrics.rs",
                content: include_str!("components/overlays/sheet/dock/metrics.rs"),
            },
            SourceFile {
                rel_path: "sheet/dock/morph.rs",
                origin_path: "components/overlays/sheet/dock/morph.rs",
                content: include_str!("components/overlays/sheet/dock/morph.rs"),
            },
            SourceFile {
                rel_path: "sheet/floating.rs",
                origin_path: "components/overlays/sheet/floating.rs",
                content: include_str!("components/overlays/sheet/floating.rs"),
            },
            SourceFile {
                rel_path: "sheet/lifecycle.rs",
                origin_path: "components/overlays/sheet/lifecycle.rs",
                content: include_str!("components/overlays/sheet/lifecycle.rs"),
            },
            SourceFile {
                rel_path: "sheet/parts.rs",
                origin_path: "components/overlays/sheet/parts.rs",
                content: include_str!("components/overlays/sheet/parts.rs"),
            },
        ],
    },
    ComponentSource {
        name: "drawer",
        description: "Floating concentric Drawer over Sheet adapting to hardware display corners and Safari toolbars.",
        recipe_name: Some("SheetRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "drawer.rs",
            origin_path: "components/overlays/drawer.rs",
            content: include_str!("components/overlays/drawer.rs"),
        }],
    },
    ComponentSource {
        name: "rounded_screen",
        description: "Hardware-corner-aware RoundedScreen container clipping to DisplayCornerRadii and scoping overrides.",
        recipe_name: None,
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "rounded_screen.rs",
            origin_path: "components/layout/rounded_screen.rs",
            content: include_str!("components/layout/rounded_screen.rs"),
        }],
    },
    ComponentSource {
        name: "select",
        description: "Accessible Select combobox with typeahead, anchored listbox, and native leaf switching.",
        recipe_name: Some("SelectRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "select.rs",
            origin_path: "components/selection/select.rs",
            content: include_str!("components/selection/select.rs"),
        }],
    },
    ComponentSource {
        name: "dropdown_menu",
        description: "Anchored DropdownMenu with roving keyboard focus and cascading submenus.",
        recipe_name: Some("DropdownMenuRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "dropdown_menu.rs",
            origin_path: "components/overlays/dropdown/mod.rs",
            content: include_str!("components/overlays/dropdown/mod.rs"),
        }],
    },
    ComponentSource {
        name: "tooltip",
        description: "Accessible Tooltip with hover-intent warm group, focus triggers, and top-layer hint.",
        recipe_name: Some("TooltipRecipe"),
        item_filter: Some("Tooltip"),
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "tooltip.rs",
            origin_path: "components/feedback/tooltip.rs",
            content: include_str!("components/feedback/tooltip.rs"),
        }],
    },
    ComponentSource {
        name: "hover_card",
        description: "Anchored HoverCard with hover-intent delays and safe-polygon pointer travel.",
        recipe_name: Some("HoverCardRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "hover_card.rs",
            origin_path: "components/overlays/hover_card.rs",
            content: include_str!("components/overlays/hover_card.rs"),
        }],
    },
    ComponentSource {
        name: "toast",
        description: "Corner-stacked ToastViewport rendering live toasts from ToastProvider.",
        recipe_name: Some("ToastRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "toast.rs",
            origin_path: "components/feedback/toast/viewport.rs",
            content: include_str!("components/feedback/toast/viewport.rs"),
        }],
    },
    ComponentSource {
        name: "sidebar",
        description: "Responsive collapsible Sidebar with gliding active/hover indicators, nested subgroups, and icon-rail mode.",
        recipe_name: Some("SidebarRecipe"),
        item_filter: None,
        non_copyable_reason: Some(
            "Sidebar is a multi-file responsive navigation system and cannot be auto-copied on first edit; edit SidebarRecipe classes for styling overrides or run `nv add sidebar` explicitly",
        ),
        files: &[
            SourceFile {
                rel_path: "sidebar/mod.rs",
                origin_path: "components/layout/sidebar/mod.rs",
                content: include_str!("components/layout/sidebar/mod.rs"),
            },
            SourceFile {
                rel_path: "sidebar/shell.rs",
                origin_path: "components/layout/sidebar/shell.rs",
                content: include_str!("components/layout/sidebar/shell.rs"),
            },
            SourceFile {
                rel_path: "sidebar/chrome.rs",
                origin_path: "components/layout/sidebar/chrome.rs",
                content: include_str!("components/layout/sidebar/chrome.rs"),
            },
            SourceFile {
                rel_path: "sidebar/items.rs",
                origin_path: "components/layout/sidebar/items.rs",
                content: include_str!("components/layout/sidebar/items.rs"),
            },
            SourceFile {
                rel_path: "sidebar/subgroup.rs",
                origin_path: "components/layout/sidebar/subgroup.rs",
                content: include_str!("components/layout/sidebar/subgroup.rs"),
            },
        ],
    },
    ComponentSource {
        name: "skeleton",
        description: "Reduced-motion-safe Skeleton placeholder with Rect, Text, and Circle variants.",
        recipe_name: Some("SkeletonRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "skeleton.rs",
            origin_path: "components/feedback/skeleton.rs",
            content: include_str!("components/feedback/skeleton.rs"),
        }],
    },
    ComponentSource {
        name: "spinner",
        description: "Accessible status Spinner with reduced-motion fallback and theme-token tinting.",
        recipe_name: Some("SpinnerRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "spinner.rs",
            origin_path: "components/feedback/spinner.rs",
            content: include_str!("components/feedback/spinner.rs"),
        }],
    },
    ComponentSource {
        name: "empty_state",
        description: "Composable EmptyState layout for empty lists, search results, and onboarding.",
        recipe_name: Some("EmptyStateRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "empty_state.rs",
            origin_path: "components/feedback/empty_state.rs",
            content: include_str!("components/feedback/empty_state.rs"),
        }],
    },
    ComponentSource {
        name: "alert_dialog",
        description: "Modal AlertDialog with non-dismissible backdrop by default and explicit focus placement.",
        recipe_name: Some("AlertDialogRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "alert_dialog.rs",
            origin_path: "components/overlays/alert_dialog.rs",
            content: include_str!("components/overlays/alert_dialog.rs"),
        }],
    },
    ComponentSource {
        name: "toggle",
        description: "Accessible Toggle, ToggleGroup, and ToggleGroupItem (aria-pressed) with RTL roving focus.",
        recipe_name: Some("ToggleRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "toggle.rs",
            origin_path: "components/inputs/actions/toggle.rs",
            content: include_str!("components/inputs/actions/toggle.rs"),
        }],
    },
    ComponentSource {
        name: "password_input",
        description: "Accessible PasswordInput with zero-layout-shift reveal toggle preserving caret/focus.",
        recipe_name: Some("PasswordInputRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "password_input.rs",
            origin_path: "components/inputs/password/mod.rs",
            content: include_str!("components/inputs/password/mod.rs"),
        }],
    },
    ComponentSource {
        name: "hold_to_confirm",
        description: "Press-and-hold confirmation button supporting pointer and Space/Enter progress, cancellation, and reduced motion.",
        recipe_name: Some("HoldToConfirmRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "hold_to_confirm.rs",
            origin_path: "components/inputs/actions/hold_to_confirm.rs",
            content: include_str!("components/inputs/actions/hold_to_confirm.rs"),
        }],
    },
    ComponentSource {
        name: "breadcrumb",
        description: "Accessible Breadcrumb trail with aria-current=page, hidden separators, and overflow collapse.",
        recipe_name: Some("BreadcrumbRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "breadcrumb.rs",
            origin_path: "components/navigation/breadcrumb.rs",
            content: include_str!("components/navigation/breadcrumb.rs"),
        }],
    },
    ComponentSource {
        name: "skip_link",
        description: "Visually hidden SkipLink that reveals on focus and jumps to the target landmark.",
        recipe_name: Some("SkipLinkRecipe"),
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "skip_link.rs",
            origin_path: "components/navigation/skip_link.rs",
            content: include_str!("components/navigation/skip_link.rs"),
        }],
    },
    ComponentSource {
        name: "linkified_text",
        description: "Safe linear-time LinkifiedText splitting plain text into inline runs and sanitized links.",
        recipe_name: None,
        item_filter: None,
        non_copyable_reason: None,
        files: &[SourceFile {
            rel_path: "linkified_text.rs",
            origin_path: "components/primitives/linkified_text.rs",
            content: include_str!("components/primitives/linkified_text.rs"),
        }],
    },
];
