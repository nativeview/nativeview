//! Public building blocks, shared reactive contexts, and canonical prop types used by
//! `nativeview-ui` components.
//!
//! Publishing these primitives ensures that a component copied directly from `nativeview-ui` into
//! application source (via `nv add` or Studio) compiles without accessing private internals AND
//! shares the exact same reactive context [`core::any::TypeId`]s and enum types as library
//! components (for example, a copied `TabTrigger` resolves a library `TabsRoot` via
//! [`TabsContext`], and a copied `Card` shares [`CardVariant`] with `CardRecipeProps`).

#[cfg(all(feature = "overlays", feature = "virtual-list", feature = "text-input"))]
pub mod command_palette;
pub mod controls;
#[cfg(feature = "text-input")]
pub mod emoji_picker;
pub mod form;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
pub mod native_toggle;
pub mod pin_input;
#[cfg(all(feature = "overlays", feature = "button"))]
pub mod sheet;
pub mod slider;
pub mod standard;
#[cfg(feature = "button")]
pub mod tabs;
pub mod wizard;

pub use self::controls::*;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
pub use self::native_toggle::build_native_toggle_leaf;
pub use self::pin_input::*;
pub use self::slider::*;
pub use self::standard::*;
#[cfg(feature = "button")]
pub use self::tabs::{TabListVariant, TabsContext, resolve_tabs_slots};

pub use nativeview_engine::is_subtree_disabled;
pub use nativeview_engine::semantics::{StaticSemanticOracle, resolve_effective_visibility_hidden};
pub use nativeview_interop::traits::{ReducedMotion, SizeClass, use_trait};
#[cfg(feature = "overlays")]
pub use nativeview_layout::LayoutRect;
#[cfg(feature = "overlays")]
pub use nativeview_primitives::hover_intent::suppress_focus_return;
pub use nativeview_primitives::id::use_instance_id;
pub use nativeview_primitives::overlay::{CloseLatch, use_close_latch, use_close_latch_with};
#[cfg(feature = "overlays")]
pub use nativeview_primitives::overlay_motion::{
    AdaptiveDurationMode, AdaptiveDurationSpec, MemoryVisitStore, MotionPreference,
    OverlayDurations, OverlayGeometry, OverlayMotionConfig, OverlayMotionFrame,
    OverlayMotionHandle, OverlayMotionOptions, OverlayMotionPhase, OverlayMotionState,
    OverlayPlacementContext, VisitCounterStore, VisitDecay, VisitDecayContext, VisitDecayPolicy,
    VisitDecaySpec, overlay_entry_offset, overlay_transform_origin,
    provide_overlay_motion_adaptive, provide_overlay_motion_fixed, provide_overlay_placement,
    provide_visit_decay, resolve_overlay_durations, resolve_physical_placement,
    resolve_visit_surface, use_overlay_motion, use_overlay_motion_adaptive,
    use_overlay_motion_with, use_overlay_motion_with_morph, use_overlay_placement, use_visit_decay,
};
pub use nativeview_primitives::pressable::{
    PressActivationKeys, is_activation_key, is_space_key, matches_activation_keys,
};
pub use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore, Rgba, ValidatedEvent};
pub use nativeview_timer::{now_ms, sleep_ms};

pub use crate::components::control_chrome::{
    SliderMetrics, compact_toggle_chip, compact_toolbar_button, slider_fill_style,
    slider_rail_style, slider_thumb_style, slider_track_style, use_is_rtl,
    use_reading_direction,
};
pub use crate::components::feedback::tooltip::{
    TooltipTriggerContext, apply_tooltip_disabled_pointer_events, merge_aria_describedby,
    use_tooltip_trigger,
};
#[cfg(feature = "overlays")]
pub use crate::components::html_tables::{OverlaySpec, html_dialog_mod, html_popover_mod};
pub use crate::components::html_tables::{
    html_data_attrs_mod, html_form_control_name_mod, html_form_mod, html_invoker_mod,
};
#[cfg(feature = "motion")]
pub use crate::components::html_tables::{html_details_mod, html_summary_mod};
#[cfg(feature = "button")]
pub use crate::components::inputs::actions::{
    PressHapticProp, busy_content_class, busy_indicator, fire_press, resolve_button_role,
};
/// Whether `nativeview-ui` was compiled with the `web-html` feature enabled.
pub const WEB_HTML_ENABLED: bool = cfg!(feature = "web-html");

pub use self::form::CheckedFormField;
#[cfg(feature = "text-input")]
pub use self::form::HiddenInput;
#[cfg(any(
    feature = "checkbox",
    feature = "toggle",
    feature = "select",
    feature = "overlays"
))]
pub use self::form::form_focus_target;
#[cfg(any(feature = "button", feature = "overlays"))]
pub use self::form::use_choice_form_value;
pub use self::form::{use_form_checked_value, use_form_value, use_form_value_pair};
pub use crate::components::inputs::field_text::{FieldText, OptText, field_base_id, field_root};
pub use crate::components::inputs::form_view::FormSubmitContext;
#[cfg(any(feature = "button", feature = "text-input", feature = "web-html"))]
pub use crate::components::inputs::form_view::dispatch_form_submit;
pub use crate::components::interactive::{InteractionProps, custom_event_f64};
#[cfg(feature = "overlays")]
pub use crate::components::overlays::close::{
    ModalCloseLatch, use_modal_close_latch_when, use_modal_close_latch_with,
};
#[cfg(feature = "overlays")]
pub use crate::components::overlays::menu::panel::{MenuPanelConfig, build_menu_panel, dispatch_menu_key};
#[cfg(feature = "overlays")]
pub use crate::components::overlays::menu::row::{
    menu_item_aria_checked, menu_item_aria_role, menu_item_kind_attr, menu_item_kind_mod,
    render_menu_heading, render_menu_item_body, render_menu_item_body_reactive,
    render_menu_separator,
};
#[cfg(feature = "overlays")]
pub use crate::components::overlays::menu::sub::render_dropdown_sub_items;
#[cfg(feature = "overlays")]
pub use self::sheet::floating::sheet_safe_area_insets;
#[cfg(feature = "overlays")]
pub use self::sheet::metrics::{SheetDockMetrics, build_dock_drag_pan};
#[cfg(feature = "overlays")]
pub use crate::components::overlays::hover_anchor::{HoverAnchor, PlacedContent};
#[cfg(feature = "overlays")]
pub use crate::components::overlays::{
    TrapCleanupState, anchored_position_data, apply_anchored_viewport_bounds,
    lookup_popover_anchor_rect, register_trap_cleanup, resolve_anchored_position,
};
pub use crate::components::table::{
    TableContext, TableSectionKind, resolve_table_recipe, use_table_context, use_table_slots,
};
#[cfg(feature = "virtual-list")]
pub use crate::components::virtual_window::{
    UniformVirtualWindow, UniformWindow, clamp_scroll, next_nonzero_seq, sanitize_extent,
};

#[cfg(feature = "ai")]
pub use crate::ai::AiProviderContext;
#[cfg(feature = "shortcuts")]
pub use crate::shortcuts::{ActiveShortcutScope, ShortcutContext};
#[cfg(all(feature = "shortcuts", feature = "overlays"))]
pub use crate::shortcuts::{ModalShortcutBarrier, use_modal_shortcut_barrier};
pub use crate::theme::style_cache::cursor_pointer_spec;
#[cfg(feature = "gauge")]
pub use nativeview_gauge::GaugeValue;
#[cfg(feature = "progress")]
pub use nativeview_progress::ProgressValue;

/// Visual elevation and border style for [`crate::Card`].
///
/// Defined in [`crate::parts`] so copied `Card` components and library `CardRecipeProps` always
/// share the exact same Rust type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardVariant {
    /// Raised surface with border and subtle light-mode drop shadow.
    #[default]
    Elevated,
    /// Base surface framed with a crisp 1px border and no shadow.
    Outlined,
    /// Soft tinted surface without drop shadow.
    Subtle,
}

nativeview_abi::impl_variant_cases!(CardVariant => Elevated, Outlined, Subtle);

/// Placement of a [`crate::Collapsible`] trigger relative to its expandable content region.
///
/// Defined in [`crate::parts`] so copied `Collapsible` components share the exact same type as
/// `nativeview-ui`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollapsibleTriggerPlacement {
    /// Trigger renders above the expandable content region (default disclosure / accordion header).
    #[default]
    Start,
    /// Trigger renders below the expandable content region (progressive "See all / Show fewer"
    /// disclosure at the bottom of a list).
    End,
}

/// Visual surface style for [`crate::Toolbar`].
///
/// Defined in [`crate::parts`] so copied `Toolbar` components and library `ToolbarRecipeProps`
/// always share the exact same Rust type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolbarVariant {
    /// Raised/base bar surface with subtle border (default; automatically upgrades to Liquid Glass
    /// when `Theme::prefers_glass_chrome()` is `true`).
    #[default]
    Surface,
    /// Recessed subtle surface well for secondary/inline toolbars.
    Subtle,
    /// Chrome-free transparent container.
    Transparent,
    /// Translucent Liquid Glass bar (`nv.glass`) over backdrop content.
    Glass,
}

nativeview_abi::impl_variant_cases!(ToolbarVariant => Surface, Subtle, Transparent, Glass);

/// Semantic kind of a [`MenuItem`] shared across [`crate::DropdownMenu`] and [`crate::ContextMenu`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuItemKind {
    /// Standard clickable menu action (`role="menuitem"`).
    #[default]
    Action,
    /// Toggleable checkbox item (`role="menuitemcheckbox"`, `aria-checked`).
    Checkbox {
        /// Whether this checkbox item is currently checked.
        checked: bool,
    },
    /// Single-selection radio item within a named `group` (`role="menuitemradio"`, `aria-checked`).
    Radio {
        /// Whether this radio item is currently selected.
        checked: bool,
    },
    /// Horizontal visual divider (`role="separator"`, skipped by roving focus).
    Separator,
    /// Non-interactive section label (`role="presentation"`, skipped by roving focus).
    Heading,
}

/// Rich item entry rendered uniformly across [`crate::DropdownMenu`] and [`crate::ContextMenu`]
/// (matching `nativeview-context-menu` actions, checkboxes, radios, separators, section headings,
/// icons, subtitles, shortcut hints, and recursive submenus).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    /// Stable identifier passed to `on_select` when activated.
    pub id: String,
    /// Visible menu item text label (or heading title for [`MenuItemKind::Heading`]).
    pub label: String,
    /// Semantic item kind (action, checkbox, radio, separator, or heading).
    pub kind: MenuItemKind,
    /// Optional radio-group or inline section identifier.
    pub group: Option<String>,
    /// Optional leading icon / symbol name (SF Symbol or icon token).
    pub icon: Option<String>,
    /// Optional keyboard shortcut hint rendered at the trailing edge (e.g. `"⌘K"`).
    pub shortcut: Option<String>,
    /// Optional secondary subtitle displayed beneath `label`.
    pub subtitle: Option<String>,
    /// When `true`, keyboard and pointer activation skip this item.
    pub disabled: bool,
    /// When `true`, renders the label using the danger/error text color.
    pub destructive: bool,
    /// When `true`, activating this item keeps the menu open (`KEEPS_MENU_PRESENTED`).
    pub keeps_menu_open: bool,
    /// Optional nested submenu items (empty for leaf actions).
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    /// Creates an enabled, non-destructive leaf menu item.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: MenuItemKind::Action,
            group: None,
            icon: None,
            shortcut: None,
            subtitle: None,
            disabled: false,
            destructive: false,
            keeps_menu_open: false,
            children: Vec::new(),
        }
    }

    /// Creates a visual menu separator with a default unique-enough key (`"__sep__"`).
    pub fn separator() -> Self {
        Self::separator_id("__sep__")
    }

    /// Creates a visual menu separator with an explicit stable `id`.
    pub fn separator_id(id: impl Into<String>) -> Self {
        Self {
            kind: MenuItemKind::Separator,
            disabled: true,
            ..Self::new(id, "")
        }
    }

    /// Creates a non-interactive section heading item.
    pub fn heading(label: impl Into<String>) -> Self {
        let lbl = label.into();
        let id = format!("__heading_{lbl}");
        Self::heading_id(id, lbl)
    }

    /// Creates a non-interactive section heading item with an explicit stable `id`.
    pub fn heading_id(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            kind: MenuItemKind::Heading,
            disabled: true,
            ..Self::new(id, label)
        }
    }

    /// Creates a toggleable checkbox item (`role="menuitemcheckbox"`, keeps menu open by default).
    pub fn checkbox(id: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        Self {
            kind: MenuItemKind::Checkbox { checked },
            keeps_menu_open: true,
            ..Self::new(id, label)
        }
    }

    /// Creates a single-selection radio item belonging to `group` (`role="menuitemradio"`).
    pub fn radio(
        id: impl Into<String>,
        label: impl Into<String>,
        group: impl Into<String>,
        checked: bool,
    ) -> Self {
        Self {
            kind: MenuItemKind::Radio { checked },
            group: Some(group.into()),
            ..Self::new(id, label)
        }
    }

    /// Sets whether this menu item is disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets whether this menu item represents a destructive action.
    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Attaches a leading icon / SF Symbol name.
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Attaches a trailing keyboard shortcut hint (e.g. `"⌘S"`).
    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Attaches a secondary subtitle line beneath the item label.
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets whether activating this item keeps the enclosing menu open.
    pub fn keeps_menu_open(mut self, keep: bool) -> Self {
        self.keeps_menu_open = keep;
        self
    }

    /// Updates checked state on a checkbox or radio item (turns an `Action` into a `Checkbox`).
    pub fn checked(mut self, checked: bool) -> Self {
        self.kind = match self.kind {
            MenuItemKind::Radio { .. } => MenuItemKind::Radio { checked },
            _ => MenuItemKind::Checkbox { checked },
        };
        self
    }

    /// Attaches nested submenu items, turning this entry into a cascading submenu trigger.
    pub fn children(mut self, children: impl Into<Vec<MenuItem>>) -> Self {
        self.children = children.into();
        self
    }

    /// Returns `true` when this entry hosts a nested submenu.
    #[inline]
    pub fn is_submenu(&self) -> bool {
        !self.children.is_empty()
    }

    /// Returns `true` when this entry is focusable / activatable (not disabled, separator, or heading).
    #[inline]
    pub fn is_interactive(&self) -> bool {
        !self.disabled && !matches!(self.kind, MenuItemKind::Separator | MenuItemKind::Heading)
    }

    /// Returns the checked state for [`MenuItemKind::Checkbox`] / [`MenuItemKind::Radio`].
    #[inline]
    pub const fn is_checked(&self) -> Option<bool> {
        match self.kind {
            MenuItemKind::Checkbox { checked } | MenuItemKind::Radio { checked } => Some(checked),
            _ => None,
        }
    }
}

/// Visual style of the gliding active-selection indicator inside [`crate::Sidebar`].
///
/// Defined in [`crate::parts`] so copied `Sidebar` components and library `SidebarRecipeProps`
/// share the exact same Rust type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarIndicatorStyle {
    /// Elevated rounded card/pill with subtle hairline border and drop shadow (Linear / Apple style).
    #[default]
    Elevated,
    /// Quiet tinted surface pill without border or drop shadow.
    Subtle,
    /// Crisp 3 px leading vertical accent bar matching the active row's height.
    AccentBar,
    /// Disables the active gliding indicator.
    None,
}

nativeview_abi::impl_variant_cases!(SidebarIndicatorStyle => Elevated, Subtle, AccentBar, None);

/// Visual behavior of the hover highlight inside [`crate::Sidebar`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarHoverStyle {
    /// Gliding subtle pill tracking hovered non-active rows (`GlideSource::HoverExcludingActive`).
    #[default]
    Glide,
    /// Gliding subtle pill tracking every hovered row including the active item (`GlideSource::Hover`).
    GlideAll,
    /// Static per-item hover tint without a gliding hover pill.
    Subtle,
    /// Disables hover highlighting.
    None,
}

nativeview_abi::impl_variant_cases!(SidebarHoverStyle => Glide, GlideAll, Subtle, None);

/// Shared visual configuration provided by [`crate::SidebarLayout`] / [`crate::Sidebar`] to
/// descendant sidebar groups, items, subgroups, and indicators.
#[derive(Clone)]
pub struct SidebarVisualConfig {
    /// Active indicator preset.
    pub indicator_style: SidebarIndicatorStyle,
    /// Hover highlight behavior.
    pub hover_style: SidebarHoverStyle,
    /// Spring / curve driving active and hover glides.
    pub glide_motion: nativeview_primitives::GlideMotion,
    /// Expanded desktop sidebar width in logical px.
    pub width_px: f32,
    /// Compact desktop icon-rail width in logical px.
    pub rail_width_px: f32,
    /// Consumer slot class overrides.
    pub slots: crate::recipes::SidebarSlots,
}

impl Default for SidebarVisualConfig {
    fn default() -> Self {
        Self {
            indicator_style: SidebarIndicatorStyle::Elevated,
            hover_style: SidebarHoverStyle::Glide,
            glide_motion: nativeview_primitives::GlideMotion::Snappy,
            width_px: 248.0,
            rail_width_px: 60.0,
            slots: crate::recipes::SidebarSlots::default(),
        }
    }
}
